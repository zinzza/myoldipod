//! 오래 걸리는 일을 화면과 따로 처리하고 결과를 메시지로 돌려준다.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::Duration;

use eframe::egui;
use ipod_core::{
    Backup, BackupStore, Cover, Device, Error, Listing, PlaylistEdit, Progress, RestoreReport,
    SongToAdd, add_songs, edit_playlists, embedded_cover, list_songs, remove_songs, set_covers,
};

use crate::app::CoverTarget;
use crate::covers::{Album, CoverSearch, ImageSize};
use crate::queue::{ReadSong, ReadySong, SongReader};

const DEVICE_POLL: Duration = Duration::from_secs(2);
/// 한꺼번에 내려받는 표지 수.
const DOWNLOADS: usize = 4;

/// 앱이 바깥 세상과 만나는 곳. 테스트에서는 가짜로 바꾼다.
pub struct Services {
    pub find_devices: Box<dyn Fn() -> Result<Vec<Device>, Error> + Send>,
    pub backups: BackupStore,
    pub covers: CoverSearch,
}

pub enum Message {
    /// 연결된 기기가 바뀌었다.
    Devices(Result<Vec<Device>, String>),
    Library(Device, Box<Result<Library, String>>),
    Backups(Device, Result<Vec<BackupInfo>, String>),
    SongRead(Box<ReadSong>),
    SongUnreadable(PathBuf),
    Progress(String, Option<f32>),
    Added(Result<Vec<u64>, String>),
    BackedUp(Result<PathBuf, String>),
    Restored(Result<RestoreReport, String>),
    /// 사진을 넣은 곡 수.
    CoversWritten(Result<usize, String>),
    /// 지운 곡 수.
    SongsRemoved(Result<usize, String>),
    PlaylistsSaved(Result<(), String>),
    /// 음악 파일 안에서 찾은 사진과 그 사진이 들어 있던 곡들.
    EmbeddedCovers(Vec<(Arc<Cover>, Vec<i64>)>),
    CoverFile(CoverTarget, Result<Arc<Cover>, String>),
    AlbumsFound(u64, Result<Vec<Album>, String>),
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
    pub size: u64,
    /// 음악 파일이 담긴 곡 수.
    pub songs: usize,
}

impl BackupInfo {
    pub fn name(&self) -> String {
        let name = self.dir.file_name().unwrap_or_default();
        name.to_string_lossy().into_owned()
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
}

impl Worker {
    pub fn start(ctx: &egui::Context, services: Services) -> Self {
        let (sender, inbox) = mpsc::channel();
        let outbox = Outbox {
            sender,
            ctx: ctx.clone(),
        };
        let polling = outbox.clone();
        thread::spawn(move || watch_devices(&*services.find_devices, &polling));
        Self {
            outbox,
            inbox,
            backups: services.backups,
            covers: Arc::new(services.covers),
        }
    }

    pub fn receive(&self) -> Option<Message> {
        self.inbox.try_recv().ok()
    }

