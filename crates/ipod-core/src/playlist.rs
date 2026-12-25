//! 재생목록을 만들고 고친다.

use std::path::Path;

use rusqlite::{Connection, OptionalExtension, Transaction, params};

use crate::change::{Change, MusicFiles};
use crate::library::{self, DYNAMIC, LIBRARY};
use crate::sort::{sort_key, sort_name};
use crate::{Device, Error};

/// 직접 정한 순서대로 재생한다.
const MANUAL_ORDER: i64 = 1;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Playlist {
    pub id: i64,
    pub name: String,
    /// 재생 순서대로 적은 곡 번호.
    pub songs: Vec<i64>,
    /// 스마트 재생목록과 폴더는 고칠 수 없다.
    pub editable: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlaylistEdit {
    Create {
        name: String,
        songs: Vec<i64>,
    },
    Update {
        id: i64,
        name: String,
        songs: Vec<i64>,
    },
    Delete {
        id: i64,
    },
}

/// 재생목록들을 한 번에 고친다. 먼저 새 폴더 `backup_dir`에 백업하고, 실패하면 되돌린다.
pub fn edit_playlists(
    device: &Device,
    edits: &[PlaylistEdit],
    backup_dir: &Path,
) -> Result<(), Error> {
    if edits.is_empty() {
        return Ok(());
    }
    let now = library::device_now();
    let mut change = Change::begin(device)?;
    let (created, deleted) = change.edit(LIBRARY, |db| {
        let mut created = Vec::new();
        let mut deleted = Vec::new();
        for edit in edits {
            match edit {
                PlaylistEdit::Create { name, songs } => {
                    let id = library::random_id();
                    db.execute(
                        "INSERT INTO container (pid, distinguished_kind, date_created,
                             date_modified, name, parent_pid, media_kinds, workout_template_id,
                             is_hidden, smart_is_folder)
                         VALUES (?1, 0, ?2, ?2, ?3, 0, 1, 0, 0, 0)",
                        params![id, now, checked_name(name)?],
                    )?;
                    write_songs(db, id, songs)?;
                    created.push(id);
                }
                PlaylistEdit::Update { id, name, songs } => {
                    check_editable(db, *id)?;
                    db.execute(
                        "UPDATE container SET name = ?, date_modified = ? WHERE pid = ?",
                        params![checked_name(name)?, now, id],
                    )?;
                    write_songs(db, *id, songs)?;
                }
                PlaylistEdit::Delete { id } => {
                    check_editable(db, *id)?;
                    write_songs(db, *id, &[])?;
                    db.execute("DELETE FROM container WHERE pid = ?", [id])?;
                    deleted.push(*id);
                }
            }
        }
        number_names(db)?;
        Ok((created, deleted))
    })?;
    if !created.is_empty() || !deleted.is_empty() {
        change.edit(DYNAMIC, |db| {
            for id in &created {
                // 이 행이 없는 재생목록은 기기에 보이지 않는다.
                db.execute(
                    "INSERT INTO container_ui (container_pid, play_order, album_field_order)
                     VALUES (?, ?, 1)",
                    [*id, MANUAL_ORDER],
                )?;
            }
            for id in &deleted {
                db.execute("DELETE FROM container_ui WHERE container_pid = ?", [id])?;
            }
            Ok(())
        })?;
    }
    let free_space = device.free_space()?;
    change.write(backup_dir, &MusicFiles::default(), free_space, |_| {})
}

/// 기기에 보이는 재생목록을 이름 순서로 나열한다.
pub(crate) fn read(db: &Connection) -> Result<Vec<Playlist>, Error> {
    let mut statement = db.prepare(
        "SELECT pid, name,
                smart_criteria IS NULL AND COALESCE(smart_is_folder, 0) = 0
                    AND COALESCE(distinguished_kind, 0) = 0
         FROM container
         WHERE COALESCE(is_hidden, 0) = 0
           AND pid <> (SELECT primary_container_pid FROM db_info)
         ORDER BY name_order, pid",
    )?;
    let mut playlists = statement
        .query_map([], |row| {
            Ok(Playlist {
                id: row.get(0)?,
                name: row.get::<_, Option<String>>(1)?.unwrap_or_default(),
                songs: Vec::new(),
                editable: row.get(2)?,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let mut songs = db.prepare(
        "SELECT item_pid FROM item_to_container WHERE container_pid = ? ORDER BY physical_order",
    )?;
    for playlist in &mut playlists {
        playlist.songs = songs
            .query_map([playlist.id], |row| row.get(0))?
            .collect::<Result<_, _>>()?;
    }
    Ok(playlists)
}

fn checked_name(name: &str) -> Result<&str, Error> {
    match name.trim() {
        "" => Err(Error::Format(
            "The playlist has no name",
            "재생목록의 이름이 비어 있습니다",
        )),
        name => Ok(name),
    }
}

fn check_editable(db: &Transaction, id: i64) -> Result<(), Error> {
    match read(db)?.iter().find(|playlist| playlist.id == id) {
        Some(playlist) if playlist.editable => Ok(()),
        Some(_) => Err(Error::Format(
            "Smart playlists cannot be changed",
            "스마트 재생목록은 고칠 수 없습니다",
        )),
        None => Err(Error::Format(
            "This playlist is not on the iPod",
            "아이팟에 없는 재생목록입니다",
        )),
    }
}

fn write_songs(db: &Transaction, playlist: i64, songs: &[i64]) -> Result<(), Error> {
    db.execute(
        "DELETE FROM item_to_container WHERE container_pid = ?",
        [playlist],
    )?;
    for (position, song) in songs.iter().enumerate() {
        let exists = db
            .query_row("SELECT 1 FROM item WHERE pid = ?", [song], |_| Ok(()))
            .optional()?;
        exists.ok_or(Error::SongNotFound)?;
        db.execute(
            "INSERT INTO item_to_container (item_pid, container_pid, physical_order)
             VALUES (?, ?, ?)",
            [*song, playlist, position as i64],
        )?;
    }
    Ok(())
}

/// 전체 곡 목록을 100으로, 나머지를 이름 순서대로 200부터 100씩 띄어 적는다.
fn number_names(db: &Transaction) -> Result<(), Error> {
    let mut statement = db.prepare(
        "SELECT pid, COALESCE(name, ''), pid = (SELECT primary_container_pid FROM db_info)
         FROM container",
    )?;
    let mut rows: Vec<(i64, String, bool)> = statement
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
        .collect::<Result<_, _>>()?;
    rows.sort_by_cached_key(|(id, name, is_primary)| (!is_primary, sort_key(sort_name(name)), *id));
    for (position, (id, ..)) in rows.iter().enumerate() {
        db.execute(
            "UPDATE container SET name_order = ? WHERE pid = ?",
            [(position as i64 + 1) * library::ORDER_STEP, *id],
        )?;
    }
    Ok(())
}
