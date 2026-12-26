//! "곡 넣기" 화면: 담아 둔 곡과 고른 곡의 정보.

use std::time::Duration;

use eframe::egui::{
    self, Align, Align2, Layout, Rect, RichText, Sense, Ui, UiBuilder, Vec2, WidgetInfo,
    accesskit::Role, pos2, vec2,
};
use ipod_core::{plural, tr, trf};

use crate::app::{App, Connection, CoverTarget, FileDialog};
use crate::backup_view;
use crate::covers::search_name;
use crate::keys;
use crate::playback::{self, State, Track, TrackId};
use crate::queue::{KnownSongs, QueuedSong};
use crate::theme::{self, icon};

const ROW_HEIGHT: f32 = 58.0;
const DETAILS_WIDTH: f32 = 268.0;

pub fn show(app: &mut App, ui: &mut Ui) {
    if app.queue.is_empty() {
        let frame = theme::page_frame(ui);
        egui::CentralPanel::default()
            .frame(frame)
            .show(ui, |ui| empty(app, ui));
        return;
    }
    egui::Panel::bottom("add-actions")
        .frame(theme::bar_frame(ui))
        .show(ui, |ui| actions(app, ui));
    egui::Panel::right("song-details")
        .exact_size(DETAILS_WIDTH)
        .resizable(false)
        .frame(theme::side_frame(ui))
        .show(ui, |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| details(app, ui));
        });
    egui::CentralPanel::default()
        .frame(theme::page_frame(ui))
        .show(ui, |ui| {
            theme::title(
                ui,
                tr!("Add songs", "곡 넣기"),
                tr!(
                    "Check the tags and covers before copying",
                    "태그와 앨범 사진을 확인한 뒤 아이팟에 넣습니다"
                ),
            );
            ui.add_space(4.0);
            list(app, ui);
        });
}

fn reading(unread: usize) -> String {
    let songs = plural(unread, "song");
    trf!("Reading {songs}…", "{unread}곡을 읽는 중…")
}

fn empty(app: &mut App, ui: &mut Ui) {
    let area = ui.max_rect();
    let colors = theme::palette(ui);
    let corners = [
        area.left_top(),
        area.right_top(),
        area.right_bottom(),
        area.left_bottom(),
        area.left_top(),
    ];
    let stroke = egui::Stroke::new(1.5, colors.weak.gamma_multiply(0.45));
    ui.painter()
        .extend(egui::Shape::dashed_line(&corners, stroke, 7.0, 6.0));
    if app.unread > 0 {
        theme::empty_state(ui, icon::MUSIC, &reading(app.unread), "");
        ui.vertical_centered(|ui| ui.spinner());
        return;
    }
    theme::empty_state(
        ui,
        icon::MUSIC,
        tr!(
            "Drop MP3s, M4As or folders here",
            "MP3·M4A 파일이나 폴더를 여기에 끌어다 놓으세요"
        ),
        tr!(
            "You can check the tags and covers before anything is copied",
            "태그와 앨범 사진을 확인한 뒤 아이팟에 넣습니다"
        ),
    );
    ui.add_space(10.0);
    // 단추 두 개를 가운데에 둔다. 너비는 앞서 그린 것을 재어 정한다.
    let id = ui.scope_id().with("buttons");
    let width = ui.data(|data| data.get_temp::<f32>(id)).unwrap_or(260.0);
    ui.horizontal(|ui| {
        ui.add_space((ui.available_width() - width).max(0.0) / 2.0);
        let buttons = ui.scope(|ui| open_buttons(app, ui)).response.rect.width();
        ui.data_mut(|data| data.insert_temp(id, buttons));
    });
}

fn open_buttons(app: &mut App, ui: &mut Ui) {
    if theme::button(ui, icon::MUSIC, tr!("Choose files…", "파일 고르기…")).clicked() {
        app.open_dialog(FileDialog::Songs);
    }
    if theme::button(ui, icon::FOLDER, tr!("Choose folder…", "폴더 고르기…")).clicked() {
        app.open_dialog(FileDialog::Folder);
    }
}

