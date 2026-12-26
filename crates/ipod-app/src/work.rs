//! 오래 걸리는 일을 화면과 따로 처리하고 결과를 메시지로 돌려준다.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::Duration;

use eframe::egui;
use ipod_core::{
    Backup, BackupReason, BackupStore, Cover, Device, Error, Exported, Listing, Loudness,
    PlaylistEdit, Progress, RestoreReport, SongEdit, SongEntry, SongToAdd, StoredFile, add_songs,
    edit_playlists, edit_songs, embedded_cover, export_songs, level_volumes, list_songs,
    measure_loudness, remove_songs, set_covers, tr, trf,
};

use crate::app::CoverTarget;
use crate::covers::{Album, CoverSearch, ImageSize, SearchError, Source};
use crate::playback::Sound;
use crate::queue::{ReadSong, ReadySong, SongReader};
use crate::settings::SettingsFile;

const DEVICE_POLL: Duration = Duration::from_secs(2);

pub type Speaker = dyn Fn(Vec<u8>) -> Result<Box<dyn Sound>, String> + Send + Sync;

pub type Eject = dyn Fn(&Device) -> Result<(), Error> + Send + Sync;

/// 앱이 바깥 세상과 만나는 곳. 테스트에서는 가짜로 바꾼다.
pub struct Services {
    pub find_devices: Box<dyn Fn() -> Result<Vec<Device>, Error> + Send>,
    pub eject: Box<Eject>,
    pub settings: SettingsFile,
    pub backups: BackupStore,
    pub covers: CoverSearch,
    /// 다른 프로그램에서 복사한 그림.
    pub clipboard: Box<dyn Fn() -> Option<Cover> + Send + Sync>,
    /// 음악 파일의 내용을 재생한다.
    pub speaker: Box<Speaker>,
}

pub enum Message {
    /// 연결된 기기가 바뀌었다.
    Devices(Result<Vec<Device>, String>),
    Library(Device, Box<Result<Library, String>>),
    Backups(Device, Result<Vec<BackupInfo>, String>),
    SongRead(Box<ReadSong>),
    /// 담아 둔 곡의 소리 크기.
    SongMeasured(PathBuf, Loudness),
    /// 넣을 수 없는 파일과 그 까닭.
    SongUnreadable(PathBuf, String),
    Progress(String, Option<f32>),
    Added(Result<Vec<u64>, String>),
    BackedUp(Result<PathBuf, String>),
    Ejected(Result<(), String>),
    /// 지운 백업 수.
    BackupsDeleted(Result<usize, String>),
    Restored(Result<RestoreReport, String>),
    /// 사진을 넣은 곡 수.
    CoversWritten(Result<usize, String>),
    /// 지운 곡 수와, 되돌릴 백업을 남겼는지.
    SongsRemoved(Result<usize, String>, bool),
    /// 정보를 고친 곡 수.
    SongsEdited(Result<usize, String>),
    /// 음량을 맞춘 곡 수와 소리를 잴 수 없던 곡 수.
    VolumesLeveled(Result<(usize, usize), String>),
    /// PC에 저장한 결과와 그 폴더.
    Exported(Result<Exported, String>, PathBuf),
    PlaylistsSaved(Result<(), String>),
    /// 음악 파일 안에서 찾은 사진과 그 사진이 들어 있던 곡들.
    EmbeddedCovers(Vec<(Arc<Cover>, Vec<i64>)>),
    CoverFile(CoverTarget, Result<Arc<Cover>, String>),
    /// 재생하기 시작한 소리.
    Playing(u64, Result<Box<dyn Sound>, String>),
    /// 서버 하나의 답. 한 번 검색하면 여러 번 올 수 있다.
    AlbumsFound(u64, Vec<Album>),
    /// 모든 서버가 답했다. 하나라도 성공하면 `Ok`다.
    SearchFinished(u64, Result<(), String>),
    CoverImage {
        generation: u64,
        index: usize,
        large: bool,
        cover: Option<Arc<Cover>>,
    },
}

/// 아이팟에 들어 있는 것.
pub struct Library {
    pub listing: Listing,
    pub free: u64,
    pub total: u64,
}

#[derive(Debug, Clone)]
pub struct BackupInfo {
    pub dir: PathBuf,
    /// 다른 백업과 함께 쓰는 파일도 들어 있다.
    pub files: Vec<StoredFile>,
    /// 음악 파일이 담긴 곡 수.
    pub songs: usize,
    /// 정리해도 되는 오래된 백업인지.
    pub outdated: bool,
}

