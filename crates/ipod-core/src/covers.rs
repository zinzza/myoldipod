//! 기기에 이미 있는 곡의 앨범 사진을 채우거나 바꾼다.

use std::collections::HashSet;
use std::path::Path;

use rusqlite::params;

use crate::change::{Change, MusicFiles};
use crate::library::LIBRARY;
use crate::{AudioFile, Cover, Device, Error};

/// 곡들에 앨범 사진을 넣는다. 이미 있던 사진은 새 사진으로 바뀐다.
///
/// `covers`는 (곡 번호, 표지)다. 먼저 새 폴더 `backup_dir`에 백업하고, 실패하면 되돌린다.
pub fn set_covers(
    device: &Device,
    covers: &[(i64, &Cover)],
    backup_dir: &Path,
) -> Result<(), Error> {
    if covers.is_empty() {
        return Ok(());
    }
    let songs: HashSet<i64> = covers.iter().map(|(song, _)| *song).collect();
    if songs.len() != covers.len() {
        return Err(Error::Format(
            "A song cannot have two covers",
            "한 곡에 표지를 두 개 넣을 수 없습니다",
        ));
    }
    let mut change = Change::begin(device)?;
    let uses = change.image_uses_without(&songs)?;
    let requested: Vec<_> = covers
        .iter()
        .map(|&(song, cover)| (song, Some(cover)))
        .collect();
    let images = change.edit_artwork(&requested, &uses)?;
    change.edit(LIBRARY, |db| {
        for (&(song, _), image) in covers.iter().zip(&images) {
            let updated = db.execute(
                "UPDATE item SET artwork_status = 1, artwork_cache_id = ? WHERE pid = ?",
                params![image, song],
            )?;
            if updated != 1 {
                return Err(Error::SongNotFound);
            }
            db.execute(
                "UPDATE album SET artwork_item_pid = ?1
                 WHERE pid = (SELECT album_pid FROM item WHERE pid = ?1)
                   AND is_unknown = 0 AND COALESCE(artwork_item_pid, 0) = 0",
                [song],
            )?;
        }
        Ok(())
    })?;
    let free_space = device.free_space()?;
    change.write(backup_dir, &MusicFiles::default(), free_space, |_| {})
}

/// 기기의 음악 파일 안에 들어 있는 앨범 사진. 없거나 읽을 수 없으면 `None`.
///
/// `location`은 `SongEntry::location`이다.
pub fn embedded_cover(device: &Device, location: &str) -> Option<Cover> {
    let song = AudioFile::read(&device.music_dir().join(location)).ok()?;
    Cover::decode(&song.embedded_cover?).ok()
}
