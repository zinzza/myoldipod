//! 곡들을 기기에 넣는다: 백업 → PC의 사본에서 DB 수정 → 기기에 쓰기.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use rand::seq::IndexedRandom;

use crate::artwork::{self, Cover, NewImage};
use crate::backup::{self, Backup};
use crate::library::{self, NewSong, Staged};
use crate::{Device, Error, FileContext, Mp3, signature};

/// 1970년부터 2001년 1월 1일(UTC)까지의 초. 기기의 시각은 2001년부터 센다.
const DEVICE_EPOCH: u64 = 978_307_200;
/// 남은 공간을 셀 때 쓰는 FAT32의 가장 큰 할당 단위.
const CLUSTER_SIZE: u64 = 64 * 1024;
const SIGNATURE_FILE: &str = "Locations.itdb.cbk";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AddedSong {
    /// 기기에 저장된 음악 파일.
    pub path: PathBuf,
    pub has_artwork: bool,
}

/// 넣을 곡 하나.
#[derive(Debug, Clone, Copy)]
pub struct SongToAdd<'a> {
    pub mp3: &'a Mp3,
    pub cover: Option<&'a Cover>,
}

/// 곡을 넣는 동안의 진행 상황.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Progress<'a> {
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

/// MP3들을 앨범 사진과 함께 기기에 넣는다. 결과는 `songs`와 같은 순서다.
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
    progress(Progress::Preparing);
    if !device.verify_signatures()?.locations {
        return Err(Error::Format(
            "아이팟의 DB 서명이 맞지 않아 쓰지 않았습니다",
        ));
    }
    let staging = tempfile::tempdir().map_err(Error::Staging)?;
    let staged = Staged::copy_from(device, staging.path())?;
    let locations = choose_locations(device, songs.len())?;
    let ids: Vec<i64> = songs.iter().map(|_| library::random_id()).collect();

    let mut installs: Vec<(PathBuf, PathBuf)> = Vec::new();
    let artwork_ids = stage_artwork(device, songs, &ids, staging.path(), &mut installs)?;

    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs().saturating_sub(DEVICE_EPOCH));
    let mut new_songs = Vec::new();
    for (i, song) in songs.iter().enumerate() {
        new_songs.push(NewSong {
            id: ids[i],
            mp3: song.mp3,
            file_size: fs::metadata(&song.mp3.path).at(&song.mp3.path)?.len(),
            location: &locations[i].0,
            artwork: artwork_ids[i],
            now: now as i64,
        });
    }
    staged.add(&new_songs)?;

    let locations_path = staged.path(library::LOCATIONS);
    let signed = fs::read(&locations_path).at(&locations_path)?;
    let cbk = signature::sign_locations(&signed, device.id(), &rand::random());
    let cbk_path = staging.path().join(SIGNATURE_FILE);
    fs::write(&cbk_path, cbk).at(&cbk_path)?;
    let library_dir = device.library_dir();
    installs.push((cbk_path, library_dir.join(SIGNATURE_FILE)));
    for name in [library::LIBRARY, library::DYNAMIC, library::LOCATIONS] {
        installs.push((staged.path(name), library_dir.join(name)));
    }

    // 다른 파일은 옆에 새로 쓴 뒤 바꿔 넣으므로 잠시 두 벌이 된다. 넉넉하게 전체 크기로 센다.
    let mut needed: u64 = new_songs
        .iter()
        .map(|song| song.file_size.next_multiple_of(CLUSTER_SIZE))
        .sum();
    for (from, _) in &installs {
        let size = fs::metadata(from).at(from)?.len();
        needed += size.next_multiple_of(CLUSTER_SIZE);
    }
    if needed > free_space {
        return Err(Error::NotEnoughSpace {
            needed,
            free: free_space,
        });
    }

    let backup = Backup::create(device, backup_dir)?;
    // 여기서부터 기기에 쓴다. 음악 파일이 먼저 있어야 DB가 없는 파일을 가리키지 않는다.
    let mut write = || {
        for (index, (song, (_, target))) in songs.iter().zip(&locations).enumerate() {
            progress(Progress::Copying {
                index,
                count: songs.len(),
                title: &song.mp3.tags.title,
            });
            backup::install(&song.mp3.path, target)?;
        }
        progress(Progress::Finishing);
        for (from, target) in &installs {
            backup::install(from, target)?;
        }
        match device.verify_signatures()?.locations {
            true => Ok(()),
            false => Err(Error::Format("쓴 뒤에 확인한 서명이 맞지 않습니다")),
        }
    };
    if let Err(cause) = write() {
        return Err(roll_back(device, &backup, &locations, cause));
    }
    let added = locations.into_iter().zip(artwork_ids);
    Ok(added
        .map(|((_, path), artwork)| AddedSong {
            path,
            has_artwork: artwork.is_some(),
        })
        .collect())
}

