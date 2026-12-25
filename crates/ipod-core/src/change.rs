//! 기기를 고치는 한 번의 작업: PC의 사본에서 수정 → 백업 → 기기에 쓰기. 실패하면 되돌린다.

use std::collections::{BTreeSet, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

use rusqlite::Transaction;
use tempfile::TempDir;

use crate::artwork::{self, Cover, ImageUse, NewImage};
use crate::backup::{self, Backup};
use crate::library::{self, Staged};
use crate::{Device, Error, FileContext, signature};

/// 남은 공간을 셀 때 쓰는 FAT32의 가장 큰 할당 단위.
const CLUSTER_SIZE: u64 = 64 * 1024;
const SIGNATURE_FILE: &str = "Locations.itdb.cbk";

pub(crate) struct Change<'a> {
    device: &'a Device,
    staging: TempDir,
    edited: BTreeSet<&'static str>,
    /// 앨범 사진 파일의 (새 내용, 기기의 자리).
    artwork: Vec<(PathBuf, PathBuf)>,
}

/// DB와 함께 넣거나 지울 음악 파일.
#[derive(Default)]
pub(crate) struct MusicFiles<'a> {
    /// (PC의 파일, 기기의 자리).
    pub added: Vec<(&'a Path, PathBuf)>,
    /// `Music` 폴더 기준 경로. 지우기 전에 백업에 담는다.
    pub removed: Vec<String>,
}

pub(crate) enum Step {
    /// `MusicFiles::added`의 몇 번째를 복사하려 한다.
    Copying(usize),
    Finishing,
}

impl<'a> Change<'a> {
    /// 기기의 DB를 PC로 복사한다. 서명이 맞지 않는 기기는 고치지 않는다.
    pub fn begin(device: &'a Device) -> Result<Self, Error> {
        if !device.verify_signatures()?.locations {
            return Err(Error::Format(
                "Nothing was written because the iPod's database signature does not match",
                "아이팟의 DB 서명이 맞지 않아 쓰지 않았습니다",
            ));
        }
        let staging = tempfile::tempdir().map_err(Error::Staging)?;
        Staged::copy_from(device, staging.path())?;
        Ok(Self {
            device,
            staging,
            edited: BTreeSet::new(),
            artwork: Vec::new(),
        })
    }

    /// DB 사본 하나를 고친다.
    pub fn edit<T>(
        &mut self,
        name: &'static str,
        change: impl FnOnce(&Transaction) -> Result<T, Error>,
    ) -> Result<T, Error> {
        let mut connection = Staged::at(self.staging.path()).open(name)?;
        let transaction = connection.transaction()?;
        let result = change(&transaction)?;
        transaction.commit()?;
        let check: String = connection.query_row("PRAGMA integrity_check", [], |row| row.get(0))?;
        if check != "ok" {
            return Err(Error::Format(
                "The edited database is not valid",
                "고친 DB가 올바르지 않습니다",
            ));
        }
        connection.close().map_err(|(_, error)| error)?;
        self.edited.insert(name);
        Ok(result)
    }

    /// `songs`가 지금 쓰는 사진들을, 이 곡들을 뺀 나머지 곡이 어떻게 쓰는지 센다.
    pub fn image_uses_without(&self, songs: &HashSet<i64>) -> Result<Vec<ImageUse>, Error> {
        let db = Staged::at(self.staging.path()).open(library::LIBRARY)?;
        let mut statement =
            db.prepare("SELECT pid, artwork_cache_id FROM item WHERE artwork_cache_id > 0")?;
        let rows: Vec<(i64, u32)> = statement
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<Result<_, _>>()?;
        let touched: BTreeSet<u32> = rows
            .iter()
            .filter(|(song, _)| songs.contains(song))
            .map(|(_, image)| *image)
            .collect();
        let uses = touched.into_iter().map(|image| {
            let mut others = rows
                .iter()
                .filter(|(song, used)| *used == image && !songs.contains(song));
            let song = others.next().map(|(song, _)| *song);
            ImageUse {
                image,
                song: song.unwrap_or(0),
                song_count: song.map_or(0, |_| others.count() as u32 + 1),
            }
        });
        Ok(uses.collect())
    }

