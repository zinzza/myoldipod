//! 곡들을 기기에 넣는다.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use rand::seq::IndexedRandom;

use crate::change::{Change, MusicFiles, Step};
use crate::library::{self, NewSong};
use crate::loudness::measure_loudness;
use crate::{AudioFile, Cover, Device, Error, FileContext};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AddedSong {
    /// 기기에 저장된 음악 파일.
    pub path: PathBuf,
    pub has_artwork: bool,
}

/// 넣을 곡 하나.
#[derive(Debug, Clone, Copy)]
pub struct SongToAdd<'a> {
    pub audio: &'a AudioFile,
    pub cover: Option<&'a Cover>,
}

/// 곡을 넣는 동안의 진행 상황.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Progress<'a> {
    /// 곡마다 다른 소리 크기를 재는 중. `done`곡을 끝냈다.
    Measuring { done: usize, count: usize },
    /// PC에서 준비하고 백업하는 중.
    Preparing,
    /// 음악 파일을 복사하는 중. `index`는 0부터 센다.
    Copying {
        index: usize,
        count: usize,
        title: &'a str,
    },
    /// 앨범 사진과 곡 목록을 쓰는 중.
    Finishing,
}

/// 곡들을 앨범 사진과 함께 기기에 넣는다. 결과는 `songs`와 같은 순서다.
///
/// 먼저 새 폴더 `backup_dir`에 백업한다. 기기에 쓰다가 실패하면 그 백업으로 모두 되돌린다.
/// 표지가 같은 곡끼리는 사진 하나를 함께 쓴다.
pub fn add_songs(
    device: &Device,
    songs: &[SongToAdd],
    backup_dir: &Path,
    progress: impl FnMut(Progress),
) -> Result<Vec<AddedSong>, Error> {
    let free_space = device.free_space()?;
    add_songs_within(device, songs, backup_dir, free_space, progress)
}

pub(crate) fn add_songs_within(
    device: &Device,
    songs: &[SongToAdd],
    backup_dir: &Path,
    free_space: u64,
    mut progress: impl FnMut(Progress),
) -> Result<Vec<AddedSong>, Error> {
    if songs.is_empty() {
        return Ok(Vec::new());
    }
    let energies = measure_missing(songs, &mut progress);
    progress(Progress::Preparing);
    let mut change = Change::begin(device)?;
    let extensions: Vec<_> = songs
        .iter()
        .map(|song| song.audio.format.file_extension())
        .collect();
    let locations = choose_locations(device, &extensions)?;
    let covers: Vec<_> = songs
        .iter()
        .map(|song| (library::random_id(), song.cover))
        .collect();
    let artwork_ids = change.edit_artwork(&covers, &[])?;

    let now = library::device_now();
    let mut new_songs = Vec::new();
    for (i, song) in songs.iter().enumerate() {
        new_songs.push(NewSong {
            id: covers[i].0,
            audio: song.audio,
            file_size: fs::metadata(&song.audio.path).at(&song.audio.path)?.len(),
            location: &locations[i].0,
            artwork: artwork_ids[i],
            energy: energies[i],
            now,
        });
    }
    library::add(&mut change, &new_songs)?;

    let targets = locations.iter().map(|(_, path)| path.clone());
    let music = MusicFiles {
        added: songs
            .iter()
            .map(|song| song.audio.path.as_path())
            .zip(targets)
            .collect(),
        ..MusicFiles::default()
    };
    change.write(backup_dir, &music, free_space, |step| {
        progress(match step {
            Step::Copying(index) => Progress::Copying {
                index,
                count: songs.len(),
                title: &songs[index].audio.tags.title,
            },
            Step::Finishing => Progress::Finishing,
        });
    })?;
    let added = locations.into_iter().zip(artwork_ids);
    Ok(added
        .map(|((_, path), artwork)| AddedSong {
            path,
            has_artwork: artwork.is_some(),
        })
        .collect())
}

/// 곡마다 DB에 적을 소리 크기. 미리 재지 않은 곡은 지금 재고, 잴 수 없으면 0이다.
fn measure_missing(songs: &[SongToAdd], progress: &mut impl FnMut(Progress)) -> Vec<i64> {
    let known = |song: &SongToAdd| song.audio.loudness.map_or(0, |loudness| loudness.0);
    let mut energies: Vec<i64> = songs.iter().map(known).collect();
    let missing: Vec<usize> = (0..songs.len())
        .filter(|&i| songs[i].audio.loudness.is_none())
        .collect();
    let paths: Vec<&Path> = missing.iter().map(|&i| &*songs[i].audio.path).collect();
    let (mut done, count) = (0, missing.len());
    if count > 0 {
        progress(Progress::Measuring { done, count });
    }
    measure_loudness(&paths, &AtomicBool::new(false), |index, loudness| {
        energies[missing[index]] = loudness.map_or(0, |loudness| loudness.0);
        done += 1;
        progress(Progress::Measuring { done, count });
    });
    energies
}

/// 이미 있는 `F00`~ 폴더에서 확장자마다 겹치지 않는 네 글자 이름을 하나씩 고른다.
///
/// `Music` 폴더 기준 경로와 전체 경로를 돌려준다.
fn choose_locations(device: &Device, extensions: &[&str]) -> Result<Vec<(String, PathBuf)>, Error> {
    let music = device.music_dir();
    let mut folders = Vec::new();
    for entry in fs::read_dir(&music).at(&music)? {
        let entry = entry.at(&music)?;
        let name = entry.file_name().to_string_lossy().into_owned();
        let is_numbered = name.len() == 3
            && name.starts_with('F')
            && name[1..].bytes().all(|byte| byte.is_ascii_digit());
        if is_numbered && entry.path().is_dir() {
            folders.push(name);
        }
    }
    if folders.is_empty() {
        return Err(Error::Format(
            "The iPod has no music folder",
            "아이팟에 음악 폴더가 없습니다",
        ));
    }
    let mut rng = rand::rng();
    let mut chosen: Vec<(String, PathBuf)> = Vec::new();
    while let Some(extension) = extensions.get(chosen.len()) {
        let folder = folders.choose(&mut rng).expect("위에서 확인했다");
        let name: String = std::iter::repeat_with(|| char::from(rand::random_range(b'A'..=b'Z')))
            .take(4)
            .collect();
        let location = format!("{folder}/{name}.{extension}");
        let path = music.join(folder).join(format!("{name}.{extension}"));
        if !path.exists() && chosen.iter().all(|(other, _)| *other != location) {
            chosen.push((location, path));
        }
    }
    Ok(chosen)
}