fn actions(app: &mut App, ui: &mut Ui) {
    let no_songs = KnownSongs::default();
    let known = app.connected().map_or(&no_songs, |c| &c.known);
    let songs = app.queue.songs();
    let included = songs.iter().filter(|song| song.is_included(known)).count();
    let without_art = songs
        .iter()
        .filter(|song| song.is_included(known) && song.art.is_none())
        .count();
    let ready = matches!(&app.connection, Connection::Connected(connected)
        if matches!(connected.library, Some(Ok(_))));
    let idle = app.busy.is_none();

    ui.horizontal(|ui| {
        ui.add_enabled_ui(idle, |ui| {
            open_buttons(app, ui);
            if ui.button(tr!("Clear list", "목록 비우기")).clicked() {
                app.queue.clear();
            }
        });
        if app.unread > 0 {
            ui.spinner();
            ui.label(reading(app.unread));
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let enabled = ready && idle && app.unread == 0 && included > 0;
            let count = plural(included, "song");
            let text = trf!("Add {count} to iPod", "아이팟에 {included}곡 넣기");
            let response = ui.add_enabled(enabled, theme::primary_button(&text));
            if !ready {
                response.on_disabled_hover_text(tr!("Connect your iPod", "아이팟을 연결해 주세요"));
            } else if response.clicked() {
                app.add_queued_songs();
            }
            backup_view::bar_choice(app, ui);
            // 좁은 창에서는 뺀다. 목록의 곡마다 사진이 없다고 나와 있다.
            if without_art > 0 && ui.available_width() > 60.0 {
                let text = trf!(
                    "{without_art} without a cover",
                    "앨범 사진이 없는 곡 {without_art}곡"
                );
                let color = theme::palette(ui).warning;
                ui.add(egui::Label::new(RichText::new(text).color(color)).truncate());
            }
        });
    });
}

/// 목록에서 한 일.
#[derive(Default)]
struct Changes {
    clicked: Option<u64>,
    toggled: Option<(u64, bool)>,
    removed: Option<u64>,
    played: Option<u64>,
}

fn list(app: &mut App, ui: &mut Ui) {
    ui.spacing_mut().item_spacing.y = 2.0;
    let count = app.queue.songs().len();
    let position = |id: Option<u64>| {
        let mut songs = app.queue.songs().iter();
        songs.position(|song| Some(song.id) == id)
    };
    let page = (ui.available_height() / (ROW_HEIGHT + 2.0)) as usize;
    let step = app.list_step(ui.ctx());
    let moved =
        step.and_then(|step| step.target(position(app.queue.selected), count, page.max(2) - 1));
    if let Some(row) = moved {
        app.queue.selected = Some(app.queue.songs()[row].id);
    }

    let no_songs = KnownSongs::default();
    let known = match &app.connection {
        Connection::Connected(connected) => &connected.known,
        _ => &no_songs,
    };
    let idle = app.busy.is_none();
    let mut changes = Changes::default();
    egui::ScrollArea::vertical()
        .auto_shrink(false)
        .show_rows(ui, ROW_HEIGHT, count, |ui, rows| {
            if let Some(row) = moved {
                keys::scroll_to_row(ui, row, rows.start, ROW_HEIGHT);
            }
            for song in &app.queue.songs()[rows] {
                let selected = app.queue.selected == Some(song.id);
                let state = app.playback.state_of(TrackId::Queue(song.id));
                let size = vec2(ui.available_width(), ROW_HEIGHT);
                let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
                let builder = UiBuilder::new()
                    .id_salt(song.id)
                    .max_rect(rect)
                    .sense(Sense::click())
                    .layout(Layout::left_to_right(Align::Center));
                let row = ui.scope_builder(builder, |ui| {
                    ui.add_enabled_ui(idle, |ui| {
                        row(ui, song, known, selected, state, &mut changes);
                    });
                });
                row.response.widget_info(|| {
                    WidgetInfo::selected(Role::ListItem, true, selected, &song.fields.title)
                });
                if row.response.clicked() {
                    changes.clicked = Some(song.id);
                }
                if row.response.double_clicked() {
                    changes.played = Some(song.id);
                }
            }
        });
    if let Some(id) = changes.clicked {
        app.queue.selected = Some(id);
    }
    if let Some((id, included)) = changes.toggled
        && let Some(song) = app.queue.get_mut(id)
    {
        song.include(included);
    }
    if let Some(id) = changes.removed {
        app.queue.remove(&[id]);
    }
    if let Some(id) = changes.played {
        play(app, id);
    }
}

