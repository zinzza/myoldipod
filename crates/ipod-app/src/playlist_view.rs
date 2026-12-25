//! "재생목록" 화면.

use std::collections::HashMap;

use eframe::egui::{self, Align, Align2, Layout, Rect, RichText, Sense, UiBuilder, pos2, vec2};
use ipod_core::SongEntry;

use crate::app::{App, Connection};
use crate::playlists::Draft;
use crate::theme;

const ROW_HEIGHT: f32 = 32.0;
const LIST_WIDTH: f32 = 230.0;

/// 곡 하나에 누른 단추.
enum SongAction {
    /// (곡의 자리, 새 자리). `Draft::move_song`의 뜻과 같다.
    Move(usize, usize),
    Remove(usize),
}

pub fn show(app: &mut App, ui: &mut egui::Ui) {
    let is_loaded = matches!(&app.connection, Connection::Connected(connected)
        if matches!(connected.library, Some(Ok(_))));
    if !is_loaded {
        egui::CentralPanel::default().show(ui, |ui| {
            ui.label("아이팟을 연결하면 재생목록이 여기에 나옵니다.");
        });
        return;
    }
    if app.playlists.has_changes() {
        egui::Panel::bottom("playlist-actions").show(ui, |ui| {
            ui.add_space(6.0);
            save_bar(app, ui);
            ui.add_space(6.0);
        });
    }
    let idle = app.busy.is_none() && !app.playlists.is_outdated();
    egui::Panel::left("playlists")
        .exact_size(LIST_WIDTH)
        .resizable(false)
        .show(ui, |ui| {
            ui.add_space(4.0);
            let new = ui.add_enabled(idle, egui::Button::new("+ 새 재생목록"));
            if new.clicked() {
                app.playlists.create();
            }
            ui.separator();
            egui::ScrollArea::vertical()
                .auto_shrink(false)
                .show(ui, |ui| list(app, ui));
        });
    egui::CentralPanel::default().show(ui, |ui| {
        ui.add_enabled_ui(idle, |ui| details(app, ui));
    });
}

fn save_bar(app: &mut App, ui: &mut egui::Ui) {
    let idle = app.busy.is_none();
    let has_empty_name = app.playlists.has_empty_name();
    ui.horizontal(|ui| {
        let text = match has_empty_name {
            true => "이름이 빈 재생목록이 있습니다",
            false => "아직 아이팟에 저장하지 않은 변경이 있습니다",
        };
        ui.colored_label(theme::WARNING, text);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let save = theme::primary_button("아이팟에 저장");
            if ui.add_enabled(idle && !has_empty_name, save).clicked() {
                app.save_playlists();
            }
            let discard = ui.add_enabled(idle, egui::Button::new("변경 취소"));
            if discard.clicked() {
                app.playlists.discard_changes();
            }
        });
    });
}

fn list(app: &mut App, ui: &mut egui::Ui) {
    let mut selected = app.playlists.selected;
    for draft in app.playlists.drafts() {
        let label = format!("{} ({})", draft.name, draft.songs.len());
        let button = egui::Button::selectable(selected == Some(draft.key), label)
            .truncate()
            .min_size(vec2(ui.available_width(), 0.0));
        if ui.add(button).clicked() {
            selected = Some(draft.key);
        }
    }
    app.playlists.selected = selected;
}

fn details(app: &mut App, ui: &mut egui::Ui) {
    let Connection::Connected(connected) = &app.connection else {
        return;
    };
    let Some(Ok(library)) = &connected.library else {
        return;
    };
    let Some(draft) = app.playlists.selected_mut() else {
        ui.label("재생목록이 없습니다. ‘새 재생목록’을 누르거나, 곡 목록에서 곡을 골라 담으세요.");
        return;
    };
    if !draft.editable {
        ui.heading(&draft.name);
        ui.label(RichText::new("iTunes에서 만든 스마트 재생목록이라 고칠 수 없습니다.").weak());
    }
    let mut delete = false;
    ui.add_enabled_ui(draft.editable, |ui| {
        if draft.editable {
            ui.horizontal(|ui| {
                let label = ui.label("이름");
                let edit = egui::TextEdit::singleline(&mut draft.name)
                    .id_salt(draft.key)
                    .desired_width(320.0);
                ui.add(edit).labelled_by(label.id);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    delete = ui.button("재생목록 삭제").clicked();
                });
            });
        }
        let songs: HashMap<i64, &SongEntry> = library
            .listing
            .songs
            .iter()
            .map(|song| (song.id, song))
            .collect();
        let in_list = draft.songs.iter().filter_map(|id| songs.get(id));
        let seconds = in_list.map(|song| song.duration_ms).sum::<u64>() / 1000;
        let summary = format!(
            "{}곡, {}분. 끌거나 ▲▼를 눌러 순서를 바꿉니다.",
            draft.songs.len(),
            seconds / 60
        );
        ui.label(RichText::new(summary).weak());
        ui.separator();
        if draft.songs.is_empty() {
            ui.label("‘아이팟 곡 목록’에서 곡을 고른 뒤 ‘재생목록에 넣기’를 누르세요.");
        }
        song_rows(draft, &songs, ui);
    });
    if delete {
        let key = draft.key;
        app.playlists.delete(key);
    }
}

