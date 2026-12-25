//! 아이팟에 넣으려고 담아 둔 곡들.

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use eframe::egui::{self, TextureHandle};
use ipod_core::{AudioFile, Cover, Listing, Loudness, Tags};

/// 화면에 그릴 수 있는 표지. 여러 곡이 함께 쓴다.
#[derive(Clone)]
pub struct Art {
    pub cover: Arc<Cover>,
    pub texture: TextureHandle,
}

impl Art {
    pub fn new(ctx: &egui::Context, cover: Arc<Cover>) -> Self {
        let (width, height, pixels) = cover.rgb();
        let image = egui::ColorImage::from_rgb([width as usize, height as usize], pixels);
        let texture = ctx.load_texture("cover", image, egui::TextureOptions::LINEAR);
        Self { cover, texture }
    }
}

/// 고칠 수 있는 태그. 빈 칸은 "없음"이다.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TagFields {
    pub title: String,
    pub artist: String,
    pub album: String,
    pub album_artist: String,
}

impl TagFields {
    fn new(tags: &Tags) -> Self {
        let text = |value: &Option<String>| value.clone().unwrap_or_default();
        Self {
            title: tags.title.clone(),
            artist: text(&tags.artist),
            album: text(&tags.album),
            album_artist: text(&tags.album_artist),
        }
    }
}

pub struct QueuedSong {
    pub id: u64,
    audio: AudioFile,
    pub fields: TagFields,
    pub art: Option<Art>,
    /// 사용자가 직접 정했으면 그 값. 아니면 아이팟에 없는 곡만 넣는다.
    choice: Option<bool>,
}

impl QueuedSong {
    pub fn path(&self) -> &Path {
        &self.audio.path
    }

    pub fn file_name(&self) -> String {
        let name = self.path().file_name().unwrap_or_default();
        name.to_string_lossy().into_owned()
    }

    pub fn duration_ms(&self) -> u64 {
        self.audio.duration_ms()
    }

    pub fn is_on_ipod(&self, known: &KnownSongs) -> bool {
        known.contains(&self.fields.title, &self.fields.artist, &self.fields.album)
    }

    pub fn is_included(&self, known: &KnownSongs) -> bool {
        self.choice.unwrap_or_else(|| !self.is_on_ipod(known))
    }

    pub fn include(&mut self, included: bool) {
        self.choice = Some(included);
    }

    /// 표지를 함께 쓸 곡인지. 앨범을 모르면 같은 폴더의 곡끼리 묶는다.
    fn is_same_album(&self, other: &Self) -> bool {
        let key = |song: &Self| {
            let fields = &song.fields;
            let artist = match fields.album_artist.trim() {
                "" => fields.artist.trim(),
                artist => artist,
            };
            (fields.album.trim().to_lowercase(), artist.to_lowercase())
        };
        if self.fields.album.trim().is_empty() {
            return other.fields.album.trim().is_empty() && self.is_same_folder(other);
        }
        // 여러 가수가 참여한 앨범은 곡마다 아티스트가 달라도 폴더가 같다.
        key(self) == key(other) || (key(self).0 == key(other).0 && self.is_same_folder(other))
    }

    fn is_same_folder(&self, other: &Self) -> bool {
        self.path().parent() == other.path().parent()
    }

    /// 고친 태그를 반영한 곡.
    fn edited(&self) -> AudioFile {
        let text = |value: &str| {
            let value = value.trim();
            (!value.is_empty()).then(|| value.to_owned())
        };
        let mut audio = self.audio.clone();
        audio.tags.title = text(&self.fields.title).unwrap_or_else(|| {
            let stem = self.path().file_stem().unwrap_or_default();
            stem.to_string_lossy().into_owned()
        });
        audio.tags.artist = text(&self.fields.artist);
        audio.tags.album = text(&self.fields.album);
        audio.tags.album_artist = text(&self.fields.album_artist);
        audio
    }
}

/// 기기에 넣는 작업에 넘길 곡.
pub struct ReadySong {
    pub id: u64,
    pub audio: AudioFile,
    pub cover: Option<Arc<Cover>>,
}

