//! 곡 목록 DB(`Library`·`Locations`·`Dynamic.itdb`)에 곡을 추가하고 지운다. 기기가 아니라 PC의 사본을 고친다.

use std::collections::{BTreeSet, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::{Connection, OptionalExtension, Transaction, params};

use crate::audio::{AudioFile, Format};
use crate::change::Change;
use crate::device::MUSIC_DIR;
use crate::edit::SongEdit;
use crate::sort::{sort_key, sort_name};
use crate::{Device, Error, FileContext};

/// 이름이 없는 "알 수 없음" 행의 정렬 번호.
const UNKNOWN_ORDER: i64 = 0xffff_ffff;
/// 이름마다 100씩 띄어 적는다. 장르 표만 1씩이다.
pub(crate) const ORDER_STEP: i64 = 100;
/// 1970년부터 2001년 1월 1일(UTC)까지의 초. 기기의 시각은 2001년부터 센다.
const DEVICE_EPOCH: u64 = 978_307_200;
/// 'FILE'.
const LOCATION_TYPE_FILE: u32 = u32::from_be_bytes(*b"FILE");

impl Format {
    /// `Locations.itdb`에 적는 네 글자 코드.
    fn extension(self) -> u32 {
        u32::from_be_bytes(match self {
            Self::Mp3 => *b"MP3 ",
            Self::Aac => *b"M4A ",
        })
    }

    /// `location_kind_map`에 적힌 종류의 앞부분과, 없을 때 새로 적을 이름.
    ///
    /// iTunes는 자기 언어로 적으므로("MPEG 오디오 파일") 앞부분만 견준다.
    fn kind(self) -> (&'static str, &'static str) {
        match self {
            Self::Mp3 => ("MPEG%", "MPEG audio file"),
            Self::Aac => ("AAC%", "AAC audio file"),
        }
    }
}

pub(crate) const LIBRARY: &str = "Library.itdb";
pub(crate) const LOCATIONS: &str = "Locations.itdb";
pub(crate) const DYNAMIC: &str = "Dynamic.itdb";

/// DB 사본이 있는 PC 폴더.
pub(crate) struct Staged<'a> {
    dir: &'a Path,
}

/// DB에 넣을 곡.
pub(crate) struct NewSong<'a> {
    pub id: i64,
    pub audio: &'a AudioFile,
    pub file_size: u64,
    /// `Music` 폴더 기준 경로. 예: `F07/ABCD.mp3`
    pub location: &'a str,
    pub artwork: Option<u32>,
    /// `Loudness`의 값. 재지 못했으면 0.
    pub energy: i64,
    /// 2001년 1월 1일(UTC)부터 센 초.
    pub now: i64,
}

/// 기기의 방식으로 적은 지금 시각.
pub(crate) fn device_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs().saturating_sub(DEVICE_EPOCH)) as i64
}

impl<'a> Staged<'a> {
    /// 이미 복사해 둔 폴더.
    pub fn at(dir: &'a Path) -> Self {
        Self { dir }
    }

    /// 기기의 DB를 `dir`로 복사한다.
    pub fn copy_from(device: &Device, dir: &'a Path) -> Result<Self, Error> {
        let source = device.library_dir();
        for name in [LIBRARY, LOCATIONS, DYNAMIC] {
            let from = source.join(name);
            // 쓰다 만 변경이 남아 있으면 DB 파일만 복사해서는 내용이 맞지 않는다.
            let journal = source.join(format!("{name}-journal"));
            if fs::metadata(&journal).is_ok_and(|journal| journal.len() > 0) {
                return Err(Error::Format(
                    "The iPod's database has unfinished changes. Unplug the iPod, turn it on once, and connect it again",
                    "아이팟의 DB에 끝나지 않은 변경이 있습니다. 아이팟을 분리해 한 번 켠 뒤 다시 연결해 주세요",
                ));
            }
            fs::copy(&from, dir.join(name)).at(&from)?;
        }
        Ok(Self { dir })
    }

    pub fn path(&self, name: &str) -> PathBuf {
        self.dir.join(name)
    }

    pub fn open(&self, name: &str) -> Result<Connection, Error> {
        Ok(Connection::open(self.path(name))?)
    }
}

pub(crate) fn add(change: &mut Change, songs: &[NewSong]) -> Result<(), Error> {
    let kinds = change.edit(LIBRARY, |db| {
        let kinds = songs.iter().map(|song| {
            add_to_library(db, song)?;
            find_or_add_kind(db, song.audio.format)
        });
        kinds.collect::<Result<Vec<_>, _>>()
    })?;
    change.edit(LOCATIONS, |db| {
        let mut songs = songs.iter().zip(kinds);
        songs.try_for_each(|(song, kind)| add_to_locations(db, song, kind))
    })?;
    change.edit(DYNAMIC, |db| {
        for song in songs {
            db.execute(
                "INSERT INTO item_stats (item_pid, bookmark_time_ms, bookmark_time_ms_common)
                 VALUES (?, 0.0, 0.0)",
                [song.id],
            )?;
        }
        Ok(())
    })
}