impl BackupInfo {
    pub fn name(&self) -> String {
        let name = self.dir.file_name().unwrap_or_default();
        name.to_string_lossy().into_owned()
    }
}

/// 아이팟에 쓰는 동안 되돌릴 수 있게 해 주는 백업.
struct SafetyBackup {
    store: BackupStore,
    dir: PathBuf,
    /// 일이 끝난 뒤에도 남길지.
    keep: bool,
}

impl SafetyBackup {
    /// 남기지 않기로 했으면 지운다. 아이팟을 되돌리지 못했으면 복원할 수 있게 남긴다.
    fn finish<T>(&self, result: &Result<T, Error>) {
        let is_needed = matches!(result, Err(Error::RollbackFailed { .. }));
        if self.keep || is_needed || !self.dir.exists() {
            return;
        }
        // 지우지 못해도 아이팟에는 문제가 없고, 백업 화면에서 지울 수 있다.
        let _ = Backup::open(&self.dir).and_then(|backup| self.store.delete(backup));
    }
}

/// 메시지를 보내고 화면을 다시 그리게 한다.
#[derive(Clone)]
struct Outbox {
    sender: Sender<Message>,
    ctx: egui::Context,
}

impl Outbox {
    /// 앱이 끝났으면 `false`.
    fn send(&self, message: Message) -> bool {
        let sent = self.sender.send(message).is_ok();
        self.ctx.request_repaint();
        sent
    }
}

pub struct Worker {
    outbox: Outbox,
    inbox: Receiver<Message>,
    backups: BackupStore,
    covers: Arc<CoverSearch>,
    clipboard: Arc<dyn Fn() -> Option<Cover> + Send + Sync>,
    speaker: Arc<Speaker>,
    eject: Arc<Eject>,
    /// 담아 둔 곡의 소리를 재는 일을 멈추게 한다.
    stop_measuring: Arc<AtomicBool>,
}

impl Worker {
    pub fn start(ctx: &egui::Context, services: Services) -> (Self, SettingsFile) {
        let (sender, inbox) = mpsc::channel();
        let outbox = Outbox {
            sender,
            ctx: ctx.clone(),
        };
        let polling = outbox.clone();
        thread::spawn(move || watch_devices(&*services.find_devices, &polling));
        let worker = Self {
            outbox,
            inbox,
            backups: services.backups,
            covers: Arc::new(services.covers),
            clipboard: services.clipboard.into(),
            speaker: services.speaker.into(),
            eject: services.eject.into(),
            stop_measuring: Arc::default(),
        };
        (worker, services.settings)
    }

    pub fn receive(&self) -> Option<Message> {
        self.inbox.try_recv().ok()
    }

    fn spawn(&self, job: impl FnOnce(&Outbox) + Send + 'static) {
        let outbox = self.outbox.clone();
        thread::spawn(move || job(&outbox));
    }

    fn safety_backup(&self, reason: BackupReason, keep: bool) -> SafetyBackup {
        SafetyBackup {
            dir: self.backups.new_dir(reason),
            store: self.backups.clone(),
            keep,
        }
    }

    pub fn load_library(&self, device: &Device) {
        let device = device.clone();
        self.spawn(move |outbox| {
            let library = read_library(&device).map_err(|error| error.to_string());
            outbox.send(Message::Library(device, Box::new(library)));
        });
    }

    pub fn load_backups(&self, device: &Device) {
        let device = device.clone();
        let store = self.backups.clone();
        self.spawn(move |outbox| {
            let info = |(backup, outdated): (&Backup, bool)| BackupInfo {
                dir: backup.dir().to_owned(),
                files: backup.stored_files(),
                songs: backup.song_count(),
                outdated,
            };
            let backups = store
                .list(&device)
                .map(|backups| {
                    let outdated = BackupStore::outdated(&backups);
                    backups.iter().zip(outdated).map(info).collect()
                })
                .map_err(|error| error.to_string());
            outbox.send(Message::Backups(device, backups));
        });
    }