#[derive(Default)]
pub struct Queue {
    songs: Vec<QueuedSong>,
    next_id: u64,
    pub selected: Option<u64>,
}

impl Queue {
    pub fn songs(&self) -> &[QueuedSong] {
        &self.songs
    }

    pub fn is_empty(&self) -> bool {
        self.songs.is_empty()
    }

    pub fn contains(&self, path: &Path) -> bool {
        self.songs.iter().any(|song| song.path() == path)
    }

    pub fn push(&mut self, ctx: &egui::Context, song: ReadSong) {
        if self.contains(&song.audio.path) {
            return;
        }
        let art = song.cover.map(|cover| {
            let existing = self.songs.iter().rev().filter_map(|song| song.art.as_ref());
            existing
                .clone()
                .find(|art| Arc::ptr_eq(&art.cover, &cover))
                .cloned()
                .unwrap_or_else(|| Art::new(ctx, cover))
        });
        self.next_id += 1;
        self.songs.push(QueuedSong {
            id: self.next_id,
            fields: TagFields::new(&song.audio.tags),
            audio: song.audio,
            art,
            choice: None,
        });
        self.selected.get_or_insert(self.next_id);
    }

    /// 곡을 담아 두는 동안 잰 소리 크기를 적는다.
    pub fn set_loudness(&mut self, path: &Path, loudness: Loudness) {
        if let Some(song) = self.songs.iter_mut().find(|song| song.path() == path) {
            song.audio.loudness = Some(loudness);
        }
    }

    pub fn get_mut(&mut self, id: u64) -> Option<&mut QueuedSong> {
        self.songs.iter_mut().find(|song| song.id == id)
    }

    pub fn get(&self, id: u64) -> Option<&QueuedSong> {
        self.songs.iter().find(|song| song.id == id)
    }

    pub fn selected_song(&self) -> Option<&QueuedSong> {
        self.get(self.selected?)
    }

    pub fn remove(&mut self, ids: &[u64]) {
        let position = self
            .songs
            .iter()
            .position(|song| Some(song.id) == self.selected);
        self.songs.retain(|song| !ids.contains(&song.id));
        if self.selected_song().is_none() {
            let next = position
                .unwrap_or(0)
                .min(self.songs.len().saturating_sub(1));
            self.selected = self.songs.get(next).map(|song| song.id);
        }
    }

    pub fn clear(&mut self) {
        self.songs.clear();
        self.selected = None;
    }

    /// `id`와 같은 앨범인 곡들. 자기 자신도 들어 있다.
    pub fn same_album(&self, id: u64) -> Vec<u64> {
        self.related(id, QueuedSong::is_same_album)
    }

    pub fn same_folder(&self, id: u64) -> Vec<u64> {
        self.related(id, QueuedSong::is_same_folder)
    }

    fn related(&self, id: u64, is_related: fn(&QueuedSong, &QueuedSong) -> bool) -> Vec<u64> {
        let Some(song) = self.get(id) else {
            return Vec::new();
        };
        let related = self.songs.iter().filter(|other| is_related(song, other));
        related.map(|song| song.id).collect()
    }

    pub fn set_art(&mut self, ids: &[u64], art: Option<Art>) {
        for song in &mut self.songs {
            if ids.contains(&song.id) {
                song.art = art.clone();
            }
        }
    }

    /// 넣기로 한 곡들.
    pub fn ready(&self, known: &KnownSongs) -> Vec<ReadySong> {
        self.songs
            .iter()
            .filter(|song| song.is_included(known))
            .map(|song| ReadySong {
                id: song.id,
                audio: song.edited(),
                cover: song.art.as_ref().map(|art| art.cover.clone()),
            })
            .collect()
    }
}

/// 아이팟에 이미 있는 곡을 제목, 아티스트, 앨범으로 알아본다.
#[derive(Default)]
pub struct KnownSongs(HashSet<[String; 3]>);

impl KnownSongs {
    pub fn new(listing: &Listing) -> Self {
        let songs = listing.songs.iter().map(|song| {
            let text = |value: &Option<String>| value.clone().unwrap_or_default();
            Self::key(&song.title, &text(&song.artist), &text(&song.album))
        });
        Self(songs.collect())
    }

