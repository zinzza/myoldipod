//! "아이팟 곡 목록" 화면: 곡을 골라 사진을 넣고, 재생목록에 담고, 지운다.

use eframe::egui::{self, Align, Layout, RichText, Sense};
use egui_extras::{Column, TableBuilder};
use ipod_core::{Listing, SongEntry};

use crate::app::{App, Connection, CoverTarget, FileDialog};
use crate::covers::search_name;
use crate::selection::Selection;
use crate::theme;

const ROW_HEIGHT: f32 = 26.0;
/// 지우기 전에 이름을 보여 줄 곡 수.
const NAMED_SONGS: usize = 6;

/// 고른 곡들로 할 일.
enum Action {
    SelectShown,
    SelectAlbums,
    FindCover,
    PickCover,
    /// `None`이면 새 재생목록을 만든다.
    AddToPlaylist(Option<u64>),
    Remove,
    ReadEmbeddedCovers,
}

pub fn show(app: &mut App, ui: &mut egui::Ui) {
    if app.selection.cover_count() > 0 && app.connected().is_some() {
        egui::Panel::bottom("cover-actions").show(ui, |ui| {
            ui.add_space(6.0);
            cover_bar(app, ui);
            ui.add_space(6.0);
        });
    }
    let action = egui::CentralPanel::default()
        .show(ui, |ui| {
            let listing = match &app.connection {
                Connection::Connected(connected) => match &connected.library {
                    Some(Ok(library)) => &library.listing,
                    Some(Err(error)) => {
                        ui.colored_label(ui.visuals().error_fg_color, error);
                        return None;
                    }
                    None => {
                        ui.spinner();
                        return None;
                    }
                },
                _ => {
                    ui.label("아이팟을 연결하면 들어 있는 곡이 여기에 나옵니다.");
                    return None;
                }
            };
            filters(&mut app.selection, listing, ui);
            let playlists: Vec<(u64, String)> = app
                .playlists
                .drafts()
                .iter()
                .filter(|draft| draft.editable)
                .map(|draft| (draft.key, draft.name.clone()))
                .collect();
            let idle = app.busy.is_none();
            let action = ui
                .add_enabled_ui(idle, |ui| actions(&app.selection, listing, &playlists, ui))
                .inner;
            warnings(listing, ui);
            ui.add_space(4.0);
            let shown = listing
                .songs
                .iter()
                .filter(|song| app.selection.shows(song));
            let shown: Vec<&SongEntry> = shown.collect();
            table(&mut app.selection, &shown, ui);
            action
        })
        .inner;
    if let Some(action) = action {
        run(app, action);
    }
}

fn cover_bar(app: &mut App, ui: &mut egui::Ui) {
    let count = app.selection.cover_count();
    ui.horizontal(|ui| {
        ui.colored_label(
            theme::WARNING,
            format!("사진을 고른 {count}곡이 있습니다. 아직 아이팟에 쓰지 않았습니다."),
        );
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.add_enabled_ui(app.busy.is_none(), |ui| {
                let write = theme::primary_button(&format!("{count}곡의 사진을 아이팟에 쓰기"));
                if ui.add(write).clicked() {
                    app.write_covers();
                }
                if ui.button("고른 사진 취소").clicked() {
                    app.selection.clear_covers();
                }
            });
        });
    });
}

fn filters(selection: &mut Selection, listing: &Listing, ui: &mut egui::Ui) {
    let songs = &listing.songs;
    ui.horizontal(|ui| {
        let label = ui.label("찾기");
        ui.add(
            egui::TextEdit::singleline(&mut selection.filter)
                .hint_text("제목, 아티스트, 앨범")
                .desired_width(260.0),
        )
        .labelled_by(label.id);
        ui.checkbox(&mut selection.only_without_art, "사진 없는 곡만");
        let size: u64 = songs.iter().map(|song| song.file_size).sum();
        let without_art = songs.iter().filter(|song| !song.has_artwork).count();
        let mut summary = format!(
            "모두 {}곡, {:.1}GB. 사진 없는 곡 {without_art}곡",
            songs.len(),
            size as f64 / 1e9
        );
        let shown = songs.iter().filter(|song| selection.shows(song)).count();
        if shown < songs.len() {
            summary = format!("{shown}곡 보임  ·  {summary}");
        }
        ui.label(RichText::new(summary).weak());
    });
}