/// `Library.itdb`에서 곡들을 지운다. `size`는 지우는 음악 파일 크기의 합이다.
pub(crate) fn remove(
    db: &Transaction,
    songs: &HashSet<i64>,
    size: i64,
    now: i64,
) -> Result<(), Error> {
    let mut groups = BTreeSet::new();
    let mut playlists = BTreeSet::new();
    for song in songs {
        let group: Option<(i64, i64, i64)> = db
            .query_row(
                "SELECT album_pid, track_artist_pid, genre_id FROM item WHERE pid = ?",
                [song],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .optional()?;
        groups.insert(group.ok_or(Error::SongNotFound)?);
        let mut statement =
            db.prepare("SELECT container_pid FROM item_to_container WHERE item_pid = ?")?;
        for playlist in statement.query_map([song], |row| row.get::<_, i64>(0))? {
            playlists.insert(playlist?);
        }
    }
    for song in songs {
        for table in [
            "avformat_info",
            "video_info",
            "video_characteristics",
            "store_info",
            "podcast_info",
            "item_to_container",
            "container_seed",
        ] {
            db.execute(&format!("DELETE FROM {table} WHERE item_pid = ?"), [song])?;
        }
        db.execute("DELETE FROM item WHERE pid = ?", [song])?;
    }
    for song in songs {
        db.execute(
            "UPDATE album SET artwork_item_pid = COALESCE(
                 (SELECT pid FROM item WHERE album_pid = album.pid AND artwork_status = 1
                  ORDER BY physical_order LIMIT 1), 0)
             WHERE artwork_item_pid = ?",
            [song],
        )?;
    }

    remove_unused_names(db)?;
    for (album, track_artist, genre) in groups {
        refresh_counts(db, album, track_artist, genre)?;
    }

    // 남은 순서에 빈 번호가 없게 다시 적는다.
    db.execute_batch(
        "UPDATE item SET physical_order = position
         FROM (SELECT pid AS moved, ROW_NUMBER() OVER (ORDER BY physical_order) - 1 AS position
               FROM item)
         WHERE pid = moved;
         UPDATE item_to_container SET physical_order = position
         FROM (SELECT rowid AS moved, ROW_NUMBER() OVER
                   (PARTITION BY container_pid ORDER BY physical_order) - 1 AS position
               FROM item_to_container)
         WHERE item_to_container.rowid = moved;",
    )?;
    close_all_gaps(db)?;

    for playlist in playlists {
        db.execute(
            "UPDATE container SET date_modified = ? WHERE pid = ?",
            [now, playlist],
        )?;
    }
    db.execute(
        "UPDATE track_size_calc SET size = MAX(size - ?, 0) WHERE kind = 'audio'",
        [size],
    )?;
    Ok(())
}

/// `Library.itdb`에 있는 곡들의 정보를 고친다.
pub(crate) fn edit(
    db: &Transaction,
    songs: &BTreeSet<i64>,
    edit: &SongEdit,
    now: i64,
) -> Result<(), Error> {
    let mut groups = BTreeSet::new();
    for &song in songs {
        edit_song(db, song, edit, now, &mut groups)?;
    }
    remove_unused_names(db)?;
    for (album, track_artist, genre) in groups {
        refresh_counts(db, album, track_artist, genre)?;
        // 대표 사진을 가진 곡이 앨범을 떠났거나, 사진이 있는 곡이 새로 들어왔을 수 있다.
        db.execute(
            "UPDATE album SET artwork_item_pid = COALESCE(
                 (SELECT pid FROM item WHERE album_pid = album.pid AND artwork_status = 1
                  ORDER BY physical_order LIMIT 1), 0)
             WHERE pid = ? AND is_unknown = 0
                 AND COALESCE(artwork_item_pid, 0) NOT IN
                     (SELECT pid FROM item WHERE album_pid = album.pid)",
            [album],
        )?;
    }
    close_all_gaps(db)
}