    /// 곡들의 표지를 더하고 기존 사진의 쓰임을 고친다. 곡마다 사진 번호를 돌려준다.
    ///
    /// 표지가 같은 곡끼리는 사진 하나를 함께 쓴다.
    pub fn edit_artwork(
        &mut self,
        covers: &[(i64, Option<&Cover>)],
        uses: &[ImageUse],
    ) -> Result<Vec<Option<u32>>, Error> {
        let mut images: Vec<NewImage> = Vec::new();
        let mut image_of_song = Vec::new();
        for &(song, cover) in covers {
            image_of_song.push(cover.map(|cover| {
                let existing = images.iter().position(|image| image.cover == cover);
                let index = existing.unwrap_or_else(|| {
                    images.push(NewImage {
                        cover,
                        song,
                        song_count: 0,
                    });
                    images.len() - 1
                });
                images[index].song_count += 1;
                index
            }));
        }
        if images.is_empty() && uses.is_empty() {
            return Ok(vec![None; covers.len()]);
        }

        let dir = self.device.artwork_dir();
        let database_path = dir.join("ArtworkDB");
        let database = fs::read(&database_path).at(&database_path)?;
        let updated = artwork::update(&database, &images, uses, |name| {
            let path = dir.join(name);
            // 사진이 하나도 없던 기기에는 파일이 없을 수 있다.
            match path.exists() {
                true => fs::read(&path).at(&path),
                false => Ok(Vec::new()),
            }
        })?;
        let database = ("ArtworkDB".to_owned(), updated.database);
        for (name, contents) in updated.thumbnails.into_iter().chain([database]) {
            let path = self.staging.path().join(&name);
            fs::write(&path, contents).at(&path)?;
            self.artwork.push((path, dir.join(name)));
        }
        let image_id = |index: Option<usize>| index.map(|index| updated.image_ids[index]);
        Ok(image_of_song.into_iter().map(image_id).collect())
    }

    /// 새 폴더 `backup_dir`에 백업하고 기기에 쓴다. 쓰다가 실패하면 모두 되돌린다.
    ///
    /// `free_space`보다 많이 필요하면 아무것도 쓰지 않는다.
    pub fn write(
        self,
        backup_dir: &Path,
        music: &MusicFiles,
        free_space: u64,
        mut progress: impl FnMut(Step),
    ) -> Result<(), Error> {
        let installs = self.installs()?;
        let needed = space_needed(&installs, music)?;
        if needed > free_space {
            return Err(Error::NotEnoughSpace {
                needed,
                free: free_space,
            });
        }

        let backup = Backup::create_with_music(self.device, backup_dir, &music.removed)?;
        // 여기서부터 기기에 쓴다. DB가 없는 파일을 가리키지 않도록 새 음악은 DB보다 먼저 쓰고,
        // 지울 음악은 DB를 다 쓴 뒤에 지운다.
        let mut write = || {
            for (index, (from, target)) in music.added.iter().enumerate() {
                progress(Step::Copying(index));
                backup::install(from, target)?;
            }
            progress(Step::Finishing);
            for (from, target) in &installs {
                backup::install(from, target)?;
            }
            if !self.device.verify_signatures()?.locations {
                return Err(Error::Format(
                    "The signature did not match after writing",
                    "쓴 뒤에 확인한 서명이 맞지 않습니다",
                ));
            }
            for location in &music.removed {
                let path = self.device.music_dir().join(location);
                fs::remove_file(&path).at(&path)?;
            }
            Ok(())
        };
        write().map_err(|cause| roll_back(self.device, &backup, music, cause))
    }

    /// 기기에 쓸 파일들의 (새 내용, 기기의 자리).
    fn installs(&self) -> Result<Vec<(PathBuf, PathBuf)>, Error> {
        let mut installs = self.artwork.clone();
        let library_dir = self.device.library_dir();
        if self.edited.contains(library::LOCATIONS) {
            let path = self.staging.path().join(library::LOCATIONS);
            let signed = fs::read(&path).at(&path)?;
            let cbk = signature::sign_locations(&signed, self.device.id(), &rand::random());
            let path = self.staging.path().join(SIGNATURE_FILE);
            fs::write(&path, cbk).at(&path)?;
            installs.push((path, library_dir.join(SIGNATURE_FILE)));
        }
        for name in &self.edited {
            installs.push((self.staging.path().join(name), library_dir.join(name)));
        }
        Ok(installs)
    }
}

/// 파일마다 옆에 새로 쓴 뒤 바꿔 넣으므로, 늘어나는 만큼에 가장 큰 파일 하나가 더 필요하다.
fn space_needed(installs: &[(PathBuf, PathBuf)], music: &MusicFiles) -> Result<u64, Error> {
    let mut growth = 0;
    let mut largest = 0;
    for (from, target) in installs {
        let new = fs::metadata(from).at(from)?.len();
        let old = fs::metadata(target).map_or(0, |old| old.len());
        let new = new.next_multiple_of(CLUSTER_SIZE);
        growth += new.saturating_sub(old.next_multiple_of(CLUSTER_SIZE));
        largest = largest.max(new);
    }
    for (from, _) in &music.added {
        let size = fs::metadata(from).at(from)?.len();
        growth += size.next_multiple_of(CLUSTER_SIZE);
    }
    Ok(growth + largest)
}

fn roll_back(device: &Device, backup: &Backup, music: &MusicFiles, cause: Error) -> Error {
    let cause = Box::new(cause);
    let restored = backup.restore(device).and_then(|_| {
        for (_, path) in &music.added {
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