    /// 곡들을 읽어 화면에 보낸 뒤, 넣을 때 기다리지 않도록 소리 크기를 미리 잰다.
    pub fn read_songs(&self, paths: Vec<PathBuf>) {
        let stop = self.stop_measuring.clone();
        self.spawn(move |outbox| {
            let mut reader = SongReader::default();
            let mut readable = Vec::new();
            for path in paths {
                let message = match reader.read(&path) {
                    Ok(song) => {
                        readable.push(path);
                        Message::SongRead(Box::new(song))
                    }
                    Err(Error::Unplayable { reason, .. }) => {
                        Message::SongUnreadable(path, reason.to_string())
                    }
                    Err(_) => {
                        let reason = tr!("can't be opened", "열 수 없습니다");
                        Message::SongUnreadable(path, reason.to_owned())
                    }
                };
                if !outbox.send(message) {
                    return;
                }
            }
            measure_loudness(&readable, &stop, |index, loudness| {
                if let Some(loudness) = loudness {
                    outbox.send(Message::SongMeasured(readable[index].clone(), loudness));
                }
            });
        });
    }

    pub fn add_songs(&mut self, device: &Device, songs: Vec<ReadySong>, keep_backup: bool) {
        // 남은 곡은 넣으면서 잰다. 두 군데에서 재느라 느려지지 않게 한다.
        self.stop_measuring.store(true, Ordering::Relaxed);
        self.stop_measuring = Arc::default();
        let device = device.clone();
        let backup = self.safety_backup(BackupReason::Adding, keep_backup);
        self.spawn(move |outbox| {
            let to_add: Vec<SongToAdd> = songs
                .iter()
                .map(|song| SongToAdd {
                    audio: &song.audio,
                    cover: song.cover.as_deref(),
                })
                .collect();
            let report = |progress: Progress| {
                let (label, fraction) = describe(progress, backup.keep);
                outbox.send(Message::Progress(label, Some(fraction)));
            };
            let added = add_songs(&device, &to_add, &backup.dir, report);
            backup.finish(&added);
            let added = added
                .map(|_| songs.iter().map(|song| song.id).collect())
                .map_err(|error| error.to_string());
            outbox.send(Message::Added(added));
        });
    }

    pub fn write_covers(&self, device: &Device, covers: Vec<(i64, Arc<Cover>)>, keep_backup: bool) {
        let device = device.clone();
        let backup = self.safety_backup(BackupReason::Covers, keep_backup);
        self.spawn(move |outbox| {
            let covers: Vec<_> = covers
                .iter()
                .map(|(song, cover)| (*song, &**cover))
                .collect();
            let result = set_covers(&device, &covers, &backup.dir);
            backup.finish(&result);
            outbox.send(Message::CoversWritten(
                result
                    .map(|()| covers.len())
                    .map_err(|error| error.to_string()),
            ));
        });
    }

    pub fn remove_songs(&self, device: &Device, songs: Vec<i64>, keep_backup: bool) {
        let device = device.clone();
        let backup = self.safety_backup(BackupReason::Deleting, keep_backup);
        self.spawn(move |outbox| {
            let result = remove_songs(&device, &songs, &backup.dir);
            backup.finish(&result);
            outbox.send(Message::SongsRemoved(
                result
                    .map(|()| songs.len())
                    .map_err(|error| error.to_string()),
                backup.keep,
            ));
        });
    }

    pub fn edit_songs(&self, device: &Device, songs: Vec<i64>, edit: SongEdit, keep_backup: bool) {
        let device = device.clone();
        let backup = self.safety_backup(BackupReason::Editing, keep_backup);
        self.spawn(move |outbox| {
            let result = edit_songs(&device, &songs, &edit, &backup.dir);
            backup.finish(&result);
            outbox.send(Message::SongsEdited(
                result
                    .map(|()| songs.len())
                    .map_err(|error| error.to_string()),
            ));
        });
    }

    /// 곡들을 PC의 폴더에 저장한다. 아이팟은 읽기만 한다.
    pub fn export_songs(&self, device: &Device, songs: Vec<SongEntry>, folder: PathBuf) {
        let device = device.clone();
        self.spawn(move |outbox| {
            let songs: Vec<&SongEntry> = songs.iter().collect();
            let report = |index: usize, song: &SongEntry| {
                let (number, count, title) = (index + 1, songs.len(), &song.title);
                let label = trf!(
                    "Copying {number} of {count}: {title}",
                    "{number}/{count} 저장하는 중: {title}"
                );
                let fraction = index as f32 / count as f32;
                outbox.send(Message::Progress(label, Some(fraction)));
            };
            let result = export_songs(&device, &songs, &folder, report);
            let result = result.map_err(|error| error.to_string());
            outbox.send(Message::Exported(result, folder));
        });
    }