/// 고치기 전과 고친 뒤에 곡이 속한 (앨범, 아티스트, 장르)를 `groups`에 담는다.
fn edit_song(
    db: &Transaction,
    song: i64,
    edit: &SongEdit,
    now: i64,
    groups: &mut BTreeSet<(i64, i64, i64)>,
) -> Result<(), Error> {
    type Names = [Option<String>; 4];
    let row: Option<(Names, (i64, i64, i64))> = db
        .query_row(
            "SELECT title, artist, album, album_artist, album_pid, track_artist_pid, genre_id
             FROM item WHERE pid = ?",
            [song],
            |row| {
                let names = [row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?];
                Ok((names, (row.get(4)?, row.get(5)?, row.get(6)?)))
            },
        )
        .optional()?;
    let ([title, artist, album, album_artist], group) = row.ok_or(Error::SongNotFound)?;
    groups.insert(group);

    let new_title = edit.title.as_deref().map(str::trim);
    if let Some(new) = new_title.filter(|new| !new.is_empty())
        && title.as_deref() != Some(new)
    {
        // 지금 제목이 새 제목의 자리를 정하는 데 끼지 않게 먼저 비운다.
        db.execute(
            "UPDATE item SET title_order = NULL, sort_title = NULL WHERE pid = ?",
            [song],
        )?;
        let order = order_of_title(db, new)?;
        db.execute(
            "UPDATE item SET title = ?, sort_title = ?, title_order = ?, date_modified = ?
             WHERE pid = ?",
            params![new, sort_name(new), order, now, song],
        )?;
    }

    let changed = |new: &Option<String>, old: &Option<String>| match new {
        None => old.clone(),
        Some(new) => Some(new.trim().to_owned()).filter(|new| !new.is_empty()),
    };
    let new_artist = changed(&edit.artist, &artist);
    let new_album = changed(&edit.album, &album);
    let new_album_artist = changed(&edit.album_artist, &album_artist);
    if (&new_artist, &new_album, &new_album_artist) == (&artist, &album, &album_artist) {
        return Ok(());
    }
    let (artist, album) = (new_artist.as_deref(), new_album.as_deref());
    let album_artist = new_album_artist.as_deref();
    let track_artist = find_or_add_track_artist(db, artist)?;
    let artist_entry = find_or_add_artist(db, album_artist.or(artist))?;
    let album_entry = find_or_add_album(db, album, &artist_entry)?;
    db.execute(
        "UPDATE item SET artist = :artist, album = :album, album_artist = :album_artist,
             sort_artist = :sort_artist, sort_album = :sort_album,
             sort_album_artist = :sort_album_artist,
             track_artist_pid = :track_artist_pid, artist_pid = :artist_pid,
             album_pid = :album_pid, artist_order = :artist_order,
             album_artist_order = :album_artist_order, album_order = :album_order,
             date_modified = :now
         WHERE pid = :pid",
        rusqlite::named_params! {
            ":artist": artist,
            ":album": album,
            ":album_artist": album_artist,
            ":sort_artist": artist.map(sort_name),
            ":sort_album": album.map(sort_name),
            ":sort_album_artist": album_artist.map(sort_name),
            ":track_artist_pid": track_artist.id,
            ":artist_pid": artist_entry.id,
            ":album_pid": album_entry.id,
            ":artist_order": item_order(db, "track_artist", &track_artist)?,
            ":album_artist_order": item_order(db, "artist", &artist_entry)?,
            ":album_order": item_order(db, "album", &album_entry)?,
            ":now": now,
            ":pid": song,
        },
    )?;
    groups.insert((album_entry.id, track_artist.id, group.2));
    for (table, reference, text, entry, name) in [
        (
            "track_artist",
            "track_artist_pid",
            "artist",
            &track_artist,
            artist,
        ),
        (
            "artist",
            "artist_pid",
            "COALESCE(album_artist, artist)",
            &artist_entry,
            album_artist.or(artist),
        ),
        ("album", "album_pid", "album", &album_entry, album),
    ] {
        if let Some(name) = name {
            respell(db, table, reference, text, entry.id, name)?;
        }
    }
    Ok(())
}

/// 이름은 대소문자를 가리지 않고 찾는다. 그래서 대소문자만 고쳤으면 기준 표의 표기도 바꿔야
/// 기기에 보인다. 옛 표기를 쓰는 곡이 남아 있으면 그대로 둔다.
fn respell(
    db: &Transaction,
    table: &str,
    reference: &str,
    text: &str,
    id: i64,
    name: &str,
) -> Result<(), Error> {
    db.execute(
        &format!(
            "UPDATE {table} SET name = ?1, sort_name = ?2
             WHERE pid = ?3 AND name <> ?1 AND NOT EXISTS
                 (SELECT 1 FROM item WHERE {reference} = ?3 AND {text} IS NOT ?1)"
        ),
        params![name, sort_name(name), id],
    )?;
    Ok(())
}

