//! 앱의 상태와 창 전체의 배치.

use std::path::PathBuf;

use eframe::egui::{self, Align, Key, Layout, RichText};
use ipod_core::Device;

use crate::picker::{self, CoverPicker, Image};
use crate::queue::{Art, KnownSongs, Queue, sort_dropped};
use crate::theme;
use crate::work::{BackupInfo, Library, Message, Services, Worker};
use crate::{add_view, backup_view, library_view};

pub struct App {
    pub(crate) worker: Worker,
    pub(crate) connection: Connection,
    pub(crate) queue: Queue,
    pub(crate) tab: Tab,
    /// 아이팟에 읽거나 쓰는 중인 일.
    pub(crate) busy: Option<Busy>,
    /// 읽고 있는 MP3 가운데 남은 수.
    pub(crate) unread: usize,
    /// 읽지 못한 파일의 이름.
    unreadable: Vec<String>,
    pub(crate) library_filter: String,
    /// 복원할지 묻고 있는 백업.
    pub(crate) confirm_restore: Option<BackupInfo>,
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

/// 파일 선택 창은 창 핸들이 필요해서 화면을 다 그린 뒤에 연다.
pub(crate) enum FileDialog {
    Songs,
    Folder,
    /// 이 곡들에 쓸 표지.
    Cover(Vec<u64>),
}

impl App {
    pub fn new(ctx: &egui::Context, services: Services) -> Self {
        theme::apply(ctx);
        Self {
            worker: Worker::start(ctx, services),
            connection: Connection::Searching,
            queue: Queue::default(),
            tab: Tab::Add,
            busy: None,
            unread: 0,
            unreadable: Vec::new(),
            library_filter: String::new(),
            confirm_restore: None,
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

    pub(crate) fn open_picker(&mut self, songs: Vec<u64>, artist: String, album: String) {
        let mut picker = CoverPicker::new(songs, artist, album);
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
        self.worker.add_songs(&connected.device, songs);
        self.begin("준비하는 중…");
    }

    pub(crate) fn back_up(&mut self) {
        if let Connection::Connected(connected) = &self.connection {
            self.worker.back_up(&connected.device);
            self.begin("백업하는 중…");
        }
    }

    pub(crate) fn restore(&mut self, backup: &BackupInfo) {
        if let Connection::Connected(connected) = &self.connection {
            self.worker.restore(&connected.device, &backup.dir);
            self.begin("복원하는 중…");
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
            let songs = match (&self.picker, self.queue.selected) {
                (Some(picker), _) => picker.songs.clone(),
                (None, Some(id)) => self.queue.same_album(id),
                (None, None) => Vec::new(),
            };
            if songs.is_empty() && dropped.mp3s.is_empty() {
                self.notify(Err("그림을 표지로 쓸 곡을 먼저 넣어 주세요.".into()));
            } else if !songs.is_empty() {
                self.worker.read_cover_file(songs, image.clone());
            }
        }
        let mut songs = dropped.mp3s;
        let found = songs.len();
        songs.retain(|path| !self.queue.contains(path));
        if songs.is_empty() {
            let has_folder = paths.iter().any(|path| path.is_dir());
            if found > 0 {
                self.notify(Ok("이미 목록에 있는 곡입니다.".into()));
            } else if dropped.others > 0 || has_folder {
                self.notify(Err("넣을 수 있는 MP3를 찾지 못했습니다.".into()));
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
                    }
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
            Message::SongUnreadable(path) => {
                self.unread = self.unread.saturating_sub(1);
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                self.unreadable.push(name.into_owned());
                self.notify(Err(match &self.unreadable[..] {
                    [name] => format!("건너뛴 파일: {name} (MP3로 읽을 수 없습니다)"),
                    [name, rest @ ..] => format!(
                        "건너뛴 파일: {name} 외 {}개 (MP3로 읽을 수 없습니다)",
                        rest.len()
                    ),
                    [] => return,
                }));
            }
            Message::Progress(label, fraction) => self.busy = Some(Busy { label, fraction }),
            Message::Added(added) => {
                if let Ok(songs) = &added {
                    self.queue.remove(songs);
                }
                self.finish(added.map(|songs| {
                    format!(
                        "{}곡을 넣었습니다. Windows에서 아이팟을 안전하게 제거한 뒤 분리하세요.",
                        songs.len()
                    )
                }));
            }
            Message::BackedUp(backup) => {
                self.finish(backup.map(|dir| format!("백업했습니다: {}", dir.display())));
            }
            Message::Restored(report) => self.finish(report.map(|report| {
                format!(
                    "복원했습니다. 파일 {}개를 되돌렸습니다.",
                    report.written + report.removed
                )
            })),
            Message::CoverFile(songs, Ok(cover)) => {
                self.queue.set_art(&songs, Some(Art::new(ctx, cover)));
                self.picker = None;
            }
            Message::CoverFile(_, Err(error)) => self.notify(Err(error)),
            Message::AlbumsFound(generation, albums) => {
                if let Some(picker) = self.current_picker(generation) {
                    match albums {
                        Ok(albums) => picker.found(albums),
                        Err(error) => picker.failed(error),
                    }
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
                self.queue.set_art(&picker.songs, Some(art));
                self.picker = None;
            }
            Some(picker::Action::PickFile) => {
                let songs = picker.songs.clone();
                self.open_dialog(FileDialog::Cover(songs));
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
                let window = window.add_filter("MP3", &["mp3"]);
                if let Some(paths) = window.pick_files() {
                    self.open_files(&paths);
                }
            }
            FileDialog::Folder => {
                if let Some(path) = window.pick_folder() {
                    self.open_files(&[path]);
                }
            }
            FileDialog::Cover(songs) => {
                let window = window.add_filter("그림", &["jpg", "jpeg", "png"]);
                if let Some(path) = window.pick_file() {
                    self.worker.read_cover_file(songs, path);
                }
            }
        }
    }

    fn header(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            let count = |count: usize| match count {
                0 => String::new(),
                count => format!(" ({count})"),
            };
            let songs = match self.connected().and_then(|c| c.library.as_ref()) {
                Some(Ok(library)) => library.listing.songs.len(),
                _ => 0,
            };
            for (tab, label) in [
                (
                    Tab::Add,
                    format!("곡 넣기{}", count(self.queue.songs().len())),
                ),
                (Tab::Library, format!("아이팟 곡 목록{}", count(songs))),
                (Tab::Backups, "백업".to_owned()),
            ] {
                ui.selectable_value(&mut self.tab, tab, RichText::new(label).size(16.0));
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                self.device_status(ui);
            });
        });
    }

