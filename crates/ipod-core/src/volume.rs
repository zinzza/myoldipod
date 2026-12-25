//! 기기에 이미 있는 곡들의 소리 크기를 재어 적는다. 음악 파일은 읽기만 한다.

use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use rusqlite::params;

use crate::change::{Change, MusicFiles};
use crate::library::LIBRARY;
use crate::list::SongEntry;
use crate::loudness::measure_loudness;
use crate::remove::is_song_location;
use crate::{Device, Error};

/// 곡들의 음량을 맞추고, 소리를 잴 수 있던 곡 수를 돌려준다.
///
/// 한 곡을 잴 때마다 `progress`에 끝난 수를 알린다. 쓰기 전에 새 폴더 `backup_dir`에 백업하고,
/// 실패하면 되돌린다.
pub fn level_volumes(
    device: &Device,
    songs: &[&SongEntry],
    backup_dir: &Path,
    mut progress: impl FnMut(usize),
) -> Result<usize, Error> {
    let songs: Vec<(i64, PathBuf)> = songs
        .iter()
        .filter(|song| is_song_location(&song.location))
        .map(|song| (song.id, device.music_dir().join(&song.location)))
        .collect();
    let paths: Vec<&Path> = songs.iter().map(|(_, path)| &**path).collect();
    let mut measured = Vec::new();
    let mut done = 0;
    measure_loudness(&paths, &AtomicBool::new(false), |index, loudness| {
        measured.extend(loudness.map(|loudness| (songs[index].0, loudness.0)));
        done += 1;
        progress(done);
    });
    if measured.is_empty() {
        return Ok(0);
    }

    let mut change = Change::begin(device)?;
    change.edit(LIBRARY, |db| {
        for (song, energy) in &measured {
            let updated = db.execute(
                "UPDATE avformat_info SET volume_normalization_energy = ? WHERE item_pid = ?",
                params![energy, song],
            )?;
            if updated == 0 {
                return Err(Error::SongNotFound);
            }
        }
        Ok(())
    })?;
    let free_space = device.free_space()?;
    change.write(backup_dir, &MusicFiles::default(), free_space, |_| {})?;
    Ok(measured.len())
}
