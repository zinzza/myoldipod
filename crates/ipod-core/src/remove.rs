//! 기기에서 곡을 지운다. 음악 파일은 백업에 담아 두어 복원할 수 있다.

use std::collections::HashSet;
use std::path::Path;

use rusqlite::{OptionalExtension, Transaction};

use crate::change::{Change, MusicFiles};
use crate::library::{self, DYNAMIC, LIBRARY, LOCATIONS};
use crate::{Device, Error};

/// 곡들을 지운다. 먼저 새 폴더 `backup_dir`에 음악 파일까지 백업하고, 실패하면 되돌린다.
pub fn remove_songs(device: &Device, songs: &[i64], backup_dir: &Path) -> Result<(), Error> {
    let songs: HashSet<i64> = songs.iter().copied().collect();
    if songs.is_empty() {
        return Ok(());
    }
    let mut change = Change::begin(device)?;
    let uses = change.image_uses_without(&songs)?;
    change.edit_artwork(&[], &uses)?;

    let (locations, size) = change.edit(LOCATIONS, |db| remove_locations(db, &songs))?;
    change.edit(LIBRARY, |db| {
        library::remove(db, &songs, size, library::device_now())
    })?;
    change.edit(DYNAMIC, |db| {
        for song in &songs {
            db.execute("DELETE FROM item_stats WHERE item_pid = ?", [song])?;
            db.execute("DELETE FROM rental_info WHERE item_pid = ?", [song])?;
        }
        Ok(())
    })?;

    let music = MusicFiles {
        // 파일이 이미 없는 곡도 목록에서는 지울 수 있어야 한다.
        removed: locations
            .into_iter()
            .filter(|location| device.music_dir().join(location).is_file())
            .collect(),
        ..MusicFiles::default()
    };
    let free_space = device.free_space()?;
    change.write(backup_dir, &music, free_space, |_| {})
}

/// 지운 곡들의 음악 파일 위치와 크기의 합을 돌려준다. 남은 곡도 쓰는 파일은 뺀다.
fn remove_locations(db: &Transaction, songs: &HashSet<i64>) -> Result<(Vec<String>, i64), Error> {
    let mut removed = Vec::new();
    let mut total = 0;
    for song in songs {
        let row: Option<(Option<String>, i64)> = db
            .query_row(
                "SELECT location, COALESCE(file_size, 0) FROM location WHERE item_pid = ?",
                [song],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        let Some((location, size)) = row else {
            continue;
        };
        total += size;
        if let Some(location) = location {
            if !is_song_location(&location) {
                return Err(Error::Format(
                    "A music file is in an unexpected place",
                    "음악 파일의 위치가 예상과 다릅니다",
                ));
            }
            removed.push(location);
        }
        db.execute("DELETE FROM location WHERE item_pid = ?", [song])?;
    }
    let mut kept = Vec::new();
    for location in removed {
        let used: bool = db.query_row(
            "SELECT EXISTS (SELECT 1 FROM location WHERE location = ? COLLATE NOCASE)",
            [&location],
            |row| row.get(0),
        )?;
        if !used && !kept.contains(&location) {
            kept.push(location);
        }
    }
    Ok((kept, total))
}

/// `F07/ABCD.mp3` 꼴인지. 음악 폴더 밖의 파일을 지우지 않게 한다.
pub(crate) fn is_song_location(location: &str) -> bool {
    let Some((folder, file)) = location.split_once('/') else {
        return false;
    };
    folder.len() == 3
        && folder.starts_with('F')
        && folder[1..].bytes().all(|byte| byte.is_ascii_digit())
        && !file.is_empty()
        && !file.starts_with('.')
        && !file.contains(['/', '\\', ':'])
}