/// 담아 둔 곡을 PC에 있는 파일로 들어 본다.
pub fn play(app: &mut App, id: u64) {
    if let Some(track) = track(app, id) {
        app.play(track);
    }
}

/// 재생할 곡의 정보. 목록에서 뺐으면 `None`.
pub fn track(app: &App, id: u64) -> Option<Track> {
    let song = app.queue.get(id)?;
    Some(Track {
        id: TrackId::Queue(id),
        title: title_of(song),
        artist: song.fields.artist.clone(),
        duration: Duration::from_millis(song.duration_ms()),
        cover: song.art.as_ref().map(|art| art.texture.clone()),
        path: song.path().to_owned(),
    })
}

fn title_of(song: &QueuedSong) -> String {
    match song.fields.title.trim() {
        "" => song.file_name(),
        title => title.to_owned(),
    }
}

fn row(
    ui: &mut Ui,
    song: &QueuedSong,
    known: &KnownSongs,
    selected: bool,
    state: Option<State>,
    changes: &mut Changes,
) {
    let rect = ui.max_rect();
    let hovered = ui.rect_contains_pointer(rect);
    let colors = theme::palette(ui);
    if selected {
        ui.painter().rect_filled(rect, 10.0, colors.selected);
    } else if hovered {
        ui.painter().rect_filled(rect, 10.0, colors.raised);
    }
    let title = title_of(song);

    ui.add_space(10.0);
    let mut included = song.is_included(known);
    let checkbox = ui.checkbox(&mut included, "");
    checkbox.widget_info(|| {
        let label = trf!("Include {title}", "{title} 넣기");
        WidgetInfo::selected(Role::CheckBox, true, included, label)
    });
    if checkbox.changed() {
        changes.toggled = Some((song.id, included));
    }

    let (cover, _) = ui.allocate_exact_size(Vec2::splat(ROW_HEIGHT - 14.0), Sense::hover());
    let texture = song.art.as_ref().map(|art| &art.texture);
    theme::paint_cover(ui, cover, texture, icon::PICTURE);
    if playback::cover_button(ui, cover, "play", &title, state, hovered) {
        changes.played = Some(song.id);
    }

    let left = cover.right() + 12.0;
    let mut right = rect.right() - 48.0;
    let mut badge = |text: &str, width: f32| {
        let position = pos2(right, rect.center().y);
        let align = Align2::RIGHT_CENTER;
        theme::text(ui, position, align, text, 12.5, colors.warning, width);
        right -= width + 8.0;
    };
    if song.is_on_ipod(known) {
        badge(tr!("Already on iPod", "아이팟에 있음"), 94.0);
    } else if song.art.is_none() {
        badge(tr!("No cover", "사진 없음"), 58.0);
    }
    let width = (right - left).max(20.0);
    let line = |y: f32| pos2(left, rect.top() + y);
    let top = Align2::LEFT_TOP;
    theme::strong_text(ui, line(9.0), top, &title, 14.5, colors.text, width);
    let or_unknown = |text: &str, unknown: &str| match text.trim() {
        "" => unknown.to_owned(),
        text => text.to_owned(),
    };
    let description = format!(
        "{}  ·  {}",
        or_unknown(&song.fields.artist, tr!("No artist", "아티스트 없음")),
        or_unknown(&song.fields.album, tr!("No album", "앨범 없음"))
    );
    theme::text(ui, line(31.0), top, &description, 12.5, colors.weak, width);

    let button = Rect::from_center_size(
        pos2(rect.right() - 24.0, rect.center().y),
        Vec2::splat(30.0),
    );
    let label = trf!("Remove {title}", "{title} 빼기");
    let mut place = ui.new_child(UiBuilder::new().id_salt("remove").max_rect(button));
    let remove = theme::icon_button(&mut place, icon::CLOSE, &label)
        .on_hover_text(tr!("Remove from the list", "목록에서 빼기"));
    if remove.clicked() {
        changes.removed = Some(song.id);
    }
}

/// 고른 곡의 정보에서 누른 단추.
enum DetailAction {
    FindCover,
    PickCover,
    ClearCover,
    CopyToFolder,
}