    /// 아이팟에 있는 곡들의 소리 크기를 재고, 음량을 맞출 값을 적는다.
    pub fn level_volumes(&self, device: &Device, songs: Vec<SongEntry>, keep_backup: bool) {
        let device = device.clone();
        let backup = self.safety_backup(BackupReason::Volume, keep_backup);
        self.spawn(move |outbox| {
            let songs: Vec<&SongEntry> = songs.iter().collect();
            let count = songs.len();
            let report = |done: usize| {
                let label = trf!(
                    "Measuring how loud the songs are… {done}/{count}",
                    "곡마다 소리 크기를 재는 중… {done}/{count}"
                );
                let fraction = 0.95 * done as f32 / count as f32;
                outbox.send(Message::Progress(label, Some(fraction)));
            };
            let result = level_volumes(&device, &songs, &backup.dir, report);
            backup.finish(&result);
            let result = result
                .map(|leveled| (leveled, count - leveled))
                .map_err(|error| error.to_string());
            outbox.send(Message::VolumesLeveled(result));
        });
    }

    pub fn save_playlists(&self, device: &Device, edits: Vec<PlaylistEdit>, keep_backup: bool) {
        let device = device.clone();
        let backup = self.safety_backup(BackupReason::Playlists, keep_backup);
        self.spawn(move |outbox| {
            let result = edit_playlists(&device, &edits, &backup.dir);
            backup.finish(&result);
            outbox.send(Message::PlaylistsSaved(
                result.map_err(|error| error.to_string()),
            ));
        });
    }

    /// 아이팟에 있는 음악 파일 안의 사진을 찾는다. `songs`는 (곡 번호, 파일 위치)다.
    pub fn read_embedded_covers(&self, device: &Device, songs: Vec<(i64, String)>) {
        let device = device.clone();
        self.spawn(move |outbox| {
            let mut found: Vec<(Arc<Cover>, Vec<i64>)> = Vec::new();
            for (index, (song, location)) in songs.iter().enumerate() {
                let (number, count) = (index + 1, songs.len());
                let label = trf!(
                    "Looking for covers inside music files… {number}/{count}",
                    "음악 파일에서 사진을 찾는 중… {number}/{count}"
                );
                let fraction = index as f32 / songs.len() as f32;
                if !outbox.send(Message::Progress(label, Some(fraction))) {
                    return;
                }
                let Some(cover) = embedded_cover(&device, location) else {
                    continue;
                };
                match found.iter_mut().find(|(known, _)| **known == cover) {
                    Some((_, songs)) => songs.push(*song),
                    None => found.push((Arc::new(cover), vec![*song])),
                }
            }
            outbox.send(Message::EmbeddedCovers(found));
        });
    }

    pub fn back_up(&self, device: &Device) {
        let device = device.clone();
        let store = self.backups.clone();
        self.spawn(move |outbox| {
            let backup = Backup::create(&device, &store.new_dir(BackupReason::Manual))
                .map(|backup| backup.dir().to_owned())
                .map_err(|error| error.to_string());
            outbox.send(Message::BackedUp(backup));
        });
    }

    pub fn eject(&self, device: &Device) {
        let device = device.clone();
        let eject = self.eject.clone();
        self.spawn(move |outbox| {
            let result = eject(&device).map_err(|error| error.to_string());
            outbox.send(Message::Ejected(result));
        });
    }

    pub fn delete_backups(&self, dirs: Vec<PathBuf>) {
        let store = self.backups.clone();
        self.spawn(move |outbox| {
            let delete = |dir: &PathBuf| store.delete(Backup::open(dir)?);
            let result = dirs.iter().try_for_each(delete);
            outbox.send(Message::BackupsDeleted(
                result
                    .map(|()| dirs.len())
                    .map_err(|error| error.to_string()),
            ));
        });
    }

