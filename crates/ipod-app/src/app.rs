//! 앱의 상태와 창 전체의 배치.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use eframe::egui::{self, Align, Key, Layout, Modifiers, RichText, Sense, vec2};
use ipod_core::{Device, Exported, SongEntry, plural, tr, trf};

use crate::covers::google_images;
use crate::keys;
use crate::library_view::Thumbnails;
use crate::picker::{self, CoverPicker, Image};
use crate::playback::{Command, Playback, Track, TrackId};
use crate::playlists::Playlists;
use crate::queue::{Art, KnownSongs, Queue, SONG_EXTENSIONS, sort_dropped};
use crate::selection::Selection;
use crate::settings::{Settings, SettingsFile};
use crate::tag_view::{self, TagEditor};
use crate::theme::{self, Palette, icon};
use crate::work::{BackupInfo, Library, Message, Services, Worker};
use crate::{add_view, backup_view, library_view, playlist_view};

pub struct App {
    pub(crate) worker: Worker,
    pub(crate) connection: Connection,
    pub(crate) queue: Queue,
    pub(crate) tab: Tab,
    /// 아이팟에 읽거나 쓰는 중인 일.
    pub(crate) busy: Option<Busy>,
    /// 읽고 있는 음악 파일 가운데 남은 수.
    pub(crate) unread: usize,
    /// 읽지 못한 파일의 이름.
    unreadable: Vec<String>,
    pub(crate) selection: Selection,
    pub(crate) playlists: Playlists,
    pub(crate) thumbnails: Thumbnails,
    pub(crate) playback: Playback,
    /// 마지막으로 저장한 값.
    settings: Settings,
    settings_file: SettingsFile,
    /// `selection`과 `playlists`의 곡들이 들어 있는 기기.
    editing: Option<Device>,
    /// 고른 곡을 지울지 묻고 있는지.
    pub(crate) confirm_remove: bool,
    /// 정보를 고치고 있는 곡들.
    pub(crate) tag_editor: Option<TagEditor>,
    /// 복원할지 묻고 있는 백업.
    pub(crate) confirm_restore: Option<BackupInfo>,
    /// 지울지 묻고 있는 백업들.
    pub(crate) confirm_delete: Vec<BackupInfo>,
    picker: Option<CoverPicker>,
    /// 표지를 검색한 횟수. 창을 다시 열어도 이어진다.
    searches: u64,
    notice: Option<Notice>,
    file_dialog: Option<FileDialog>,
}

pub(crate) enum Connection {
    Searching,
    Disconnected,
    Failed(String),
    Connected(Box<Connected>),
}

pub(crate) struct Connected {
    pub device: Device,
    /// 읽는 중이면 `None`.
    pub library: Option<Result<Library, String>>,
    pub known: KnownSongs,
    pub backups: Option<Result<Vec<BackupInfo>, String>>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Tab {
    Add,
    Library,
    Playlists,
    Backups,
}

pub(crate) struct Busy {
    pub label: String,
    pub fraction: Option<f32>,
}

struct Notice {
    text: String,
    is_error: bool,
}

/// 표지를 쓸 곡들.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CoverTarget {
    /// 넣으려고 담아 둔 곡.
    Queue(Vec<u64>),
    /// 아이팟에 이미 있는 곡.
    Ipod(Vec<i64>),
}

impl CoverTarget {
    pub fn len(&self) -> usize {
        match self {
            Self::Queue(songs) => songs.len(),
            Self::Ipod(songs) => songs.len(),
        }
    }
}

/// 파일 선택 창은 창 핸들이 필요해서 화면을 다 그린 뒤에 연다.
pub(crate) enum FileDialog {
    Songs,
    Folder,
    /// 이 곡들을 저장할 폴더.
    Export(Vec<i64>),
    /// 이 곡들에 쓸 표지.
    Cover(CoverTarget),
}

impl App {
    pub fn new(ctx: &egui::Context, services: Services) -> Self {
        theme::apply(ctx);
        let (worker, settings_file) = Worker::start(ctx, services);
        let settings = settings_file.load();
        Self {
            worker,
            connection: Connection::Searching,
            queue: Queue::default(),
            tab: Tab::Add,
            busy: None,
            unread: 0,
            unreadable: Vec::new(),
            selection: Selection::default(),
            playlists: Playlists::default(),
            thumbnails: Thumbnails::default(),
            playback: Playback::new(settings.volume),
            settings,
            settings_file,
            editing: None,
            confirm_remove: false,
            tag_editor: None,
            confirm_restore: None,
            confirm_delete: Vec::new(),
            picker: None,
            searches: 0,
            notice: None,
            file_dialog: None,
        }
    }

    pub(crate) fn connected(&self) -> Option<&Connected> {
        match &self.connection {
            Connection::Connected(connected) => Some(connected),
            _ => None,
        }
    }

    pub(crate) fn open_dialog(&mut self, dialog: FileDialog) {
        self.file_dialog = Some(dialog);
    }

    pub(crate) fn open_picker(&mut self, target: CoverTarget, artist: String, album: String) {
        let mut picker = CoverPicker::new(target, artist, album);
        picker.generation = self.searches;
        self.picker = Some(picker);
        self.search_covers();
    }