fn actions(
    selection: &Selection,
    listing: &Listing,
    playlists: &[(u64, String)],
    ui: &mut egui::Ui,
) -> Option<Action> {
    let mut action = None;
    let count = selection.len();
    ui.horizontal_wrapped(|ui| {
        let mut button = |ui: &mut egui::Ui, text: &str, pressed: Action| {
            if ui.button(text).clicked() {
                action = Some(pressed);
            }
        };
        button(ui, "모두 고르기", Action::SelectShown);
        ui.add_enabled_ui(count > 0, |ui| {
            button(ui, "같은 앨범 고르기", Action::SelectAlbums);
            ui.separator();
            button(ui, "표지 검색", Action::FindCover);
            button(ui, "사진 파일…", Action::PickCover);
            ui.menu_button("재생목록에 넣기", |ui| {
                for (key, name) in playlists {
                    button(ui, name, Action::AddToPlaylist(Some(*key)));
                }
                if !playlists.is_empty() {
                    ui.separator();
                }
                button(ui, "새 재생목록에 넣기", Action::AddToPlaylist(None));
            });
            button(ui, "삭제…", Action::Remove);
        });
        if listing.songs.iter().any(|song| !song.has_artwork) {
            let find = ui.button("MP3 안의 사진 찾기").on_hover_text(
                "사진이 없는 곡의 음악 파일을 아이팟에서 읽어, 안에 들어 있는 사진을 찾습니다",
            );
            if find.clicked() {
                action = Some(Action::ReadEmbeddedCovers);
            }
        }
        if count > 0 {
            ui.label(RichText::new(format!("{count}곡 고름")).strong());
        }
    });
    action
}

fn warnings(listing: &Listing, ui: &mut egui::Ui) {
    let missing = listing.songs.iter().filter(|song| !song.file_exists);
    let missing = missing.count();
    let unlisted = listing.unlisted_files.len();
    if missing > 0 {
        let text = format!("음악 파일이 없어 재생되지 않는 곡이 {missing}곡 있습니다.");
        ui.colored_label(theme::WARNING, text);
    }
    if unlisted > 0 {
        let text =
            format!("곡 목록에 없어 아이팟에 보이지 않는 음악 파일이 {unlisted}개 있습니다.");
        ui.colored_label(theme::WARNING, text);
    }
}

fn table(selection: &mut Selection, shown: &[&SongEntry], ui: &mut egui::Ui) {
    let mut toggled = None;
    let mut clicked = None;
    let available = ui.available_height();
    let resizable = |width: f32| {
        Column::initial(width)
            .at_least(80.0)
            .clip(true)
            .resizable(true)
    };
    TableBuilder::new(ui)
        .striped(true)
        .sense(Sense::click())
        .max_scroll_height(available)
        .auto_shrink(false)
        .column(Column::exact(24.0))
        .column(Column::remainder().at_least(160.0).clip(true))
        .column(resizable(200.0))
        .column(resizable(240.0))
        .column(Column::exact(56.0))
        .column(Column::exact(56.0))
        .header(ROW_HEIGHT, |mut header| {
            for title in ["", "제목", "아티스트", "앨범", "시간", "사진"] {
                header.col(|ui| {
                    ui.strong(title);
                });
            }
        })
        .body(|body| {
            body.rows(ROW_HEIGHT, shown.len(), |mut row| {
                let song = shown[row.index()];
                let mut selected = selection.contains(song.id);
                row.set_selected(selected);
                row.col(|ui| {
                    let checkbox = ui.checkbox(&mut selected, "");
                    checkbox.widget_info(|| {
                        let label = format!("{} 고르기", song.title);
                        let role = egui::accesskit::Role::CheckBox;
                        egui::WidgetInfo::selected(role, true, selected, label)
                    });
                    if checkbox.changed() {
                        toggled = Some(song.id);
                    }
                });
                let seconds = song.duration_ms / 1000;
                let time = format!("{}:{:02}", seconds / 60, seconds % 60);
                row.col(|ui| {
                    let mut title = RichText::new(&song.title);
                    if !song.file_exists {
                        title = title.color(theme::WARNING);
                    }
                    truncated(ui, title);
                });
                for text in [&song.artist, &song.album] {
                    row.col(|ui| truncated(ui, text.as_deref().unwrap_or("-").into()));
                }
                row.col(|ui| truncated(ui, time.into()));
                row.col(|ui| match selection.cover(song.id) {
                    Some(art) => {
                        let size = egui::Vec2::splat(ROW_HEIGHT - 4.0);
                        let image = egui::Image::new(&art.texture).fit_to_exact_size(size);
                        ui.add(image.alt_text(format!("{} 새 사진", song.title)));
                    }
                    None => truncated(ui, if song.has_artwork { "있음" } else { "-" }.into()),
                });
                if row.response().clicked() {
                    clicked = Some(song.id);
                }
            });
        });
    if let Some(song) = toggled {
        selection.toggle(song);
    } else if let Some(song) = clicked {
        let order: Vec<i64> = shown.iter().map(|song| song.id).collect();
        let modifiers = ui.input(|input| input.modifiers);
        selection.click(song, modifiers, &order);
    }
}