/// 곡이 없어진 이름을 지운다. iTunes가 남겨 둔 이름 없는 행은 그대로 둔다.
fn remove_unused_names(db: &Transaction) -> Result<(), Error> {
    Ok(db.execute_batch(
        "DELETE FROM album WHERE pid NOT IN (SELECT album_pid FROM item)
             AND (name IS NOT NULL
                  OR artist_pid NOT IN (SELECT pid FROM artist WHERE name IS NULL)
                     AND artist_pid NOT IN (SELECT artist_pid FROM item));
         DELETE FROM artist WHERE name IS NOT NULL
             AND pid NOT IN (SELECT artist_pid FROM item);
         DELETE FROM track_artist WHERE name IS NOT NULL
             AND pid NOT IN (SELECT track_artist_pid FROM item);
         DELETE FROM composer WHERE name IS NOT NULL
             AND pid NOT IN (SELECT composer_pid FROM item);
         DELETE FROM genre_map WHERE id NOT IN (SELECT genre_id FROM item);",
    )?)
}

/// 이름을 지우거나 고친 뒤 정렬 번호에 빈 번호가 없게 다시 적는다.
fn close_all_gaps(db: &Transaction) -> Result<(), Error> {
    for (columns, step) in [
        (TITLE_ORDER, ORDER_STEP),
        (TRACK_ARTIST_ORDER, ORDER_STEP),
        (ARTIST_ORDER, ORDER_STEP),
        (ALBUM_ORDER, ORDER_STEP),
        (COMPOSER_ORDER, ORDER_STEP),
        (ITEM_GENRE_ORDER, ORDER_STEP),
        (GENRE_ORDER, 1),
    ] {
        close_gaps(db, columns, step)?;
    }
    Ok(())
}

/// 같은 번호를 쓰는 열들의 번호를 순서는 그대로 두고 `step`, `step * 2`, …로 다시 적는다.
fn close_gaps(db: &Transaction, columns: &[OrderColumn], step: i64) -> Result<(), Error> {
    let mut orders = BTreeSet::new();
    for OrderColumn { table, column } in columns {
        let mut statement = db.prepare(&format!(
            "SELECT DISTINCT {column} FROM {table}
             WHERE {column} IS NOT NULL AND {column} < {UNKNOWN_ORDER}"
        ))?;
        for order in statement.query_map([], |row| row.get::<_, i64>(0))? {
            orders.insert(order?);
        }
    }
    db.execute_batch(
        "CREATE TEMP TABLE IF NOT EXISTS renumbered (old INTEGER PRIMARY KEY, new INTEGER);
         DELETE FROM temp.renumbered;",
    )?;
    let mut statement = db.prepare("INSERT INTO temp.renumbered VALUES (?, ?)")?;
    for (index, old) in orders.into_iter().enumerate() {
        let new = (index as i64 + 1) * step;
        if new != old {
            statement.execute([old, new])?;
        }
    }
    for OrderColumn { table, column } in columns {
        db.execute(
            &format!("UPDATE {table} SET {column} = new FROM temp.renumbered WHERE {column} = old"),
            [],
        )?;
    }
    Ok(())
}

fn add_to_locations(db: &Transaction, song: &NewSong, kind: i64) -> Result<(), Error> {
    let base: i64 = db
        .query_row(
            "SELECT id FROM base_location WHERE path = ?",
            [MUSIC_DIR],
            |row| row.get(0),
        )
        .optional()?
        .ok_or(Error::Format(
            "Locations.itdb has no music folder",
            "Locations.itdb에 음악 폴더가 없습니다",
        ))?;
    db.execute(
        "INSERT INTO location (item_pid, sub_id, base_location_id, location_type, location,
                               extension, kind_id, date_created, file_size)
         VALUES (?, 0, ?, ?, ?, ?, ?, ?, ?)",
        params![
            song.id,
            base,
            LOCATION_TYPE_FILE,
            song.location,
            song.audio.format.extension(),
            kind,
            song.now,
            song.file_size as i64,
        ],
    )?;
    Ok(())
}

/// 파일 종류의 번호. `Locations.itdb`의 `kind_id`가 가리킨다.
fn find_or_add_kind(db: &Transaction, format: Format) -> Result<i64, Error> {
    let (pattern, name) = format.kind();
    let existing = db
        .query_row(
            "SELECT id FROM location_kind_map WHERE kind LIKE ? ORDER BY id LIMIT 1",
            [pattern],
            |row| row.get(0),
        )
        .optional()?;
    if let Some(id) = existing {
        return Ok(id);
    }
    let id = next_id(db, "location_kind_map", "id")?;
    db.execute(
        "INSERT INTO location_kind_map (id, kind) VALUES (?, ?)",
        params![id, name],
    )?;
    Ok(id)
}