fn song_rows(draft: &mut Draft, songs: &HashMap<i64, &SongEntry>, ui: &mut egui::Ui) {
    let mut action = None;
    egui::ScrollArea::vertical()
        .id_salt(("playlist-songs", draft.key))
        .auto_shrink(false)
        .show_rows(ui, ROW_HEIGHT, draft.songs.len(), |ui, rows| {
            for index in rows {
                let size = vec2(ui.available_width(), ROW_HEIGHT);
                let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
                // 단추가 줄보다 위에 놓이도록 줄을 먼저 만든다.
                let row = ui.interact(rect, ui.scope_id().with(index), Sense::click_and_drag());
                let song = songs.get(&draft.songs[index]).copied();
                let count = draft.songs.len();
                let mut inside = ui.new_child(UiBuilder::new().id_salt(index).max_rect(rect));
                song_row(&mut inside, index, count, song, &mut action);
                row.dnd_set_drag_payload(index);
                if let Some(pointer) = ui.input(|input| input.pointer.interact_pos())
                    && row.dnd_hover_payload::<usize>().is_some()
                {
                    let is_below = pointer.y > rect.center().y;
                    let y = if is_below { rect.bottom() } else { rect.top() };
                    let stroke = egui::Stroke::new(2.0, ui.visuals().selection.bg_fill);
                    ui.painter().hline(rect.x_range(), y, stroke);
                    if let Some(from) = row.dnd_release_payload::<usize>() {
                        action = Some(SongAction::Move(*from, index + usize::from(is_below)));
                    }
                }
            }
        });
    match action {
        None => {}
        Some(SongAction::Move(from, to)) => draft.move_song(from, to),
        Some(SongAction::Remove(index)) => {
            draft.songs.remove(index);
        }
    }
}

fn song_row(
    ui: &mut egui::Ui,
    index: usize,
    count: usize,
    song: Option<&SongEntry>,
    action: &mut Option<SongAction>,
) {
    let rect = ui.max_rect();
    let visuals = ui.visuals().clone();
    if index % 2 == 1 {
        ui.painter().rect_filled(rect, 2.0, visuals.faint_bg_color);
    }
    let title = song.map_or("알 수 없는 곡", |song| &song.title);
    let artist = song.and_then(|song| song.artist.as_deref()).unwrap_or("-");
    let text_width = (rect.width() - 170.0).max(80.0);
    let middle = rect.center().y;
    let texts = [
        (
            8.0,
            format!("{}", index + 1),
            visuals.weak_text_color(),
            30.0,
        ),
        (
            44.0,
            title.to_owned(),
            visuals.strong_text_color(),
            text_width * 0.58,
        ),
        (
            52.0 + text_width * 0.6,
            artist.to_owned(),
            visuals.weak_text_color(),
            text_width * 0.38,
        ),
    ];
    for (x, text, color, width) in texts {
        let position = pos2(rect.left() + x, middle);
        theme::clipped_text(ui, position, Align2::LEFT_CENTER, &text, 14.0, color, width);
    }

    let mut button = |slot: f32, text: &str, name: &str, enabled: bool| {
        let center = pos2(rect.right() - 20.0 - slot * 32.0, middle);
        let place = Rect::from_center_size(center, vec2(28.0, 26.0));
        let layout = Layout::centered_and_justified(egui::Direction::TopDown);
        let builder = UiBuilder::new()
            .id_salt(name)
            .max_rect(place)
            .layout(layout);
        let response = ui
            .new_child(builder)
            .add_enabled(enabled, egui::Button::new(text).frame(false));
        response.widget_info(|| {
            let label = format!("{title} {name}");
            egui::WidgetInfo::labeled(egui::accesskit::Role::Button, enabled, label)
        });
        response.clicked()
    };
    if button(2.0, "▲", "위로", index > 0) {
        *action = Some(SongAction::Move(index, index - 1));
    }
    if button(1.0, "▼", "아래로", index + 1 < count) {
        *action = Some(SongAction::Move(index, index + 2));
    }
    if button(0.0, "×", "빼기", true) {
        *action = Some(SongAction::Remove(index));
    }
}
