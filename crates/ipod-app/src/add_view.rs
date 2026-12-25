//! "곡 넣기" 화면: 담아 둔 곡과 고른 곡의 정보.

use eframe::egui::{
    self, Align, Align2, Layout, Rect, RichText, Sense, UiBuilder, Vec2, pos2, vec2,
};

use crate::app::{App, Connection, CoverTarget, FileDialog};
use crate::covers::search_name;
use crate::queue::{KnownSongs, QueuedSong};
use crate::theme;

const ROW_HEIGHT: f32 = 54.0;
const COVER: f32 = 180.0;
const DETAILS_WIDTH: f32 = 260.0;

pub fn show(app: &mut App, ui: &mut egui::Ui) {
    if app.queue.is_empty() {
        egui::CentralPanel::default().show(ui, |ui| empty(app, ui));
        return;
    }
    egui::Panel::bottom("add-actions").show(ui, |ui| {
        ui.add_space(6.0);
        actions(app, ui);
        ui.add_space(6.0);
    });
    egui::Panel::right("song-details")
        .exact_size(DETAILS_WIDTH)
        .resizable(false)
        .show(ui, |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| details(app, ui));
        });
    egui::CentralPanel::default().show(ui, |ui| list(app, ui));
}

fn empty(app: &mut App, ui: &mut egui::Ui) {
    ui.vertical_centered(|ui| {
        ui.add_space((ui.available_height() * 0.32).max(20.0));
        if app.unread > 0 {
            ui.spinner();
            ui.label(format!("{}곡을 읽는 중…", app.unread));
            return;
        }
        ui.heading("MP3 파일이나 폴더를 여기에 끌어다 놓으세요");
        ui.add_space(4.0);
        ui.label(RichText::new("태그와 앨범 사진을 확인한 뒤 아이팟에 넣습니다.").weak());
        ui.add_space(12.0);
        ui.horizontal(|ui| {
            // 단추 두 개를 가운데에 둔다.
            ui.add_space((ui.available_width() - 230.0).max(0.0) / 2.0);
            open_buttons(app, ui);
        });
    });
}

fn open_buttons(app: &mut App, ui: &mut egui::Ui) {
    if ui.button("파일 고르기…").clicked() {
        app.open_dialog(FileDialog::Songs);
    }
    if ui.button("폴더 고르기…").clicked() {
        app.open_dialog(FileDialog::Folder);
    }
}

fn actions(app: &mut App, ui: &mut egui::Ui) {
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
            if ui.button("목록 비우기").clicked() {
                app.queue.clear();
            }
        });
        if app.unread > 0 {
            ui.spinner();
            ui.label(format!("{}곡을 읽는 중…", app.unread));
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let enabled = ready && idle && app.unread == 0 && included > 0;
            let button = theme::primary_button(&format!("아이팟에 {included}곡 넣기"));
            let response = ui.add_enabled(enabled, button);
            if !ready {
                response.on_disabled_hover_text("아이팟을 연결해 주세요");
            } else if response.clicked() {
                app.add_queued_songs();
            }
            if without_art > 0 {
                ui.label(
                    RichText::new(format!("앨범 사진이 없는 곡 {without_art}곡"))
                        .color(theme::WARNING),
                );
            }
        });
    });
}

fn list(app: &mut App, ui: &mut egui::Ui) {
    let no_songs = KnownSongs::default();
    let known = match &app.connection {
        Connection::Connected(connected) => &connected.known,
        _ => &no_songs,
    };
    let idle = app.busy.is_none();
    let count = app.queue.songs().len();
    let mut clicked = None;
    let mut toggled = None;
    let mut removed = None;
    egui::ScrollArea::vertical()
        .auto_shrink(false)
        .show_rows(ui, ROW_HEIGHT, count, |ui, rows| {
            for song in &app.queue.songs()[rows] {
                let selected = app.queue.selected == Some(song.id);
                let size = vec2(ui.available_width(), ROW_HEIGHT);
                let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
                let builder = UiBuilder::new()
                    .id_salt(song.id)
                    .max_rect(rect)
                    .sense(Sense::click())
                    .layout(Layout::left_to_right(Align::Center));
                let row = ui.scope_builder(builder, |ui| {
                    ui.add_enabled_ui(idle, |ui| {
                        row(ui, song, known, selected, &mut toggled, &mut removed);
                    });
                });
                row.response.widget_info(|| {
                    egui::WidgetInfo::selected(
                        egui::accesskit::Role::ListItem,
                        true,
                        selected,
                        &song.fields.title,
                    )
                });
                if row.response.clicked() {
                    clicked = Some(song.id);
                }
            }
        });
    if let Some(id) = clicked {
        app.queue.selected = Some(id);
    }
    if let Some((id, included)) = toggled
        && let Some(song) = app.queue.get_mut(id)
    {
        song.include(included);
    }
    if let Some(id) = removed {
        app.queue.remove(&[id]);
    }
}