fn add_to_library(db: &Transaction, song: &NewSong) -> Result<(), Error> {
    let tags = &song.audio.tags;
    let title_order = order_of_title(db, &tags.title)?;
    let track_artist = find_or_add_track_artist(db, tags.artist.as_deref())?;
    let album_artist_name = tags.album_artist.as_deref().or(tags.artist.as_deref());
    let artist = find_or_add_artist(db, album_artist_name)?;
    let album = find_or_add_album(db, tags.album.as_deref(), &artist)?;
    let genre = find_or_add_genre(db, tags.genre.as_deref())?;
    let composer = find_or_add_composer(db, tags.composer.as_deref())?;

    let (playlist, position): (i64, i64) = db.query_row(
        "SELECT primary_container_pid,
                (SELECT COALESCE(MAX(physical_order) + 1, 0) FROM item_to_container
                 WHERE container_pid = primary_container_pid)
         FROM db_info",
        [],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;

    db.execute(
        "INSERT INTO item (pid, media_kind, is_song, is_compilation, date_modified, year,
             artwork_status, artwork_cache_id, total_time_ms,
             track_number, track_count, disc_number, disc_count, relative_volume,
             genre_id, album_pid, artist_pid, composer_pid, track_artist_pid,
             title, artist, album, album_artist, composer,
             sort_title, sort_artist, sort_album, sort_album_artist, sort_composer,
             title_order, artist_order, album_order, genre_order, composer_order,
             album_artist_order, series_name_order, physical_order)
         VALUES (:pid, 1, 1, 0, :now, :year,
             :artwork_status, :artwork, :duration,
             :track, :track_count, :disc, :disc_count, 0,
             :genre_id, :album_pid, :artist_pid, :composer_pid, :track_artist_pid,
             :title, :artist, :album, :album_artist, :composer,
             :sort_title, :sort_artist, :sort_album, :sort_album_artist, :sort_composer,
             :title_order, :artist_order, :album_order, :genre_order, :composer_order,
             :album_artist_order, 100, :position)",
        rusqlite::named_params! {
            ":pid": song.id,
            ":now": song.now,
            ":year": tags.year,
            ":artwork_status": if song.artwork.is_some() { 1 } else { 2 },
            ":artwork": song.artwork.unwrap_or(0),
            ":duration": song.audio.duration_ms as f64,
            ":track": tags.track,
            ":track_count": tags.track_count,
            ":disc": tags.disc,
            ":disc_count": tags.disc_count,
            ":genre_id": genre.id,
            ":album_pid": album.id,
            ":artist_pid": artist.id,
            ":composer_pid": composer.id,
            ":track_artist_pid": track_artist.id,
            ":title": tags.title,
            ":artist": tags.artist,
            ":album": tags.album,
            ":album_artist": tags.album_artist,
            ":composer": tags.composer,
            ":sort_title": sort_name(&tags.title),
            ":sort_artist": tags.artist.as_deref().map(sort_name),
            ":sort_album": tags.album.as_deref().map(sort_name),
            ":sort_album_artist": tags.album_artist.as_deref().map(sort_name),
            ":sort_composer": tags.composer.as_deref().map(sort_name),
            ":title_order": title_order,
            ":artist_order": item_order(db, "track_artist", &track_artist)?,
            ":album_order": item_order(db, "album", &album)?,
            ":genre_order": order_of_genre(db, tags.genre.as_deref())?,
            ":composer_order": item_order(db, "composer", &composer)?,
            ":album_artist_order": item_order(db, "artist", &artist)?,
            ":position": position,
        },
    )?;

    // MPEG-1은 301, 그보다 낮은 샘플레이트를 쓰는 MPEG-2는 302다.
    // AAC의 502는 실제 기기에서 보지 못했고 libgpod가 적는 값을 따랐다.
    let audio_format = match song.audio.format {
        Format::Mp3 if song.audio.sample_rate >= 32000 => 301,
        Format::Mp3 => 302,
        Format::Aac => 502,
    };
    db.execute(
        "INSERT INTO avformat_info (item_pid, sub_id, audio_format, bit_rate, channels, sample_rate,
             duration, gapless_heuristic_info, gapless_encoding_delay, gapless_encoding_drain,
             gapless_last_frame_resynch, analysis_inhibit_flags, audio_fingerprint,
             volume_normalization_energy)
         VALUES (?, 0, ?, ?, 0, ?, 0, 0, 0, 0, 0, 0, 0, ?)",
        params![
            song.id,
            audio_format,
            song.audio.bit_rate,
            f64::from(song.audio.sample_rate),
            song.energy,
        ],
    )?;
    db.execute(
        "INSERT INTO item_to_container (item_pid, container_pid, physical_order) VALUES (?, ?, ?)",
        [song.id, playlist, position],
    )?;
    db.execute(
        "UPDATE container SET date_modified = ? WHERE pid = ?",
        [song.now, playlist],
    )?;
    db.execute(
        "UPDATE track_size_calc SET size = size + ? WHERE kind = 'audio'",
        [song.file_size as i64],
    )?;
    if song.artwork.is_some() {
        db.execute(
            "UPDATE album SET artwork_item_pid = ?
             WHERE pid = ? AND is_unknown = 0 AND COALESCE(artwork_item_pid, 0) = 0",
            [song.id, album.id],
        )?;
    }
    refresh_counts(db, album.id, track_artist.id, genre.id)
}