    fn spawn(&self, job: impl FnOnce(&Outbox) + Send + 'static) {
        let outbox = self.outbox.clone();
        thread::spawn(move || job(&outbox));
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
            let info = |backup: Backup| BackupInfo {
                dir: backup.dir().to_owned(),
                size: backup.total_size(),
                songs: backup.song_count(),
            };
            let backups = store
                .list(&device)
                .map(|backups| backups.into_iter().map(info).collect())
                .map_err(|error| error.to_string());
            outbox.send(Message::Backups(device, backups));
        });
    }

    pub fn read_songs(&self, paths: Vec<PathBuf>) {
        self.spawn(move |outbox| {
            let mut reader = SongReader::default();
            for path in paths {
                let message = match reader.read(&path) {
                    Ok(song) => Message::SongRead(Box::new(song)),
                    Err(_) => Message::SongUnreadable(path),
                };
                if !outbox.send(message) {
                    return;
                }
            }
        });
    }

    pub fn add_songs(&self, device: &Device, songs: Vec<ReadySong>) {
        let device = device.clone();
        let store = self.backups.clone();
        self.spawn(move |outbox| {
            let to_add: Vec<SongToAdd> = songs
                .iter()
                .map(|song| SongToAdd {
                    mp3: &song.mp3,
                    cover: song.cover.as_deref(),
                })
                .collect();
            let report = |progress: Progress| {
                let (label, fraction) = describe(progress);
                outbox.send(Message::Progress(label, Some(fraction)));
            };
            let added = add_songs(&device, &to_add, &store.new_dir("_추가전"), report)
                .map(|_| songs.iter().map(|song| song.id).collect())
                .map_err(|error| error.to_string());
            outbox.send(Message::Added(added));
        });
    }

    pub fn write_covers(&self, device: &Device, covers: Vec<(i64, Arc<Cover>)>) {
        let device = device.clone();
        let store = self.backups.clone();
        self.spawn(move |outbox| {
            let covers: Vec<_> = covers
                .iter()
                .map(|(song, cover)| (*song, &**cover))
                .collect();
            let result = set_covers(&device, &covers, &store.new_dir("_사진전"));
            outbox.send(Message::CoversWritten(
                result
                    .map(|()| covers.len())
                    .map_err(|error| error.to_string()),
            ));
        });
    }

    pub fn remove_songs(&self, device: &Device, songs: Vec<i64>) {
        let device = device.clone();
        let store = self.backups.clone();
        self.spawn(move |outbox| {
            let result = remove_songs(&device, &songs, &store.new_dir("_삭제전"));
            outbox.send(Message::SongsRemoved(
                result
                    .map(|()| songs.len())
                    .map_err(|error| error.to_string()),
            ));
        });
    }

    pub fn save_playlists(&self, device: &Device, edits: Vec<PlaylistEdit>) {
        let device = device.clone();
        let store = self.backups.clone();
        self.spawn(move |outbox| {
            let result = edit_playlists(&device, &edits, &store.new_dir("_재생목록전"));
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
                let label = format!(
                    "음악 파일에서 사진을 찾는 중… {}/{}",
                    index + 1,
                    songs.len()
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
            let backup = Backup::create(&device, &store.new_dir(""))
                .map(|backup| backup.dir().to_owned())
                .map_err(|error| error.to_string());
            outbox.send(Message::BackedUp(backup));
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
                Backup::create(&device, &store.new_dir("_복원전"))?;
                store.restore(&backup, &device)
            };
            let report = restore().map_err(|error| error.to_string());
            outbox.send(Message::Restored(report));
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

    /// 음반을 찾고 작은 표지들을 내려받는다.
    pub fn search_covers(&self, generation: u64, artist: String, album: String) {
        let covers = self.covers.clone();
        self.spawn(move |outbox| {
            let albums = match covers.search(&artist, &album) {
                Ok(albums) => albums,
                Err(error) => {
                    outbox.send(Message::AlbumsFound(generation, Err(error.to_string())));
                    return;
                }
            };
            outbox.send(Message::AlbumsFound(generation, Ok(albums.clone())));
            thread::scope(|scope| {
                for start in 0..DOWNLOADS {
                    let (covers, albums) = (&covers, &albums);
                    scope.spawn(move || {
                        for (index, album) in
                            albums.iter().enumerate().skip(start).step_by(DOWNLOADS)
                        {
                            let cover = download(covers, album, ImageSize::Small);
                            outbox.send(Message::CoverImage {
                                generation,
                                index,
                                large: false,
                                cover,
                            });
                        }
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

fn describe(progress: Progress) -> (String, f32) {
    match progress {
        Progress::Preparing => ("준비하고 백업하는 중…".to_owned(), 0.0),
        Progress::Copying {
            index,
            count,
            title,
        } => (
            format!("{}/{count} 넣는 중: {title}", index + 1),
            0.05 + 0.9 * index as f32 / count as f32,
        ),
        Progress::Finishing => ("앨범 사진과 곡 목록을 쓰는 중…".to_owned(), 0.95),
    }
}