    pub(crate) fn add_queued_songs(&mut self) {
        let Connection::Connected(connected) = &self.connection else {
            return;
        };
        let songs = self.queue.ready(&connected.known);
        if self.busy.is_some() || songs.is_empty() {
            return;
        }
        self.worker
            .add_songs(&connected.device, songs, self.settings.back_up);
        self.begin(tr!("Preparing…", "준비하는 중…"));
    }

    pub(crate) fn back_up(&mut self) {
        if let Connection::Connected(connected) = &self.connection {
            self.worker.back_up(&connected.device);
            self.begin(tr!("Backing up…", "백업하는 중…"));
        }
    }

    pub(crate) fn restore(&mut self, backup: &BackupInfo) {
        if let Connection::Connected(connected) = &self.connection {
            self.worker.restore(&connected.device, &backup.dir);
            self.begin(tr!("Restoring…", "복원하는 중…"));
        }
    }

    /// 아이팟에 쓰기 전에 만든 백업을 남기는지.
    pub(crate) fn keeps_backup(&self) -> bool {
        self.settings.back_up
    }

    /// 다음에 켤 때도 쓰도록 저장한다. 저장하지 못해도 켜 둔 동안에는 고른 대로 한다.
    pub(crate) fn set_keeps_backup(&mut self, keep: bool) {
        if keep != self.settings.back_up {
            self.settings.back_up = keep;
            let _ = self.settings_file.save(&self.settings);
        }
    }

    /// 아이팟에 쓰기 시작한다. 백업을 남기지 않을 때는 백업한다고 알리지 않는다.
    fn begin_writing(&mut self, backing_up: &str, writing: &str) {
        self.begin(match self.settings.back_up {
            true => backing_up,
            false => writing,
        });
    }

    fn eject(&mut self) {
        if let Connection::Connected(connected) = &self.connection {
            self.worker.eject(&connected.device);
            self.begin(tr!("Ejecting the iPod…", "아이팟을 꺼내는 중…"));
        }
    }

    pub(crate) fn delete_backups(&mut self) {
        let backups = std::mem::take(&mut self.confirm_delete);
        let dirs = backups.into_iter().map(|backup| backup.dir).collect();
        self.worker.delete_backups(dirs);
        self.begin(tr!("Deleting backups…", "백업을 지우는 중…"));
    }

    /// 골라 둔 사진들을 아이팟에 쓴다.
    pub(crate) fn write_covers(&mut self) {
        if let Connection::Connected(connected) = &self.connection {
            let covers = self.selection.covers();
            self.worker
                .write_covers(&connected.device, covers, self.settings.back_up);
            self.begin_writing(
                tr!(
                    "Backing up and writing covers…",
                    "백업하고 앨범 사진을 쓰는 중…"
                ),
                tr!("Writing covers…", "앨범 사진을 쓰는 중…"),
            );
        }
    }

    pub(crate) fn remove_selected_songs(&mut self) {
        if let Connection::Connected(connected) = &self.connection {
            let songs = self.selection.ids();
            self.worker
                .remove_songs(&connected.device, songs, self.settings.back_up);
            self.begin_writing(
                tr!("Backing up and deleting songs…", "백업하고 곡을 지우는 중…"),
                tr!("Deleting songs…", "곡을 지우는 중…"),
            );
        }
    }

    /// 곡들을 PC의 폴더에 저장한다. 고른 순서와 상관없이 제목 순서로 저장한다.
    pub(crate) fn export_songs(&mut self, songs: &[i64], folder: PathBuf) {
        let Connection::Connected(connected) = &self.connection else {
            return;
        };
        let Some(Ok(library)) = &connected.library else {
            return;
        };
        if self.busy.is_some() {
            return;
        }
        let all = library.listing.songs.iter();
        let songs = all.filter(|song| songs.contains(&song.id)).cloned();
        self.worker
            .export_songs(&connected.device, songs.collect(), folder);
        self.begin(tr!("Copying songs to this PC…", "곡을 PC에 저장하는 중…"));
    }

    /// 소리 크기를 잰 적이 없는 곡들의 음량을 맞춘다.
    pub(crate) fn level_volumes(&mut self) {
        let Connection::Connected(connected) = &self.connection else {
            return;
        };
        let Some(Ok(library)) = &connected.library else {
            return;
        };
        let songs = library.listing.songs.iter();
        let songs = songs.filter(|song| needs_volume(song)).cloned().collect();
        self.worker
            .level_volumes(&connected.device, songs, self.settings.back_up);
        self.begin(tr!(
            "Measuring how loud the songs are…",
            "곡마다 소리 크기를 재는 중…"
        ));
    }

    /// 창에서 고친 곡 정보를 아이팟에 쓴다.
    pub(crate) fn save_tags(&mut self) {
        let editor = self.tag_editor.take();
        if let (Connection::Connected(connected), Some(editor)) = (&self.connection, editor) {
            let songs = editor.songs().to_vec();
            self.worker.edit_songs(
                &connected.device,
                songs,
                editor.edit(),
                self.settings.back_up,
            );
            self.begin_writing(
                tr!(
                    "Backing up and saving song info…",
                    "백업하고 곡 정보를 쓰는 중…"
                ),
                tr!("Saving song info…", "곡 정보를 쓰는 중…"),
            );
        }
    }