fn refresh_counts(
    db: &Transaction,
    album: i64,
    track_artist: i64,
    genre: i64,
) -> Result<(), Error> {
    db.execute(
        "UPDATE album SET has_songs = 1,
             item_count = (SELECT COUNT(*) FROM item WHERE album_pid = album.pid)
         WHERE pid = ?",
        [album],
    )?;
    db.execute(
        "UPDATE track_artist SET has_songs = 1, has_non_compilation_tracks = 1,
             album_count = (SELECT COUNT(DISTINCT album_pid) FROM item
                            WHERE track_artist_pid = track_artist.pid)
         WHERE pid = ?",
        [track_artist],
    )?;
    db.execute(
        "UPDATE genre_map SET has_music = 1,
             artist_count_calc = (SELECT COUNT(DISTINCT track_artist_pid) FROM item
                                  WHERE genre_id = genre_map.id),
             album_count_calc = (SELECT COUNT(DISTINCT album_pid) FROM item
                                 WHERE genre_id = genre_map.id)
         WHERE id = ?",
        [genre],
    )?;
    Ok(())
}

/// 아티스트·앨범 같은 기준 표의 한 행.
struct Entry {
    id: i64,
    order: i64,
}

/// 정렬 번호를 적는 열 하나.
struct OrderColumn {
    table: &'static str,
    column: &'static str,
}

const fn column(table: &'static str, column: &'static str) -> OrderColumn {
    OrderColumn { table, column }
}

const TITLE_ORDER: &[OrderColumn] = &[column("item", "title_order")];
const TRACK_ARTIST_ORDER: &[OrderColumn] = &[
    column("track_artist", "name_order"),
    column("item", "artist_order"),
];
const ARTIST_ORDER: &[OrderColumn] = &[
    column("artist", "name_order"),
    column("album", "artist_order"),
    column("item", "album_artist_order"),
];
const ALBUM_ORDER: &[OrderColumn] = &[
    column("album", "name_order"),
    column("album", "sort_order"),
    column("item", "album_order"),
];
const COMPOSER_ORDER: &[OrderColumn] = &[
    column("composer", "name_order"),
    column("item", "composer_order"),
];
const GENRE_ORDER: &[OrderColumn] = &[column("genre_map", "genre_order")];
const ITEM_GENRE_ORDER: &[OrderColumn] = &[column("item", "genre_order")];

/// `name`이 들어갈 정렬 번호를 구한다. 처음 나오는 이름이면 그 뒤의 번호를 모두 한 칸씩 민다.
///
/// `ordered`는 (번호, 정렬용 이름)을 돌려주는 질의, `columns`는 같은 번호를 쓰는 모든 열이다.
fn insert_order(
    db: &Transaction,
    ordered: &str,
    name: &str,
    step: i64,
    columns: &[OrderColumn],
) -> Result<i64, Error> {
    let key = sort_key(sort_name(name));
    let mut last = 0;
    let mut found = None;
    let mut statement = db.prepare(ordered)?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let (order, existing): (i64, String) = (row.get(0)?, row.get(1)?);
        let existing = sort_key(sort_name(&existing));
        if existing == key {
            return Ok(order);
        }
        if existing > key && found.is_none() {
            found = Some(order);
        }
        last = order;
    }
    drop(rows);

    let order = found.unwrap_or(last + step);
    for OrderColumn { table, column } in columns {
        db.execute(
            &format!(
                "UPDATE {table} SET {column} = {column} + ?1
                 WHERE {column} >= ?2 AND {column} < {UNKNOWN_ORDER}"
            ),
            [step, order],
        )?;
    }
    Ok(order)
}