    fn device_status(&self, ui: &mut egui::Ui) {
        match &self.connection {
            Connection::Searching => {
                ui.label("아이팟을 찾는 중…");
            }
            Connection::Disconnected => {
                ui.label(RichText::new("아이팟 나노 6세대를 연결해 주세요").color(theme::WARNING));
            }
            Connection::Failed(error) => {
                ui.colored_label(ui.visuals().error_fg_color, error);
            }
            Connection::Connected(connected) => {
                let root = connected.device.root().display().to_string();
                let drive = root.trim_end_matches('\\');
                match &connected.library {
                    None => {
                        ui.label(format!("아이팟 {drive} 읽는 중…"));
                        ui.spinner();
                    }
                    Some(Err(_)) => {
                        ui.colored_label(
                            ui.visuals().error_fg_color,
                            format!("아이팟 {drive} 곡 목록을 읽지 못했습니다"),
                        );
                    }
                    Some(Ok(library)) => {
                        let gigabytes = |bytes: u64| bytes as f64 / 1e9;
                        let used = 1.0 - library.free as f32 / library.total.max(1) as f32;
                        ui.add(egui::ProgressBar::new(used).desired_width(90.0));
                        ui.label(format!(
                            "아이팟 {drive}  남은 공간 {:.1}GB / {:.1}GB",
                            gigabytes(library.free),
                            gigabytes(library.total)
                        ));
                    }
                }
            }
        }
    }

    fn footer(&mut self, ui: &mut egui::Ui) {
        if let Some(busy) = &self.busy {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(&busy.label);
            });
            if let Some(fraction) = busy.fraction {
                ui.add(egui::ProgressBar::new(fraction).desired_height(6.0));
            }
            ui.label(RichText::new("끝날 때까지 아이팟을 분리하지 마세요.").color(theme::WARNING));
        } else if let Some(notice) = &self.notice {
            let mut close = false;
            ui.horizontal(|ui| {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    close = ui.button("닫기").clicked();
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                        let mut text = RichText::new(&notice.text);
                        if notice.is_error {
                            text = text.color(ui.visuals().error_fg_color);
                        }
                        ui.add(egui::Label::new(text).wrap().selectable(true));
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
        self.guard_closing(ctx);
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.take_dropped_files(&ctx);
        egui::Panel::top("header").show(ui, |ui| {
            ui.add_space(6.0);
            self.header(ui);
            ui.add_space(4.0);
        });
        if self.busy.is_some() || self.notice.is_some() {
            egui::Panel::bottom("footer").show(ui, |ui| {
                ui.add_space(6.0);
                self.footer(ui);
                ui.add_space(6.0);
            });
        }
        match self.tab {
            Tab::Add => add_view::show(self, ui),
            Tab::Library => library_view::show(self, ui),
            Tab::Backups => backup_view::show(self, ui),
        }
        self.show_picker(&ctx);
        backup_view::show_confirmation(self, &ctx);
        if ctx.input(|input| !input.raw.hovered_files.is_empty()) {
            drop_hint(&ctx);
        }
        // 지운 곡이 글자 입력 중에 사라지지 않도록, 입력하는 칸이 없을 때만 Delete를 받는다.
        let typing = ctx.memory(|memory| memory.focused().is_some());
        if self.tab == Tab::Add
            && self.picker.is_none()
            && self.busy.is_none()
            && !typing
            && ctx.input(|input| input.key_pressed(Key::Delete))
            && let Some(id) = self.queue.selected
        {
            self.queue.remove(&[id]);
        }
        self.show_file_dialog(frame);
    }
}

fn drop_hint(ctx: &egui::Context) {
    let layer = egui::LayerId::new(egui::Order::Foreground, egui::Id::unique("drop-hint"));
    let painter = ctx.layer_painter(layer);
    let area = ctx.content_rect();
    painter.rect_filled(area, 0.0, egui::Color32::from_black_alpha(170));
    painter.text(
        area.center(),
        egui::Align2::CENTER_CENTER,
        "MP3나 폴더를 놓으면 목록에 담깁니다\n그림을 놓으면 고른 앨범의 표지가 됩니다",
        egui::FontId::proportional(22.0),
        egui::Color32::WHITE,
    );
}
