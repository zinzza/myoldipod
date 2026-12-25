//! 곡 하나를 기기에 넣는다: 백업 → PC의 사본에서 DB 수정 → 기기에 쓰기.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use rand::seq::IndexedRandom;

use crate::artwork::{self, Cover};
use crate::backup::{self, Backup};
use crate::library::{self, NewSong, Staged};
use crate::{Device, Error, FileContext, Mp3, signature};

/// 1970년부터 2001년 1월 1일(UTC)까지의 초. 기기의 시각은 2001년부터 센다.
const DEVICE_EPOCH: u64 = 978_307_200;
const SIGNATURE_FILE: &str = "Locations.itdb.cbk";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AddedSong {
    /// 기기에 저장된 음악 파일.
    pub path: PathBuf,
    pub has_artwork: bool,
}

/// MP3 한 곡을 앨범 사진과 함께 기기에 넣는다.
///
/// 먼저 새 폴더 `backup_dir`에 백업한다. 기기에 쓰다가 실패하면 그 백업으로 되돌린다.
pub fn add_song(
    device: &Device,
    mp3: &Mp3,
    cover: Option<&Cover>,
    backup_dir: &Path,
) -> Result<AddedSong, Error> {
    if !device.verify_signatures()?.locations {
        return Err(Error::Format(
            "아이팟의 DB 서명이 맞지 않아 쓰지 않았습니다",
        ));
    }
    let staging = tempfile::tempdir().map_err(Error::Staging)?;
    let staged = Staged::copy_from(device, staging.path())?;
    let (location, music_path) = choose_location(device)?;

    let id = library::random_id();
    let mut installs: Vec<(PathBuf, PathBuf)> = Vec::new();
    let mut stage = |name: &str, target: PathBuf, contents: &[u8]| {
        let path = staging.path().join(name);
        fs::write(&path, contents).at(&path)?;
        installs.push((path, target));
        Ok::<_, Error>(())
    };

    let mut artwork_id = None;
    if let Some(cover) = cover {
        let dir = device.artwork_dir();
        let database_path = dir.join("ArtworkDB");
        let database = fs::read(&database_path).at(&database_path)?;
        let read_pixels = |name: &str| {
            let path = dir.join(name);
            // 사진이 하나도 없던 기기에는 파일이 없을 수 있다.
            if path.exists() {
                fs::read(&path).at(&path)
            } else {
                Ok(Vec::new())
            }
        };
        let appended = artwork::append(&database, id, cover, |name| {
            Ok(read_pixels(name)?.len() as u64)
        })?;
        for thumbnail in &appended.thumbnails {
            let mut pixels = read_pixels(&thumbnail.file_name)?;
            debug_assert_eq!(pixels.len(), thumbnail.offset as usize);
            pixels.extend(&thumbnail.pixels);
            stage(
                &thumbnail.file_name,
                dir.join(&thumbnail.file_name),
                &pixels,
            )?;
        }
        stage("ArtworkDB", database_path, &appended.database)?;
        artwork_id = Some(appended.image_id);
    }

    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs().saturating_sub(DEVICE_EPOCH));
    staged.add(&NewSong {
        id,
        mp3,
        file_size: fs::metadata(&mp3.path).at(&mp3.path)?.len(),
        location: &location,
        artwork: artwork_id,
        now: now as i64,
    })?;

    let locations_path = staged.path(library::LOCATIONS);
    let locations = fs::read(&locations_path).at(&locations_path)?;
    let cbk = signature::sign_locations(&locations, device.id(), &rand::random());
    let library_dir = device.library_dir();
    stage(SIGNATURE_FILE, library_dir.join(SIGNATURE_FILE), &cbk)?;
    for name in [library::LIBRARY, library::DYNAMIC, library::LOCATIONS] {
        installs.push((staged.path(name), library_dir.join(name)));
    }

    let backup = Backup::create(device, backup_dir)?;
    // 여기서부터 기기에 쓴다. 음악 파일이 먼저 있어야 DB가 없는 파일을 가리키지 않는다.
    let written = backup::install(&mp3.path, &music_path).and_then(|()| {
        for (from, target) in &installs {
            backup::install(from, target)?;
        }
        match device.verify_signatures()?.locations {
            true => Ok(()),
            false => Err(Error::Format("쓴 뒤에 확인한 서명이 맞지 않습니다")),
        }
    });
    match written {
        Ok(()) => Ok(AddedSong {
            path: music_path,
            has_artwork: artwork_id.is_some(),
        }),
        Err(cause) => Err(roll_back(device, &backup, &music_path, cause)),
    }
}

fn roll_back(device: &Device, backup: &Backup, music_path: &Path, cause: Error) -> Error {
    let cause = Box::new(cause);
    let restored = backup.restore(device).and_then(|_| {
        if music_path.exists() {
            fs::remove_file(music_path).at(music_path)?;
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

/// 이미 있는 `F00`~ 폴더 가운데 하나에 겹치지 않는 네 글자 이름을 고른다.
fn choose_location(device: &Device) -> Result<(String, PathBuf), Error> {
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
    let mut rng = rand::rng();
    let folder = folders
        .choose(&mut rng)
        .ok_or(Error::Format("아이팟에 음악 폴더가 없습니다"))?;
    loop {
        let name: String = std::iter::repeat_with(|| char::from(rand::random_range(b'A'..=b'Z')))
            .take(4)
            .collect();
        let location = format!("{folder}/{name}.mp3");
        let path = music.join(folder).join(format!("{name}.mp3"));
        if !path.exists() {
            return Ok((location, path));
        }
    }
}