/// 곡(`item`)에 적는 정렬 번호. "알 수 없음"은 마지막 이름의 다음 번호다.
fn item_order(db: &Transaction, table: &str, entry: &Entry) -> Result<i64, Error> {
    if entry.order != UNKNOWN_ORDER {
        return Ok(entry.order);
    }
    let last: i64 = db.query_row(
        &format!(
            "SELECT COALESCE(MAX(name_order), 0) FROM {table}
             WHERE name IS NOT NULL AND name_order < {UNKNOWN_ORDER}"
        ),
        [],
        |row| row.get(0),
    )?;
    Ok(last + ORDER_STEP)
}

/// 곡에 적는 장르 번호. 장르 표와 달리 대소문자만 다른 장르는 같은 번호를 쓴다.
fn order_of_genre(db: &Transaction, name: Option<&str>) -> Result<i64, Error> {
    if let Some(name) = name {
        return insert_order(
            db,
            "SELECT DISTINCT genre_order, genre FROM
                 (SELECT item.genre_order, genre_map.genre FROM item
                  JOIN genre_map ON genre_map.id = item.genre_id WHERE genre_map.is_unknown = 0)
             ORDER BY genre_order",
            name,
            ORDER_STEP,
            ITEM_GENRE_ORDER,
        );
    }
    let last: i64 = db.query_row(
        "SELECT COALESCE(MAX(item.genre_order), 0) FROM item
         JOIN genre_map ON genre_map.id = item.genre_id WHERE genre_map.is_unknown = 0",
        [],
        |row| row.get(0),
    )?;
    Ok(last + ORDER_STEP)
}

fn order_of_title(db: &Transaction, title: &str) -> Result<i64, Error> {
    insert_order(
        db,
        "SELECT DISTINCT title_order, sort_title FROM item
         WHERE sort_title IS NOT NULL ORDER BY title_order",
        title,
        ORDER_STEP,
        TITLE_ORDER,
    )
}

fn named_rows(table: &str) -> String {
    format!(
        "SELECT DISTINCT name_order, COALESCE(sort_name, name) FROM {table}
         WHERE name IS NOT NULL AND name_order < {UNKNOWN_ORDER} ORDER BY name_order"
    )
}

fn find(
    db: &Transaction,
    sql: &str,
    params: impl rusqlite::Params,
) -> Result<Option<Entry>, Error> {
    let entry = db.query_row(sql, params, |row| {
        Ok(Entry {
            id: row.get(0)?,
            order: row.get(1)?,
        })
    });
    Ok(entry.optional()?)
}

/// 이름을 대소문자 구분 없이 찾는다. SQLite의 `NOCASE`는 영문만 다루지만 한글에는 대소문자가 없다.
fn find_named(db: &Transaction, table: &str, name: &str) -> Result<Option<Entry>, Error> {
    find(
        db,
        &format!(
            "SELECT pid, name_order FROM {table} WHERE name = ? COLLATE NOCASE AND is_unknown = 0"
        ),
        [name],
    )
}

fn find_unknown(db: &Transaction, table: &str) -> Result<Option<Entry>, Error> {
    find(
        db,
        &format!("SELECT pid, name_order FROM {table} WHERE is_unknown = 1"),
        [],
    )
}

fn next_id(db: &Transaction, table: &str, column: &str) -> Result<i64, Error> {
    Ok(db.query_row(
        &format!("SELECT COALESCE(MAX({column}), 0) + 1 FROM {table}"),
        [],
        |row| row.get(0),
    )?)
}

/// 곡의 아티스트. `item.artist_order`와 번호를 함께 쓴다.
fn find_or_add_track_artist(db: &Transaction, name: Option<&str>) -> Result<Entry, Error> {
    let existing = match name {
        Some(name) => find_named(db, "track_artist", name)?,
        None => find_unknown(db, "track_artist")?,
    };
    if let Some(entry) = existing {
        return Ok(entry);
    }
    let order = match name {
        None => UNKNOWN_ORDER,
        Some(name) => insert_order(
            db,
            &named_rows("track_artist"),
            name,
            ORDER_STEP,
            TRACK_ARTIST_ORDER,
        )?,
    };
    let id = next_id(db, "track_artist", "pid")?;
    let label = name.unwrap_or("Unknown Artist");
    db.execute(
        "INSERT INTO track_artist (pid, name, name_order, sort_name, has_songs,
             has_non_compilation_tracks, is_unknown)
         VALUES (?, ?, ?, ?, 1, 1, ?)",
        params![id, label, order, sort_name(label), name.is_none()],
    )?;
    Ok(Entry { id, order })
}