fn details(app: &mut App, ui: &mut Ui) {
    let Some(id) = app.queue.selected_song().map(|song| song.id) else {
        return;
    };
    let same_album = app.queue.same_album(id);
    let same_folder = app.queue.same_folder(id);
    let idle = app.busy.is_none();
    let Some(song) = app.queue.get_mut(id) else {
        return;
    };

    let mut action = None;
    ui.add_enabled_ui(idle, |ui| {
        let art = song.art.clone();
        let side = ui.available_width().min(200.0);
        let (cover, response) = ui.allocate_exact_size(Vec2::splat(side), Sense::hover());
        theme::paint_cover(
            ui,
            cover,
            art.as_ref().map(|art| &art.texture),
            icon::PICTURE,
        );
        let label = match art.is_some() {
            true => tr!("Album cover", "앨범 사진"),
            false => tr!("No album cover", "앨범 사진이 없습니다"),
        };
        response.widget_info(|| WidgetInfo::labeled(Role::Image, true, label));
        ui.add_space(2.0);
        let find = theme::primary_button(tr!("Find cover", "표지 검색")).icon(icon::SEARCH);
        if ui.add(find).clicked() {
            action = Some(DetailAction::FindCover);
        }
        ui.horizontal(|ui| {
            let pick = theme::button(ui, icon::PICTURE, tr!("File…", "파일…"))
                .on_hover_text(tr!("Choose a picture file", "그림 파일에서 고르기"));
            if pick.clicked() {
                action = Some(DetailAction::PickCover);
            }
            if art.is_some()
                && ui
                    .button(tr!("Remove", "빼기"))
                    .on_hover_text(tr!("Remove the cover", "앨범 사진 빼기"))
                    .clicked()
            {
                action = Some(DetailAction::ClearCover);
            }
        });
        if same_album.len() > 1 {
            let count = same_album.len();
            let text = trf!(
                "Applies to {count} songs on this album",
                "같은 앨범 {count}곡에 함께 적용됩니다."
            );
            ui.label(RichText::new(text).small().weak());
        }
        ui.add_space(4.0);

        let hint = match song.fields.artist.trim() {
            "" => tr!("Same as artist", "아티스트와 같음").to_owned(),
            artist => artist.to_owned(),
        };
        ui.spacing_mut().item_spacing.y = 4.0;
        for (label, value, hint) in [
            (tr!("Title", "제목"), &mut song.fields.title, ""),
            (tr!("Artist", "아티스트"), &mut song.fields.artist, ""),
            (tr!("Album", "앨범"), &mut song.fields.album, ""),
            (
                tr!("Album artist", "앨범 아티스트"),
                &mut song.fields.album_artist,
                &hint[..],
            ),
        ] {
            let label = ui.label(RichText::new(label).small().weak());
            ui.add(
                egui::TextEdit::singleline(value)
                    .id_salt((id, label.id))
                    .hint_text(hint.to_owned())
                    .margin(vec2(9.0, 6.0))
                    .desired_width(f32::INFINITY),
            )
            .labelled_by(label.id);
            ui.add_space(3.0);
        }
        let file_name = RichText::new(song.file_name()).small().weak();
        ui.add(egui::Label::new(file_name).truncate());

        if same_folder.len() > 1 {
            let count = same_folder.len();
            let text = trf!(
                "Use artist and album for all {count} songs in this folder",
                "아티스트·앨범을 폴더 {count}곡에 적용"
            );
            if ui.add(egui::Button::new(text).wrap()).clicked() {
                action = Some(DetailAction::CopyToFolder);
            }
        }
    });

    let fields = song.fields.clone();
    match action {
        None => {}
        Some(DetailAction::FindCover) => {
            let artist = match fields.album_artist.trim() {
                "" => fields.artist,
                artist => artist.to_owned(),
            };
            let album = search_name(&fields.album).to_owned();
            app.open_picker(CoverTarget::Queue(same_album), artist, album);
        }
        Some(DetailAction::PickCover) => {
            app.open_dialog(FileDialog::Cover(CoverTarget::Queue(same_album)));
        }
        Some(DetailAction::ClearCover) => app.queue.set_art(&same_album, None),
        Some(DetailAction::CopyToFolder) => {
            for id in same_folder {
                if let Some(song) = app.queue.get_mut(id) {
                    song.fields.artist = fields.artist.clone();
                    song.fields.album = fields.album.clone();
                    song.fields.album_artist = fields.album_artist.clone();
                }
            }
        }
    }
}