    pub(crate) fn save_playlists(&mut self) {
        if let Connection::Connected(connected) = &self.connection {
            let edits = self.playlists.edits();
            self.worker
                .save_playlists(&connected.device, edits, self.settings.back_up);
            self.begin_writing(
                tr!(
                    "Backing up and saving playlists…",
                    "백업하고 재생목록을 쓰는 중…"
                ),
                tr!("Saving playlists…", "재생목록을 쓰는 중…"),
            );
        }
    }

    /// 사진이 없고 아직 고르지도 않은 곡의 음악 파일에서 사진을 찾는다.
    pub(crate) fn read_embedded_covers(&mut self) {
        let Connection::Connected(connected) = &self.connection else {
            return;
        };
        let Some(Ok(library)) = &connected.library else {
            return;
        };
        let songs = library.listing.songs.iter().filter(|song| {
            !song.has_artwork && song.file_exists && self.selection.cover(song.id).is_none()
        });
        let songs = songs.map(|song| (song.id, song.location.clone())).collect();
        self.worker.read_embedded_covers(&connected.device, songs);
        self.begin(tr!(
            "Looking for covers inside music files…",
            "음악 파일에서 사진을 찾는 중…"
        ));
    }

    /// 재생목록에 곡을 담는다. `key`가 없으면 새로 만든다. 아이팟에는 아직 쓰지 않는다.
    pub(crate) fn add_to_playlist(&mut self, key: Option<u64>, songs: &[i64]) {
        let key = key.unwrap_or_else(|| self.playlists.create());
        self.playlists.selected = Some(key);
        if let Some((name, added)) = self.playlists.add_songs(key, songs) {
            let songs = plural(added, "song");
            self.notify(Ok(trf!(
                "Added {songs} to “{name}”. Save it in “Playlists” to put it on your iPod.",
                "‘{name}’에 {added}곡을 담았습니다. ‘재생목록’ 화면에서 저장하면 아이팟에 들어갑니다."
            )));
        }
    }

    /// 듣던 곡이면 멈추거나 이어 가고, 다른 곡이면 재생한다. 끝나면 지금 보는 목록의 다음 곡을 듣는다.
    pub(crate) fn play(&mut self, track: Track) {
        let list = self.tracks_in_view();
        if let Some((generation, path)) = self.playback.toggle(track, list) {
            self.worker.play(generation, path);
        }
    }

    /// 지금 보는 목록의 곡들. 보이는 순서다.
    fn tracks_in_view(&mut self) -> Vec<TrackId> {
        let ipod = |ids: &[i64]| ids.iter().copied().map(TrackId::Ipod).collect();
        match self.tab {
            Tab::Add => {
                let songs = self.queue.songs().iter();
                songs.map(|song| TrackId::Queue(song.id)).collect()
            }
            Tab::Library => match self.connected().and_then(|c| c.library.as_ref()) {
                Some(Ok(library)) => {
                    let shown = self.selection.shown(&library.listing);
                    ipod(&shown.iter().map(|song| song.id).collect::<Vec<_>>())
                }
                _ => Vec::new(),
            },
            Tab::Playlists => {
                let draft = self.playlists.selected_mut();
                draft.map_or(Vec::new(), |draft| ipod(&draft.songs))
            }
            Tab::Backups => Vec::new(),
        }
    }

    /// `candidates` 가운데 아직 들을 수 있는 첫 곡을 재생한다.
    fn play_first(&mut self, ctx: &egui::Context, candidates: Vec<(usize, TrackId)>) {
        let track = candidates.into_iter().find_map(|(index, id)| {
            let track = match id {
                TrackId::Ipod(id) => library_view::track(self, ctx, id),
                TrackId::Queue(id) => add_view::track(self, id),
            };
            Some((index, track?))
        });
        if let Some((index, track)) = track
            && let Some((generation, path)) = self.playback.go_to(index, track)
        {
            self.worker.play(generation, path);
        }
    }

    fn run_playback(&mut self, ctx: &egui::Context, command: Command) {
        match command {
            Command::Load(generation, path) => self.worker.play(generation, path),
            Command::Next => self.play_first(ctx, self.playback.following()),
            Command::Previous => {
                if !self.playback.restart() {
                    self.play_first(ctx, self.playback.preceding());
                }
            }
        }
    }

    /// 음량을 바꾸는 손을 떼면 저장한다. 저장하지 못해도 듣는 데는 문제없다.
    fn save_settings(&mut self, ctx: &egui::Context) {
        let volume = self.playback.volume();
        if volume != self.settings.volume && !ctx.input(|input| input.pointer.any_down()) {
            self.settings.volume = volume;
            let _ = self.settings_file.save(&self.settings);
        }
    }

    /// 목록 위에 다른 창이나 메뉴가 떠 있는지.
    fn is_covered(&self, ctx: &egui::Context) -> bool {
        self.picker.is_some()
            || self.confirm_remove
            || self.tag_editor.is_some()
            || self.confirm_restore.is_some()
            || !self.confirm_delete.is_empty()
            || egui::Popup::is_any_open(ctx)
    }

    /// 목록에서 누른 이동 키.
    pub(crate) fn list_step(&self, ctx: &egui::Context) -> Option<keys::Step> {
        if self.is_covered(ctx) {
            return None;
        }
        keys::step(ctx)
    }