fn row(
    ui: &mut egui::Ui,
    song: &QueuedSong,
    known: &KnownSongs,
    selected: bool,
    toggled: &mut Option<(u64, bool)>,
    removed: &mut Option<u64>,
) {
    let rect = ui.max_rect();
    let hovered = ui.rect_contains_pointer(rect);
    let visuals = ui.visuals().clone();
    if selected {
        let fill = visuals.selection.bg_fill.gamma_multiply(0.22);
        ui.painter().rect_filled(rect, 4.0, fill);
    } else if hovered {
        ui.painter().rect_filled(rect, 4.0, visuals.faint_bg_color);
    }
    let title = match song.fields.title.trim() {
        "" => song.file_name(),
        title => title.to_owned(),
    };

    ui.add_space(6.0);
    let mut included = song.is_included(known);
    let checkbox = ui.checkbox(&mut included, "");
    checkbox.widget_info(|| {
        let label = format!("{title} 넣기");
        egui::WidgetInfo::selected(egui::accesskit::Role::CheckBox, true, included, label)
    });
    if checkbox.changed() {
        *toggled = Some((song.id, included));
    }

    let (thumbnail, _) = ui.allocate_exact_size(Vec2::splat(ROW_HEIGHT - 10.0), Sense::hover());
    match &song.art {
        Some(art) => egui::Image::new(&art.texture).paint_at(ui, thumbnail),
        None => {
            ui.painter()
                .rect_filled(thumbnail, 3.0, visuals.extreme_bg_color);
            ui.painter().text(
                thumbnail.center(),
                Align2::CENTER_CENTER,
                "사진\n없음",
                egui::FontId::proportional(11.0),
                theme::WARNING,
            );
        }
    }

    let left = thumbnail.right() + 10.0;
    let mut right = rect.right() - 44.0;
    if song.is_on_ipod(known) {
        let badge = pos2(right, rect.center().y);
        theme::clipped_text(
            ui,
            badge,
            Align2::RIGHT_CENTER,
            "아이팟에 있음",
            12.5,
            theme::WARNING,
            90.0,
        );
        right -= 96.0;
    }
    let width = (right - left).max(20.0);
    let line = |y: f32| pos2(left, rect.top() + y);
    let strong = visuals.strong_text_color();
    theme::clipped_text(ui, line(8.0), Align2::LEFT_TOP, &title, 15.0, strong, width);
    let or_unknown = |text: &str, unknown: &str| match text.trim() {
        "" => unknown.to_owned(),
        text => text.to_owned(),
    };
    let description = format!(
        "{}  ·  {}",
        or_unknown(&song.fields.artist, "아티스트 없음"),
        or_unknown(&song.fields.album, "앨범 없음")
    );
    let weak = visuals.weak_text_color();
    theme::clipped_text(
        ui,
        line(29.0),
        Align2::LEFT_TOP,
        &description,
        12.5,
        weak,
        width,
    );

    let button =
        Rect::from_center_size(pos2(rect.right() - 22.0, rect.center().y), vec2(28.0, 26.0));
    let remove = ui
        .put(button, egui::Button::new("×").frame(false))
        .on_hover_text("목록에서 빼기");
    remove.widget_info(|| {
        let label = format!("{title} 빼기");
        egui::WidgetInfo::labeled(egui::accesskit::Role::Button, true, label)
    });
    if remove.clicked() {
        *removed = Some(song.id);
    }
}

/// 고른 곡의 정보에서 누른 단추.
enum DetailAction {
    FindCover,
    PickCover,
    ClearCover,
    CopyToFolder,
}

fn details(app: &mut App, ui: &mut egui::Ui) {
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
    ui.add_space(6.0);
    ui.add_enabled_ui(idle, |ui| {
        let art = song.art.clone();
        match &art {
            Some(art) => {
                ui.add(
                    egui::Image::new(&art.texture)
                        .fit_to_exact_size(Vec2::splat(COVER))
                        .alt_text("앨범 사진"),
                );
            }
            None => {
                let (rect, _) = ui.allocate_exact_size(Vec2::splat(COVER), Sense::hover());
                let visuals = ui.visuals();
                ui.painter()
                    .rect_filled(rect, 4.0, visuals.extreme_bg_color);
                ui.painter().text(
                    rect.center(),
                    Align2::CENTER_CENTER,
                    "앨범 사진이 없습니다",
                    egui::FontId::proportional(14.0),
                    visuals.weak_text_color(),
                );
            }
        }
        ui.horizontal(|ui| {
            if ui.add(theme::primary_button("표지 검색")).clicked() {
                action = Some(DetailAction::FindCover);
            }
            let pick = ui.button("파일…").on_hover_text("그림 파일에서 고르기");
            if pick.clicked() {
                action = Some(DetailAction::PickCover);
            }
            if art.is_some() && ui.button("빼기").on_hover_text("앨범 사진 빼기").clicked()
            {
                action = Some(DetailAction::ClearCover);
            }
        });
        if same_album.len() > 1 {
            let text = format!("같은 앨범 {}곡에 함께 적용됩니다.", same_album.len());
            ui.label(RichText::new(text).small().weak());
        }
        ui.add_space(6.0);

        let hint = match song.fields.artist.trim() {
            "" => "아티스트와 같음".to_owned(),
            artist => artist.to_owned(),
        };
        for (label, value, hint) in [
            ("제목", &mut song.fields.title, ""),
            ("아티스트", &mut song.fields.artist, ""),
            ("앨범", &mut song.fields.album, ""),
            ("앨범 아티스트", &mut song.fields.album_artist, &hint[..]),
        ] {
            let label = ui.label(label);
            ui.add(
                egui::TextEdit::singleline(value)
                    .id_salt((id, label.id))
                    .hint_text(hint.to_owned())
                    .desired_width(f32::INFINITY),
            )
            .labelled_by(label.id);
        }
        let file_name = song.file_name();
        ui.label(RichText::new(file_name).small().weak());

        if same_folder.len() > 1 {
            let text = format!("아티스트·앨범을 폴더 {}곡에 적용", same_folder.len());
            if ui.add(egui::Button::new(text)).clicked() {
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