    /// 지금 상태를 먼저 백업해 두고 복원한다.
    pub fn restore(&self, device: &Device, dir: &Path) {
        let device = device.clone();
        let dir = dir.to_owned();
        let store = self.backups.clone();
        self.spawn(move |outbox| {
            let restore = || {
                let backup = Backup::open(&dir)?;
                backup.verify()?;
                Backup::create(&device, &store.new_dir(BackupReason::Restoring))?;
                store.restore(&backup, &device)
            };
            let report = restore().map_err(|error| error.to_string());
            outbox.send(Message::Restored(report));
        });
    }

    /// 음악 파일을 통째로 읽어 재생한다. 듣는 동안 아이팟의 파일을 열어 두지 않아야 안전하게 뽑을 수 있다.
    pub fn play(&self, generation: u64, path: PathBuf) {
        let speaker = self.speaker.clone();
        self.spawn(move |outbox| {
            let song = std::fs::read(&path).map_err(|error| error.to_string());
            let sound = song.and_then(|song| speaker(song));
            outbox.send(Message::Playing(generation, sound));
        });
    }

    pub fn read_cover_file(&self, target: CoverTarget, path: PathBuf) {
        self.spawn(move |outbox| {
            let cover = std::fs::read(&path)
                .map_err(|error| format!("{}: {error}", path.display()))
                .and_then(|bytes| Cover::decode(&bytes).map_err(|error| error.to_string()));
            outbox.send(Message::CoverFile(target, cover.map(Arc::new)));
        });
    }

    pub fn paste_cover(&self, target: CoverTarget) {
        let clipboard = self.clipboard.clone();
        self.spawn(move |outbox| {
            let cover = clipboard().map(Arc::new).ok_or_else(|| {
                tr!(
                    "There is no copied picture. Copy one in your browser, then try again",
                    "복사한 그림이 없습니다. 브라우저에서 그림을 복사한 뒤 다시 눌러 주세요"
                )
                .to_owned()
            });
            outbox.send(Message::CoverFile(target, cover));
        });
    }

    /// 여러 서버에서 한꺼번에 음반을 찾고, 먼저 답한 것부터 보내며 작은 표지들을 내려받는다.
    pub fn search_covers(&self, generation: u64, artist: String, album: String) {
        let covers = self.covers.clone();
        self.spawn(move |outbox| {
            let progress = Mutex::new(SearchProgress {
                waiting: Source::ALL.len(),
                ..Default::default()
            });
            thread::scope(|scope| {
                for source in Source::ALL {
                    let (covers, artist, album) = (&covers, &artist, &album);
                    let progress = &progress;
                    scope.spawn(move || {
                        let found = covers.search(source, artist, album);
                        let (first, albums) = {
                            // 화면이 받는 순서와 번호가 어긋나지 않게 보낼 때까지 잠근다.
                            let mut progress =
                                progress.lock().unwrap_or_else(PoisonError::into_inner);
                            progress.report(outbox, generation, found)
                        };
                        download_all(covers, source, &albums, |index, cover| {
                            outbox.send(Message::CoverImage {
                                generation,
                                index: first + index,
                                large: false,
                                cover,
                            });
                        });
                    });
                }
            });
        });
    }

    pub fn load_large_cover(&self, generation: u64, index: usize, album: Album) {
        let covers = self.covers.clone();
        self.spawn(move |outbox| {
            let cover = download(&covers, &album, ImageSize::Large);
            outbox.send(Message::CoverImage {
                generation,
                index,
                large: true,
                cover,
            });
        });
    }
}

/// 여러 서버의 답을 모으는 중간 상태.
#[derive(Default)]
struct SearchProgress {
    waiting: usize,
    /// 지금까지 화면에 보낸 음반 수.
    sent: usize,
    succeeded: bool,
    error: Option<SearchError>,
}

impl SearchProgress {
    /// 서버 하나의 답을 화면에 보낸다. (첫 음반의 번호, 음반들)을 돌려준다.
    fn report(
        &mut self,
        outbox: &Outbox,
        generation: u64,
        found: Result<Vec<Album>, SearchError>,
    ) -> (usize, Vec<Album>) {
        let first = self.sent;
        let albums = match found {
            Ok(albums) => {
                self.succeeded = true;
                albums
            }
            Err(error) => {
                self.error.get_or_insert(error);
                Vec::new()
            }
        };
        if !albums.is_empty() {
            self.sent += albums.len();
            outbox.send(Message::AlbumsFound(generation, albums.clone()));
        }
        self.waiting -= 1;
        if self.waiting == 0 {
            let error = self.error.as_ref().filter(|_| !self.succeeded);
            let result = error.map_or(Ok(()), |error| Err(error.to_string()));
            outbox.send(Message::SearchFinished(generation, result));
        }
        (first, albums)
    }
}