    /// 목록에서 Delete를 눌렀는지. 글자를 입력하는 중에는 글자만 지운다.
    pub(crate) fn delete_pressed(&self, ctx: &egui::Context) -> bool {
        self.busy.is_none()
            && !self.is_covered(ctx)
            && !keys::is_typing(ctx)
            && ctx.input(|input| input.key_pressed(Key::Delete))
    }

    pub(crate) fn select_all_pressed(&self, ctx: &egui::Context) -> bool {
        !self.is_covered(ctx)
            && !keys::is_typing(ctx)
            && ctx.input_mut(|input| input.consume_key(Modifiers::COMMAND, Key::A))
    }

    fn handle_keys(&mut self, ctx: &egui::Context) {
        if self.delete_pressed(ctx) {
            match (self.tab, self.queue.selected) {
                (Tab::Add, Some(id)) => self.queue.remove(&[id]),
                (Tab::Library, _) if self.selection.len() > 0 => self.confirm_remove = true,
                (Tab::Library, _) if self.connected().is_some() => {
                    self.notify(Err(tr!(
                        "Select the songs to delete first.",
                        "지울 곡을 먼저 골라 주세요."
                    )
                    .into()));
                }
                _ => {}
            }
        }
        // 단추에 초점이 있으면 스페이스 키가 그 단추를 누른다.
        let is_free = ctx.memory(|memory| memory.focused().is_none());
        if is_free && !self.is_covered(ctx) && ctx.input(|input| input.key_pressed(Key::Space)) {
            self.play_or_pause(ctx);
        }
    }

    /// 듣던 곡을 멈추거나 이어 간다. 없으면 고른 곡을 재생한다.
    fn play_or_pause(&mut self, ctx: &egui::Context) {
        if self.playback.is_open() {
            if let Some((generation, path)) = self.playback.toggle_current() {
                self.worker.play(generation, path);
            }
            return;
        }
        match self.tab {
            Tab::Add => {
                if let Some(id) = self.queue.selected {
                    add_view::play(self, id);
                }
            }
            Tab::Library => {
                let song = self.selection.cursor();
                if let Some(song) = song.filter(|&song| self.selection.contains(song)) {
                    library_view::play(self, ctx, song);
                }
            }
            Tab::Playlists => {
                let index = self.playlists.selected_song;
                let draft = self.playlists.selected_mut();
                let song = draft.zip(index).and_then(|(draft, i)| draft.songs.get(i));
                if let Some(song) = song.copied() {
                    library_view::play(self, ctx, song);
                }
            }
            Tab::Backups => {}
        }
    }

    fn set_art(&mut self, target: &CoverTarget, art: Art) {
        match target {
            CoverTarget::Queue(songs) => self.queue.set_art(songs, Some(art)),
            CoverTarget::Ipod(songs) => self.selection.set_cover(songs, &art),
        }
    }

    fn begin(&mut self, label: &str) {
        self.notice = None;
        self.busy = Some(Busy {
            label: label.to_owned(),
            fraction: None,
        });
    }

    fn finish(&mut self, result: Result<String, String>) {
        self.busy = None;
        self.notify(result);
        self.reload();
    }

    fn notify(&mut self, result: Result<String, String>) {
        let is_error = result.is_err();
        let text = result.unwrap_or_else(|error| error);
        self.notice = Some(Notice { text, is_error });
    }

    /// 아이팟의 곡 목록과 백업 목록을 다시 읽는다. 읽는 동안에는 지금 목록을 보여 준다.
    fn reload(&self) {
        if let Connection::Connected(connected) = &self.connection {
            self.worker.load_library(&connected.device);
            self.worker.load_backups(&connected.device);
        }
    }

    pub(crate) fn open_files(&mut self, paths: &[PathBuf]) {
        let dropped = sort_dropped(paths);
        if let Some(image) = dropped.images.last() {
            let target = match (&self.picker, self.tab) {
                (Some(picker), _) => picker.target.clone(),
                (None, Tab::Library) => CoverTarget::Ipod(self.selection.ids()),
                (None, _) => {
                    let selected = self.queue.selected;
                    CoverTarget::Queue(selected.map_or(vec![], |id| self.queue.same_album(id)))
                }
            };
            if target.len() > 0 {
                self.worker.read_cover_file(target, image.clone());
            } else if dropped.songs.is_empty() {
                self.notify(Err(tr!(
                    "Select the songs that should use this picture first.",
                    "그림을 표지로 쓸 곡을 먼저 골라 주세요."
                )
                .into()));
            }
        }
        let mut songs = dropped.songs;
        let found = songs.len();
        songs.retain(|path| !self.queue.contains(path));
        if songs.is_empty() {
            let has_folder = paths.iter().any(|path| path.is_dir());
            if found > 0 {
                self.notify(Ok(tr!(
                    "These songs are already in the list.",
                    "이미 목록에 있는 곡입니다."
                )
                .into()));
            } else if dropped.others > 0 || has_folder {
                self.notify(Err(tr!(
                    "No MP3 or M4A files were found.",
                    "넣을 수 있는 MP3나 M4A를 찾지 못했습니다."
                )
                .into()));
            }
            return;
        }
        self.notice = None;
        self.tab = Tab::Add;
        if self.unread == 0 {
            self.unreadable.clear();
        }
        self.unread += songs.len();
        self.worker.read_songs(songs);
    }