/// 앨범 사진을 덧붙인 파일들을 `staging`에 만들고, 곡마다 사진 번호를 돌려준다.
fn stage_artwork(
    device: &Device,
    songs: &[SongToAdd],
    ids: &[i64],
    staging: &Path,
    installs: &mut Vec<(PathBuf, PathBuf)>,
) -> Result<Vec<Option<u32>>, Error> {
    let mut images: Vec<NewImage> = Vec::new();
    let mut image_of_song = Vec::new();
    for (song, &id) in songs.iter().zip(ids) {
        let Some(cover) = song.cover else {
            image_of_song.push(None);
            continue;
        };
        let index = match images.iter().position(|image| image.cover == cover) {
            Some(index) => {
                images[index].song_count += 1;
                index
            }
            None => {
                images.push(NewImage {
                    cover,
                    song: id,
                    song_count: 1,
                });
                images.len() - 1
            }
        };
        image_of_song.push(Some(index));
    }
    if images.is_empty() {
        return Ok(vec![None; songs.len()]);
    }

    let dir = device.artwork_dir();
    let database_path = dir.join("ArtworkDB");
    let database = fs::read(&database_path).at(&database_path)?;
    let appended = artwork::append(&database, &images, |name| {
        let path = dir.join(name);
        // 사진이 하나도 없던 기기에는 파일이 없을 수 있다.
        match path.exists() {
            true => Ok(fs::metadata(&path).at(&path)?.len()),
            false => Ok(0),
        }
    })?;
    for thumbnail in &appended.thumbnails {
        let target = dir.join(&thumbnail.file_name);
        let mut pixels = match thumbnail.offset {
            0 => Vec::new(),
            _ => fs::read(&target).at(&target)?,
        };
        debug_assert_eq!(pixels.len(), thumbnail.offset as usize);
        pixels.extend(&thumbnail.pixels);
        let path = staging.join(&thumbnail.file_name);
        fs::write(&path, &pixels).at(&path)?;
        installs.push((path, target));
    }
    let path = staging.join("ArtworkDB");
    fs::write(&path, &appended.database).at(&path)?;
    installs.push((path, database_path));

    let image_id = |index: Option<usize>| index.map(|index| appended.image_ids[index]);
    Ok(image_of_song.into_iter().map(image_id).collect())
}

fn roll_back(device: &Device, backup: &Backup, music: &[(String, PathBuf)], cause: Error) -> Error {
    let cause = Box::new(cause);
    let restored = backup.restore(device).and_then(|_| {
        for (_, path) in music {
            if path.exists() {
                fs::remove_file(path).at(path)?;
            }
        }
        Ok(())
    });
    match restored {
        Ok(()) => Error::RolledBack { cause },
        Err(rollback) => Error::RollbackFailed {
            cause,
            rollback: Box::new(rollback),
            backup: backup.dir().to_owned(),
        },
    }
}

/// 이미 있는 `F00`~ 폴더에서 겹치지 않는 네 글자 이름을 `count`개 고른다.
///
/// `Music` 폴더 기준 경로와 전체 경로를 돌려준다.
fn choose_locations(device: &Device, count: usize) -> Result<Vec<(String, PathBuf)>, Error> {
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
        return Err(Error::Format("아이팟에 음악 폴더가 없습니다"));
    }
    let mut rng = rand::rng();
    let mut chosen: Vec<(String, PathBuf)> = Vec::new();
    while chosen.len() < count {
        let folder = folders.choose(&mut rng).expect("위에서 확인했다");
        let name: String = std::iter::repeat_with(|| char::from(rand::random_range(b'A'..=b'Z')))
            .take(4)
            .collect();
        let location = format!("{folder}/{name}.mp3");
        let path = music.join(folder).join(format!("{name}.mp3"));
        if !path.exists() && chosen.iter().all(|(other, _)| *other != location) {
            chosen.push((location, path));
        }
    }
    Ok(chosen)
}