/// 작은 표지들을 서버가 견딜 만큼 나누어 한꺼번에 받는다.
fn download_all(
    covers: &CoverSearch,
    source: Source,
    albums: &[Album],
    done: impl Fn(usize, Option<Arc<Cover>>) + Sync,
) {
    let count = source.downloads();
    thread::scope(|scope| {
        for start in 0..count {
            let done = &done;
            scope.spawn(move || {
                for (index, album) in albums.iter().enumerate().skip(start).step_by(count) {
                    done(index, download(covers, album, ImageSize::Small));
                }
            });
        }
    });
}

/// 표지가 없거나 받지 못했으면 `None`. 표지 하나를 못 받아도 나머지는 고를 수 있어 오류로 다루지 않는다.
fn download(covers: &CoverSearch, album: &Album, size: ImageSize) -> Option<Arc<Cover>> {
    let bytes = covers.image(album, size).ok()??;
    Cover::decode(&bytes).ok().map(Arc::new)
}

fn read_library(device: &Device) -> Result<Library, Error> {
    Ok(Library {
        listing: list_songs(device)?,
        free: device.free_space()?,
        total: device.total_space()?,
    })
}

fn watch_devices(find: &dyn Fn() -> Result<Vec<Device>, Error>, outbox: &Outbox) {
    let mut last = None;
    loop {
        let found = find().map_err(|error| error.to_string());
        if last.as_ref() != Some(&found) {
            if !outbox.send(Message::Devices(found.clone())) {
                return;
            }
            last = Some(found);
        }
        thread::sleep(DEVICE_POLL);
    }
}

/// `keeps_backup`가 아니면 백업한다고 알리지 않는다.
fn describe(progress: Progress, keeps_backup: bool) -> (String, f32) {
    match progress {
        Progress::Measuring { done, count } => {
            let label = trf!(
                "Measuring how loud the songs are… {done}/{count}",
                "곡마다 소리 크기를 재는 중… {done}/{count}"
            );
            (label, 0.15 * done as f32 / count as f32)
        }
        Progress::Preparing => {
            let label = match keeps_backup {
                true => tr!("Backing up and preparing…", "준비하고 백업하는 중…"),
                false => tr!("Preparing…", "준비하는 중…"),
            };
            (label.to_owned(), 0.15)
        }
        Progress::Copying {
            index,
            count,
            title,
        } => {
            let number = index + 1;
            let label = trf!(
                "Adding {number} of {count}: {title}",
                "{number}/{count} 넣는 중: {title}"
            );
            (label, 0.2 + 0.75 * index as f32 / count as f32)
        }
        Progress::Finishing => {
            let label = tr!(
                "Writing covers and the song list…",
                "앨범 사진과 곡 목록을 쓰는 중…"
            );
            (label.to_owned(), 0.95)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_a_backup_that_is_still_needed() {
        let folder = tempfile::TempDir::new().unwrap();
        let device = ipod_core::testing::empty_nano(&folder.path().join("ipod"), [7; 8]);
        let store = BackupStore::new(folder.path().join("backups"));
        let failed = || Box::new(Error::OtherDevice);
        let rolled_back = Error::RolledBack { cause: failed() };
        let stuck = Error::RollbackFailed {
            cause: failed(),
            rollback: failed(),
            backup: PathBuf::new(),
        };
        for (result, keep, is_left) in [
            (Ok(()), true, true),
            (Ok(()), false, false),
            (Err(rolled_back), false, false),
            // 이 백업을 복원해야 아이팟이 돌아온다.
            (Err(stuck), false, true),
        ] {
            let backup = SafetyBackup {
                dir: store.new_dir(BackupReason::Editing),
                store: store.clone(),
                keep,
            };
            // 쓰기 전에 실패해 백업이 없을 수도 있다.
            backup.finish(&result);
            Backup::create(&device, &backup.dir).unwrap();
            backup.finish(&result);
            assert_eq!(backup.dir.exists(), is_left, "{result:?}, {keep}");
            assert_eq!(store.list(&device).unwrap().len(), usize::from(is_left));
            if is_left {
                store.delete(Backup::open(&backup.dir).unwrap()).unwrap();
            }
        }
    }
}