    fn receive(&mut self, ctx: &egui::Context, message: Message) {
        match message {
            Message::Devices(found) => self.connect(found),
            Message::Library(device, library) => {
                if let Connection::Connected(connected) = &mut self.connection
                    && connected.device == device
                {
                    if let Ok(library) = &*library {
                        connected.known = KnownSongs::new(&library.listing);
                        let songs = &library.listing.songs;
                        let existing: HashSet<i64> = songs.iter().map(|song| song.id).collect();
                        self.selection.retain(&existing);
                        self.playlists.load(&library.listing.playlists, &existing);
                    }
                    // 복원하면 같은 번호의 사진이 다른 그림이 될 수 있다.
                    self.thumbnails = Thumbnails::default();
                    connected.library = Some(*library);
                }
            }
            Message::Backups(device, backups) => {
                if let Connection::Connected(connected) = &mut self.connection
                    && connected.device == device
                {
                    connected.backups = Some(backups);
                }
            }
            Message::SongRead(song) => {
                self.unread = self.unread.saturating_sub(1);
                self.queue.push(ctx, *song);
            }
            Message::SongMeasured(path, loudness) => self.queue.set_loudness(&path, loudness),
            Message::SongUnreadable(path, reason) => {
                self.unread = self.unread.saturating_sub(1);
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                self.unreadable.push(name.into_owned());
                self.notify(Err(match &self.unreadable[..] {
                    [name] => trf!(
                        "Skipped {name}, which {reason}",
                        "건너뛴 파일: {name} ({reason})"
                    ),
                    [name, rest @ ..] => {
                        let count = rest.len();
                        trf!(
                            "Skipped {name} and {count} more, which can't be added",
                            "건너뛴 파일: {name} 외 {count}개 (넣을 수 없는 파일입니다)"
                        )
                    }
                    [] => return,
                }));
            }
            Message::Progress(label, fraction) => self.busy = Some(Busy { label, fraction }),
            Message::Added(added) => {
                if let Ok(songs) = &added {
                    self.queue.remove(songs);
                }
                self.finish(added.map(|songs| {
                    let count = songs.len();
                    let songs = plural(count, "song");
                    trf!(
                        "Added {songs}. Eject the iPod before you unplug it.",
                        "{count}곡을 넣었습니다. 케이블을 뽑기 전에 아이팟을 꺼내세요."
                    )
                }));
            }
            Message::BackedUp(backup) => {
                self.finish(backup.map(|dir| {
                    let dir = dir.display();
                    trf!("Backed up to {dir}", "백업했습니다: {dir}")
                }));
            }
            Message::Ejected(result) => {
                self.busy = None;
                if result.is_ok() {
                    self.connection = Connection::Disconnected;
                }
                self.notify(result.map(|()| {
                    tr!(
                        "You can unplug the iPod now.",
                        "이제 케이블을 뽑아도 됩니다."
                    )
                    .into()
                }));
            }
            Message::BackupsDeleted(count) => {
                self.finish(count.map(|count| {
                    let backups = plural(count, "backup");
                    trf!("Deleted {backups}.", "백업 {count}개를 지웠습니다.")
                }));
            }
            Message::Restored(report) => self.finish(report.map(|report| {
                let count = report.written + report.removed;
                let files = plural(count, "file");
                trf!(
                    "Restored. {files} changed back.",
                    "복원했습니다. 파일 {count}개를 되돌렸습니다."
                )
            })),
            Message::CoversWritten(count) => {
                if count.is_ok() {
                    self.selection.clear_covers();
                }
                self.finish(count.map(|count| {
                    let songs = plural(count, "song");
                    trf!(
                        "Covers written for {songs}.",
                        "{count}곡에 앨범 사진을 넣었습니다."
                    )
                }));
            }
            Message::SongsRemoved(count, has_backup) => {
                self.finish(count.map(|count| {
                    let songs = plural(count, "song");
                    if !has_backup {
                        return trf!("Deleted {songs}.", "{count}곡을 지웠습니다.");
                    }
                    trf!(
                        "Deleted {songs}. You can undo this in “Backups”.",
                        "{count}곡을 지웠습니다. ‘백업’ 화면에서 되돌릴 수 있습니다."
                    )
                }));
            }
            Message::SongsEdited(count) => {
                self.finish(count.map(|count| {
                    let songs = plural(count, "song");
                    trf!("Updated {songs}.", "{count}곡의 정보를 고쳤습니다.")
                }));
            }
            Message::VolumesLeveled(result) => {
                self.finish(result.map(|(leveled, failed)| {
                    let songs = plural(leveled, "song");
                    let mut text = trf!(
                        "Leveled {songs}. Turn on Settings > Music > Sound Check on your iPod to hear it.",
                        "{leveled}곡의 음량을 맞췄습니다. 아이팟의 설정 > 음악에서 ‘음량 자동 조절’을 켜야 들립니다."
                    );
                    if failed > 0 {
                        let songs = plural(failed, "song");
                        text += &trf!(
                            " ({songs} couldn't be read)",
                            " (읽을 수 없는 {failed}곡은 뺐습니다)"
                        );
                    }
                    text
                }));
            }
            Message::Exported(result, folder) => {
                self.busy = None;
                self.notify(result.map(|exported| describe_export(exported, &folder)));
            }
            Message::PlaylistsSaved(result) => {
                if result.is_ok() {
                    self.playlists.saved();
                }
                self.finish(result.map(|()| {
                    tr!(
                        "Playlists saved to your iPod.",
                        "재생목록을 아이팟에 저장했습니다."
                    )
                    .into()
                }));
            }
            Message::EmbeddedCovers(found) => {
                self.busy = None;
                let count: usize = found.iter().map(|(_, songs)| songs.len()).sum();
                for (cover, songs) in found {
                    self.selection.set_cover(&songs, &Art::new(ctx, cover));
                }
                self.notify(Ok(match count {
                    0 => tr!(
                        "There are no covers inside the music files.",
                        "음악 파일 안에 들어 있는 사진이 없습니다."
                    )
                    .into(),
                    count => {
                        let songs = plural(count, "song");
                        trf!(
                            "Found covers for {songs}. Check them, then write them to your iPod.",
                            "{count}곡의 사진을 찾았습니다. 확인한 뒤 아이팟에 쓰세요."
                        )
                    }
                }));
            }
            Message::CoverFile(target, Ok(cover)) => {
                self.set_art(&target, Art::new(ctx, cover));
                self.picker = None;
            }
            Message::CoverFile(_, Err(error)) => match &mut self.picker {
                Some(picker) => picker.warning = Some(error),
                None => self.notify(Err(error)),
            },
            Message::Playing(generation, sound) => {
                let result = self.playback.loaded(generation, sound);
                if let Err(error) = result {
                    self.notify(Err(trf!(
                        "Couldn't play the song: {error}",
                        "곡을 재생하지 못했습니다: {error}"
                    )));
                }
            }
            Message::AlbumsFound(generation, albums) => {
                if let Some(picker) = self.current_picker(generation) {
                    picker.found(albums);
                }
            }
            Message::SearchFinished(generation, result) => {
                if let Some(picker) = self.current_picker(generation) {
                    picker.finish(result);
                }
            }
            Message::CoverImage {
                generation,
                index,
                large,
                cover,
            } => {
                if let Some(picker) = self.current_picker(generation) {
                    let image = match cover {
                        Some(cover) => Image::Ready(Art::new(ctx, cover)),
                        None => Image::Missing,
                    };
                    picker.set_image(index, large, image);
                }
            }
        }
    }