    fn contains(&self, title: &str, artist: &str, album: &str) -> bool {
        self.0.contains(&Self::key(title, artist, album))
    }

    fn key(title: &str, artist: &str, album: &str) -> [String; 3] {
        [title, artist, album].map(|text| text.trim().to_lowercase())
    }
}

/// 디스크에서 읽은 곡.
pub struct ReadSong {
    pub audio: AudioFile,
    pub cover: Option<Arc<Cover>>,
}

/// 곡과 표지를 차례로 읽는다. 같은 그림은 한 번만 디코딩해 함께 쓴다.
#[derive(Default)]
pub struct SongReader {
    last_embedded: Option<(Vec<u8>, Option<Arc<Cover>>)>,
    last_folder: Option<(PathBuf, Option<Arc<Cover>>)>,
}

impl SongReader {
    pub fn read(&mut self, path: &Path) -> Result<ReadSong, ipod_core::Error> {
        let mut audio = AudioFile::read(path)?;
        // 큰 그림을 곡마다 들고 있지 않도록 꺼내 온다.
        let cover = match audio.embedded_cover.take() {
            Some(bytes) => self.embedded(bytes),
            None => None,
        };
        let cover = cover.or_else(|| self.folder(path.parent()?));
        Ok(ReadSong { audio, cover })
    }

    fn embedded(&mut self, bytes: Vec<u8>) -> Option<Arc<Cover>> {
        if let Some((last, cover)) = &self.last_embedded
            && *last == bytes
        {
            return cover.clone();
        }
        // 읽을 수 없는 그림이면 사진이 없는 곡으로 다룬다.
        let cover = Cover::decode(&bytes).ok().map(Arc::new);
        self.last_embedded = Some((bytes, cover.clone()));
        cover
    }

    fn folder(&mut self, folder: &Path) -> Option<Arc<Cover>> {
        if let Some((last, cover)) = &self.last_folder
            && last == folder
        {
            return cover.clone();
        }
        let cover = ["folder.jpg", "cover.jpg", "cover.png", "front.jpg"]
            .iter()
            .filter_map(|name| fs::read(folder.join(name)).ok())
            .find_map(|bytes| Cover::decode(&bytes).ok())
            .map(Arc::new);
        self.last_folder = Some((folder.to_owned(), cover.clone()));
        cover
    }
}

/// 넣을 수 있는 음악 파일의 확장자.
pub const SONG_EXTENSIONS: [&str; 2] = ["mp3", "m4a"];

/// 끌어다 놓은 것들을 종류별로 나눈 결과.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Dropped {
    /// 이름순. 폴더는 안쪽까지 뒤진다.
    pub songs: Vec<PathBuf>,
    pub images: Vec<PathBuf>,
    /// 다룰 수 없는 파일 수. 폴더 안에 있던 것은 세지 않는다.
    pub others: usize,
}

pub fn sort_dropped(paths: &[PathBuf]) -> Dropped {
    let mut dropped = Dropped::default();
    for path in paths {
        if path.is_dir() {
            find_songs(path, &mut dropped.songs);
        } else if has_extension(path, &SONG_EXTENSIONS) {
            dropped.songs.push(path.clone());
        } else if has_extension(path, &["jpg", "jpeg", "png"]) {
            dropped.images.push(path.clone());
        } else {
            dropped.others += 1;
        }
    }
    dropped.songs.sort();
    dropped.songs.dedup();
    dropped
}

fn find_songs(folder: &Path, found: &mut Vec<PathBuf>) {
    // 읽을 수 없는 폴더는 건너뛴다.
    let Ok(entries) = fs::read_dir(folder) else {
        return;
    };
    for entry in entries.flatten() {
        // 바로 가기 폴더를 따라가면 끝없이 돌 수 있다.
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        let path = entry.path();
        if kind.is_dir() {
            find_songs(&path, found);
        } else if kind.is_file() && has_extension(&path, &SONG_EXTENSIONS) {
            found.push(path);
        }
    }
}

fn has_extension(path: &Path, extensions: &[&str]) -> bool {
    path.extension().is_some_and(|extension| {
        extensions
            .iter()
            .any(|expected| extension.eq_ignore_ascii_case(expected))
    })
}