/// 앨범 아티스트. 앨범은 이 아티스트별로 나뉜다.
fn find_or_add_artist(db: &Transaction, name: Option<&str>) -> Result<Entry, Error> {
    let existing = match name {
        Some(name) => find_named(db, "artist", name)?,
        None => find_unknown(db, "artist")?,
    };
    if let Some(entry) = existing {
        db.execute("UPDATE artist SET has_songs = 1 WHERE pid = ?", [entry.id])?;
        return Ok(entry);
    }
    let order = match name {
        None => UNKNOWN_ORDER,
        Some(name) => insert_order(db, &named_rows("artist"), name, ORDER_STEP, ARTIST_ORDER)?,
    };
    let id = random_id();
    let label = name.unwrap_or("Unknown Artist");
    db.execute(
        "INSERT INTO artist (pid, kind, artwork_status, artwork_album_pid, name, name_order,
             sort_name, is_unknown, has_songs)
         VALUES (?, 2, 0, 0, ?, ?, ?, ?, 1)",
        params![id, label, order, sort_name(label), name.is_none()],
    )?;
    Ok(Entry { id, order })
}

fn find_or_add_album(db: &Transaction, name: Option<&str>, artist: &Entry) -> Result<Entry, Error> {
    let existing = match name {
        Some(name) => find(
            db,
            "SELECT pid, name_order FROM album
             WHERE name = ? COLLATE NOCASE AND artist_pid = ? AND is_unknown = 0",
            params![name, artist.id],
        )?,
        None => find_unknown(db, "album")?,
    };
    if let Some(entry) = existing {
        return Ok(entry);
    }
    let order = match name {
        None => UNKNOWN_ORDER,
        Some(name) => insert_order(db, &named_rows("album"), name, ORDER_STEP, ALBUM_ORDER)?,
    };
    let entry = Entry {
        id: random_id(),
        order,
    };
    db.execute(
        "INSERT INTO album (pid, kind, artwork_status, artwork_item_pid, artist_pid, user_rating,
             name, name_order, all_compilations, season_number, is_unknown, has_songs,
             sort_order, artist_order, sort_name, artist_count_calc)
         VALUES (?, 2, 0, 0, ?, 0, ?, ?, 0, 0, ?, 1, ?, ?, ?, 1)",
        params![
            entry.id,
            artist.id,
            name.unwrap_or("Unknown Album"),
            order,
            name.is_none(),
            item_order(db, "album", &entry)?,
            artist.order,
            name.map(sort_name),
        ],
    )?;
    Ok(entry)
}

fn find_or_add_composer(db: &Transaction, name: Option<&str>) -> Result<Entry, Error> {
    let existing = match name {
        Some(name) => find_named(db, "composer", name)?,
        None => find_unknown(db, "composer")?,
    };
    if let Some(entry) = existing {
        return Ok(entry);
    }
    let order = match name {
        None => UNKNOWN_ORDER,
        Some(name) => insert_order(
            db,
            &named_rows("composer"),
            name,
            ORDER_STEP,
            COMPOSER_ORDER,
        )?,
    };
    let id = next_id(db, "composer", "pid")?;
    let label = name.unwrap_or("Unknown Composer");
    db.execute(
        "INSERT INTO composer (pid, name, name_order, sort_name, is_unknown, has_music)
         VALUES (?, ?, ?, ?, ?, 1)",
        params![id, label, order, sort_name(label), name.is_none()],
    )?;
    Ok(Entry { id, order })
}

/// 장르. 다른 표와 달리 대소문자가 다르면 따로 두고, 번호도 이름마다 하나씩 준다.
fn find_or_add_genre(db: &Transaction, name: Option<&str>) -> Result<Entry, Error> {
    let existing = match name {
        Some(name) => find(
            db,
            "SELECT id, genre_order FROM genre_map WHERE genre = ?",
            [name],
        )?,
        None => find(
            db,
            "SELECT id, genre_order FROM genre_map WHERE is_unknown = 1",
            [],
        )?,
    };
    if let Some(entry) = existing {
        return Ok(entry);
    }
    let order = match name {
        None => UNKNOWN_ORDER,
        Some(name) => insert_order(
            db,
            &format!(
                "SELECT genre_order, genre FROM genre_map
                 WHERE genre_order < {UNKNOWN_ORDER} ORDER BY genre_order"
            ),
            name,
            1,
            GENRE_ORDER,
        )?,
    };
    let id = next_id(db, "genre_map", "id")?;
    db.execute(
        "INSERT INTO genre_map (id, genre, genre_order, is_unknown, has_music) VALUES (?, ?, ?, ?, 1)",
        params![id, name.unwrap_or("Unknown Genre"), order, name.is_none()],
    )?;
    Ok(Entry { id, order })
}

pub(crate) fn random_id() -> i64 {
    loop {
        let id = rand::random();
        if id != 0 {
            return id;
        }
    }
}