    fn connect(&mut self, found: Result<Vec<Device>, String>) {
        self.connection = match found {
            Err(error) => Connection::Failed(error),
            Ok(devices) => match devices.into_iter().next() {
                None => Connection::Disconnected,
                Some(device) => Connection::Connected(Box::new(Connected {
                    device,
                    library: None,
                    known: KnownSongs::default(),
                    backups: None,
                })),
            },
        };
        self.confirm_restore = None;
        self.confirm_delete.clear();
        self.confirm_remove = false;
        self.tag_editor = None;
        // 잠깐 뽑았다 다시 꽂아도 고르던 사진과 재생목록이 남게 한다.
        if let Connection::Connected(connected) = &self.connection
            && self.editing.as_ref() != Some(&connected.device)
        {
            self.editing = Some(connected.device.clone());
            self.selection = Selection::default();
            self.playlists = Playlists::default();
            self.playback.forget_ipod();
        }
        self.reload();
    }

    fn current_picker(&mut self, generation: u64) -> Option<&mut CoverPicker> {
        let picker = self.picker.as_mut()?;
        (picker.generation == generation).then_some(picker)
    }

    fn search_covers(&mut self) {
        if let Some(picker) = &mut self.picker
            && picker.can_search()
        {
            self.searches = picker.start();
            let (artist, album) = (picker.artist.clone(), picker.album.clone());
            self.worker.search_covers(self.searches, artist, album);
        }
    }

    fn show_picker(&mut self, ctx: &egui::Context) {
        let Some(picker) = &mut self.picker else {
            return;
        };
        match picker.show(ctx) {
            None => {}
            Some(picker::Action::Search) => self.search_covers(),
            Some(picker::Action::LoadLarge(index)) => {
                if let Some(album) = picker.album(index).cloned() {
                    picker.set_image(index, true, Image::Loading);
                    self.worker
                        .load_large_cover(picker.generation, index, album);
                }
            }
            Some(picker::Action::Use(art)) => {
                let target = picker.target.clone();
                self.set_art(&target, art);
                self.picker = None;
            }
            Some(picker::Action::PickFile) => {
                let target = picker.target.clone();
                self.open_dialog(FileDialog::Cover(target));
            }
            Some(picker::Action::OpenGoogle) => {
                let url = google_images(&picker.artist, &picker.album);
                ctx.open_url(egui::OpenUrl::new_tab(url));
            }
            Some(picker::Action::Paste) => {
                self.worker.paste_cover(picker.target.clone());
            }
            Some(picker::Action::Close) => self.picker = None,
        }
    }