fn truncated(ui: &mut egui::Ui, text: RichText) {
    ui.add(egui::Label::new(text).truncate());
}

fn run(app: &mut App, action: Action) {
    let Connection::Connected(connected) = &app.connection else {
        return;
    };
    let Some(Ok(library)) = &connected.library else {
        return;
    };
    let songs = &library.listing.songs;
    let selected = app.selection.ids();
    match action {
        Action::SelectShown => {
            let shown = songs.iter().filter(|song| app.selection.shows(song));
            let shown: Vec<i64> = shown.map(|song| song.id).collect();
            // 이미 모두 골랐으면 해제한다.
            match shown.iter().all(|&song| app.selection.contains(song)) {
                true => app.selection.clear(),
                false => app.selection.select(shown),
            }
        }
        Action::SelectAlbums => {
            let is_selected = |song: &&SongEntry| app.selection.contains(song.id);
            // 앨범 이름을 모르는 곡끼리는 같은 앨범이 아니다.
            let albums: Vec<i64> = songs
                .iter()
                .filter(is_selected)
                .filter(|song| song.album.is_some())
                .map(|song| song.album_id)
                .collect();
            let same = songs.iter().filter(|song| albums.contains(&song.album_id));
            let same: Vec<i64> = same.map(|song| song.id).collect();
            app.selection.select(same);
        }
        Action::FindCover => {
            let first = songs.iter().find(|song| app.selection.contains(song.id));
            if let Some(song) = first {
                let artist = song.artist.clone().unwrap_or_default();
                let album = search_name(song.album.as_deref().unwrap_or_default()).to_owned();
                app.open_picker(CoverTarget::Ipod(selected), artist, album);
            }
        }
        Action::PickCover => {
            app.open_dialog(FileDialog::Cover(CoverTarget::Ipod(selected)));
        }
        Action::AddToPlaylist(key) => {
            // 고른 순서가 아니라 목록에 보이는 순서로 담는다.
            let ordered = songs.iter().map(|song| song.id);
            let ordered: Vec<i64> = ordered.filter(|&id| app.selection.contains(id)).collect();
            app.add_to_playlist(key, &ordered);
        }
        Action::Remove => app.confirm_remove = true,
        Action::ReadEmbeddedCovers => app.read_embedded_covers(),
    }
}

pub fn show_confirmation(app: &mut App, ctx: &egui::Context) {
    let library = app
        .connected()
        .and_then(|connected| connected.library.as_ref());
    let Some(Ok(library)) = library.filter(|_| app.confirm_remove) else {
        app.confirm_remove = false;
        return;
    };
    let songs: Vec<&SongEntry> = library
        .listing
        .songs
        .iter()
        .filter(|song| app.selection.contains(song.id))
        .collect();
    if songs.is_empty() {
        app.confirm_remove = false;
        return;
    }
    let mut confirmed = false;
    let mut cancelled = false;
    let modal = theme::modal(ctx, "confirm-remove").show(ctx, |ui| {
        ui.set_width(440.0);
        ui.heading(format!("아이팟에서 {}곡을 지울까요?", songs.len()));
        for song in songs.iter().take(NAMED_SONGS) {
            let artist = song.artist.as_deref().unwrap_or("아티스트 없음");
            truncated(ui, format!("{} - {artist}", song.title).into());
        }
        if songs.len() > NAMED_SONGS {
            ui.label(format!("외 {}곡", songs.len() - NAMED_SONGS));
        }
        ui.add_space(4.0);
        ui.label("음악 파일도 아이팟에서 지웁니다. 먼저 PC에 백업하므로 ‘백업’ 화면에서 되돌릴 수 있습니다.");
        ui.add_space(8.0);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            confirmed = ui.add(theme::primary_button("지우기")).clicked();
            cancelled = ui.button("취소").clicked();
        });
    });
    if confirmed || cancelled || modal.should_close() {
        app.confirm_remove = false;
    }
    if confirmed {
        app.remove_selected_songs();
    }
}