    fn show_file_dialog(&mut self, frame: &eframe::Frame) {
        let Some(dialog) = self.file_dialog.take() else {
            return;
        };
        let mut window = rfd::FileDialog::new();
        if let Some(parent) = frame.winit_window() {
            window = window.set_parent(parent);
        }
        match dialog {
            FileDialog::Songs => {
                let window = window.add_filter("MP3, M4A", &SONG_EXTENSIONS);
                if let Some(paths) = window.pick_files() {
                    self.open_files(&paths);
                }
            }
            FileDialog::Folder => {
                if let Some(path) = window.pick_folder() {
                    self.open_files(&[path]);
                }
            }
            FileDialog::Export(songs) => {
                if let Some(folder) = window.pick_folder() {
                    self.export_songs(&songs, folder);
                }
            }
            FileDialog::Cover(target) => {
                let window = window.add_filter(tr!("Pictures", "그림"), &["jpg", "jpeg", "png"]);
                if let Some(path) = window.pick_file() {
                    self.worker.read_cover_file(target, path);
                }
            }
        }
    }

    fn sidebar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            let (rect, _) = ui.allocate_exact_size(vec2(36.0, 36.0), Sense::hover());
            theme::paint_logo(ui, rect);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                ui.label(theme::strong("MyOldIPod").size(16.0));
                let version = concat!("v", env!("CARGO_PKG_VERSION"));
                ui.label(RichText::new(version).small().weak());
            });
        });
        ui.add_space(14.0);
        let songs = match self.connected().and_then(|c| c.library.as_ref()) {
            Some(Ok(library)) => library.listing.songs.len(),
            _ => 0,
        };
        ui.spacing_mut().item_spacing.y = 4.0;
        for (tab, icon, text, count) in [
            (
                Tab::Add,
                icon::ADD,
                tr!("Add songs", "곡 넣기"),
                self.queue.songs().len(),
            ),
            (
                Tab::Library,
                icon::MUSIC,
                tr!("Songs on iPod", "아이팟 곡 목록"),
                songs,
            ),
            (
                Tab::Playlists,
                icon::PLAYLIST,
                tr!("Playlists", "재생목록"),
                0,
            ),
            (Tab::Backups, icon::HISTORY, tr!("Backups", "백업"), 0),
        ] {
            if theme::navigation_item(ui, icon, text, count, self.tab == tab).clicked() {
                self.tab = tab;
            }
        }
    }

    fn device_status(&mut self, ui: &mut egui::Ui) {
        let colors: &Palette = theme::palette(ui);
        let mut eject = false;
        let name = |ui: &mut egui::Ui, color: egui::Color32, title: &str| {
            let (rect, _) = ui.allocate_exact_size(vec2(8.0, 18.0), Sense::hover());
            ui.painter().circle_filled(rect.center(), 4.0, color);
            ui.add(egui::Label::new(theme::strong(title)).truncate());
        };
        let status = |ui: &mut egui::Ui, color: egui::Color32, title: &str| {
            ui.horizontal(|ui| name(ui, color, title));
        };
        let small = |ui: &mut egui::Ui, text: &str| {
            ui.label(RichText::new(text).small().weak());
        };
        match &self.connection {
            Connection::Searching => {
                let text = tr!("Looking for an iPod…", "아이팟을 찾는 중…");
                status(ui, colors.weak, text);
            }
            Connection::Disconnected => {
                let text = tr!("No iPod connected", "아이팟이 연결되지 않음");
                status(ui, colors.warning, text);
                let text = tr!(
                    "Connect your iPod nano (6th generation)",
                    "아이팟 나노 6세대를 연결해 주세요"
                );
                small(ui, text);
            }
            Connection::Failed(error) => {
                let text = tr!("Can't use this iPod", "아이팟을 쓸 수 없음");
                status(ui, colors.error, text);
                small(ui, error);
            }
            Connection::Connected(connected) => {
                let root = connected.device.root().display().to_string();
                let drive = root.trim_end_matches('\\');
                let color = match &connected.library {
                    Some(Err(_)) => colors.error,
                    _ => colors.success,
                };
                ui.horizontal(|ui| {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.add_enabled_ui(self.busy.is_none(), |ui| {
                            let label = tr!("Eject iPod", "아이팟 꺼내기");
                            eject = theme::icon_button(ui, icon::EJECT, label)
                                .on_hover_text(label)
                                .clicked();
                        });
                        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                            name(ui, color, &format!("iPod nano  {drive}"));
                        });
                    });
                });
                match &connected.library {
                    None => small(ui, tr!("Reading songs…", "곡 목록을 읽는 중…")),
                    Some(Err(_)) => small(
                        ui,
                        tr!("Couldn't read the song list", "곡 목록을 읽지 못했습니다"),
                    ),
                    Some(Ok(library)) => {
                        let used = 1.0 - library.free as f32 / library.total.max(1) as f32;
                        ui.add_space(2.0);
                        theme::progress(ui, used, 6.0);
                        let free = library.free as f64 / 1e9;
                        let total = library.total as f64 / 1e9;
                        let text = trf!(
                            "{free:.1} GB free of {total:.1} GB",
                            "남은 공간 {free:.1}GB / {total:.1}GB"
                        );
                        small(ui, &text);
                    }
                }
            }
        }
        if eject {
            self.eject();
        }
    }

    fn footer(&mut self, ui: &mut egui::Ui) {
        let colors = theme::palette(ui);
        if let Some(busy) = &self.busy {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let text = tr!(
                        "Don't unplug the iPod until this finishes",
                        "끝날 때까지 아이팟을 분리하지 마세요."
                    );
                    ui.colored_label(colors.warning, text);
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                        ui.add(egui::Label::new(&busy.label).truncate());
                    });
                });
            });
            if let Some(fraction) = busy.fraction {
                theme::progress(ui, fraction, 6.0);
            }
        } else if let Some(notice) = &self.notice {
            let mut close = false;
            ui.horizontal(|ui| {
                let (glyph, color) = match notice.is_error {
                    true => (icon::WARNING, colors.error),
                    false => (icon::CHECK, colors.success),
                };
                let mark = RichText::new(glyph).font(theme::icon_font(16.0));
                ui.label(mark.color(color));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    close = theme::icon_button(ui, icon::CLOSE, tr!("Close", "닫기")).clicked();
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                        let text = egui::Label::new(&notice.text).wrap();
                        ui.add(text.selectable(true));
                    });
                });
            });
            if close {
                self.notice = None;
            }
        }
    }

    fn take_dropped_files(&mut self, ctx: &egui::Context) {
        let paths: Vec<PathBuf> = ctx.input(|input| {
            let files = input.raw.dropped_files.iter();
            files.map(|file| file.path().to_owned()).collect()
        });
        if !paths.is_empty() {
            self.open_files(&paths);
        }
    }

    /// 아이팟에 쓰는 도중에 창을 닫으면 DB가 반쯤 써진 채 남을 수 있다.
    fn guard_closing(&mut self, ctx: &egui::Context) {
        if self.busy.is_some() && ctx.input(|input| input.viewport().close_requested()) {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
        }
    }
}

impl eframe::App for App {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        while let Some(message) = self.worker.receive() {
            self.receive(ctx, message);
        }
        if self.playback.has_just_finished(ctx) {
            self.play_first(ctx, self.playback.following());
        }
        self.guard_closing(ctx);
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.take_dropped_files(&ctx);
        egui::Panel::left("sidebar")
            .exact_size(212.0)
            .resizable(false)
            .frame(theme::side_frame(ui))
            .show(ui, |ui| {
                egui::Panel::bottom("device")
                    .frame(theme::card_frame(ui).inner_margin(12))
                    .show_separator_line(false)
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 5.0;
                        self.device_status(ui);
                    });
                egui::CentralPanel::default()
                    .frame(egui::Frame::NONE)
                    .show(ui, |ui| self.sidebar(ui));
            });
        if let Some(command) = self.playback.show(ui) {
            self.run_playback(&ctx, command);
        }
        self.save_settings(&ctx);
        if self.busy.is_some() || self.notice.is_some() {
            egui::Panel::bottom("footer")
                .frame(theme::bar_frame(ui))
                .show(ui, |ui| self.footer(ui));
        }
        match self.tab {
            Tab::Add => add_view::show(self, ui),
            Tab::Library => library_view::show(self, ui),
            Tab::Playlists => playlist_view::show(self, ui),
            Tab::Backups => backup_view::show(self, ui),
        }
        self.show_picker(&ctx);
        backup_view::show_confirmation(self, &ctx);
        backup_view::show_delete_confirmation(self, &ctx);
        library_view::show_confirmation(self, &ctx);
        tag_view::show(self, &ctx);
        if ctx.input(|input| !input.raw.hovered_files.is_empty()) {
            drop_hint(&ctx);
        }
        self.handle_keys(&ctx);
        self.show_file_dialog(frame);
    }
}

/// 음량을 맞출 수 있는데 아직 맞추지 않은 곡인지.
pub(crate) fn needs_volume(song: &SongEntry) -> bool {
    song.file_exists && !song.has_volume
}

fn describe_export(exported: Exported, folder: &Path) -> String {
    let Exported {
        saved,
        existing,
        missing,
    } = exported;
    let (songs, folder) = (plural(saved, "song"), folder.display());
    let mut text = trf!(
        "Copied {songs} to {folder}",
        "{saved}곡을 저장했습니다: {folder}"
    );
    if existing > 0 {
        text += &trf!(
            " ({existing} already there)",
            " (이미 있는 {existing}곡은 그대로 두었습니다)"
        );
    }
    if missing > 0 {
        text += &trf!(
            " ({missing} without a music file)",
            " (음악 파일이 없는 {missing}곡은 뺐습니다)"
        );
    }
    text
}

fn drop_hint(ctx: &egui::Context) {
    let layer = egui::LayerId::new(egui::Order::Foreground, egui::Id::unique("drop-hint"));
    let painter = ctx.layer_painter(layer);
    let area = ctx.content_rect();
    painter.rect_filled(area, 0.0, egui::Color32::from_black_alpha(225));
    let center = area.center();
    let align = egui::Align2::CENTER_CENTER;
    let white = egui::Color32::WHITE;
    let above = center - vec2(0.0, 64.0);
    painter.text(above, align, icon::MUSIC, theme::icon_font(44.0), white);
    let songs = tr!(
        "Drop songs or folders to add them to the list",
        "음악 파일이나 폴더를 놓으면 목록에 담깁니다"
    );
    let pictures = tr!(
        "Drop a picture to use it as the cover of the selected songs",
        "그림을 놓으면 고른 곡의 표지가 됩니다"
    );
    for (text, y, size) in [(songs, 4.0, 20.0), (pictures, 36.0, 16.0)] {
        let font = egui::FontId::proportional(size);
        painter.text(center + vec2(0.0, y), align, text, font, white);
    }
}
