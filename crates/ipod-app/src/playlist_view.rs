//! "재생목록" 화면.

use std::collections::HashMap;

use eframe::egui::{
    self, Align, Align2, Layout, Rect, RichText, Sense, Ui, UiBuilder, Vec2, WidgetInfo,
    accesskit::Role, pos2, vec2,
};
use ipod_core::{Listing, SongEntry, plural, tr, trf};

use crate::app::{App, Connection};
use crate::backup_view;
use crate::keys;
use crate::library_view::{self, Thumbnails};
use crate::playback::{self, Playback, TrackId};
use crate::playlists::Draft;
use crate::theme::{self, icon};

const ROW_HEIGHT: f32 = 48.0;
const LIST_WIDTH: f32 = 206.0;

/// 곡 하나에 한 일.
enum SongAction {
    Select(usize),
    /// (곡의 자리, 새 자리). `Draft::move_song`의 뜻과 같다.
    Move(usize, usize),
    Remove(usize),
    Play(i64),
}

pub fn show(app: &mut App, ui: &mut Ui) {
    let is_loaded = matches!(&app.connection, Connection::Connected(connected)
        if matches!(connected.library, Some(Ok(_))));
    if !is_loaded {
        let frame = theme::page_frame(ui);
        egui::CentralPanel::default().frame(frame).show(ui, |ui| {
            theme::title(ui, tr!("Playlists", "재생목록"), "");
            theme::empty_state(
                ui,
                icon::DEVICE,
                tr!("No iPod connected", "아이팟이 연결되지 않았습니다"),
                tr!(
                    "Connect an iPod to see its playlists",
                    "아이팟을 연결하면 재생목록이 여기에 나옵니다."
                ),
            );
        });
        return;
    }
    if app.playlists.has_changes() {
        egui::Panel::bottom("playlist-actions")
            .frame(theme::bar_frame(ui))
            .show(ui, |ui| save_bar(app, ui));
    }
    let idle = app.busy.is_none() && !app.playlists.is_outdated();
    egui::Panel::left("playlists")
        .exact_size(LIST_WIDTH)
        .resizable(false)
        .frame(theme::page_frame(ui).inner_margin(egui::Margin::symmetric(12, 18)))
        .show(ui, |ui| {
            theme::title(ui, tr!("Playlists", "재생목록"), "");
            ui.add_enabled_ui(idle, |ui| {
                let new = theme::button(ui, icon::ADD, tr!("New playlist", "새 재생목록"));
                if new.clicked() {
                    app.playlists.create();
                }
            });
            ui.add_space(4.0);
            egui::ScrollArea::vertical()
                .auto_shrink(false)
                .show(ui, |ui| list(app, ui));
        });
    egui::CentralPanel::default()
        .frame(theme::page_frame(ui))
        .show(ui, |ui| {
            ui.add_enabled_ui(idle, |ui| details(app, idle, ui));
        });
}

fn save_bar(app: &mut App, ui: &mut Ui) {
    let idle = app.busy.is_none();
    let has_empty_name = app.playlists.has_empty_name();
    ui.horizontal(|ui| {
        let text = match has_empty_name {
            true => tr!("A playlist has no name", "이름이 빈 재생목록이 있습니다"),
            false => tr!(
                "These changes are not on your iPod yet",
                "아직 아이팟에 저장하지 않은 변경이 있습니다"
            ),
        };
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let save = theme::primary_button(tr!("Save to iPod", "아이팟에 저장"));
            if ui.add_enabled(idle && !has_empty_name, save).clicked() {
                app.save_playlists();
            }
            let discard = egui::Button::new(tr!("Discard changes", "변경 취소"));
            if ui.add_enabled(idle, discard).clicked() {
                app.playlists.discard_changes();
            }
            backup_view::bar_choice(app, ui);
            theme::bar_note(ui, text);
        });
    });
}

fn list(app: &mut App, ui: &mut Ui) {
    ui.spacing_mut().item_spacing.y = 3.0;
    let mut selected = app.playlists.selected;
    for draft in app.playlists.drafts() {
        let is_selected = selected == Some(draft.key);
        let count = draft.songs.len();
        let item = theme::navigation_item(ui, icon::PLAYLIST, &draft.name, count, is_selected);
        if item.clicked() {
            selected = Some(draft.key);
        }
    }
    if selected != app.playlists.selected {
        app.playlists.selected = selected;
        app.playlists.selected_song = None;
    }
}

fn details(app: &mut App, idle: bool, ui: &mut Ui) {
    let step = app.list_step(ui.ctx()).filter(|_| idle);
    let delete_pressed = idle && app.delete_pressed(ui.ctx());
    let Connection::Connected(connected) = &app.connection else {
        return;
    };
    let Some(Ok(library)) = &connected.library else {
        return;
    };
    let mut selected = app.playlists.selected_song;
    let Some(draft) = app.playlists.selected_mut() else {
        theme::empty_state(
            ui,
            icon::PLAYLIST,
            tr!("No playlists yet", "재생목록이 없습니다"),
            tr!(
                "Create one here, or select songs on your iPod and add them to a playlist",
                "‘새 재생목록’을 누르거나, 곡 목록에서 곡을 골라 담으세요."
            ),
        );
        return;
    };
    let mut delete = false;
    let mut played = None;
    let editable = draft.editable;
    if editable {
        ui.horizontal(|ui| {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                delete = theme::button(ui, icon::DELETE, tr!("Delete playlist", "재생목록 삭제"))
                    .clicked();
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    let label = ui.label(RichText::new(tr!("Name", "이름")).weak());
                    let edit = egui::TextEdit::singleline(&mut draft.name)
                        .id_salt(draft.key)
                        .margin(vec2(9.0, 6.0))
                        .desired_width(ui.available_width().min(320.0));
                    ui.add(edit).labelled_by(label.id);
                });
            });
        });
    } else {
        let description = tr!(
            "This smart playlist was made in iTunes and can't be changed here",
            "iTunes에서 만든 스마트 재생목록이라 고칠 수 없습니다."
        );
        theme::title(ui, &draft.name, description);
    }
    let songs: HashMap<i64, &SongEntry> = library
        .listing
        .songs
        .iter()
        .map(|song| (song.id, song))
        .collect();
    let in_list = draft.songs.iter().filter_map(|id| songs.get(id));
    let minutes = in_list.map(|song| song.duration_ms).sum::<u64>() / 60_000;
    let count = draft.songs.len();
    let total = plural(count, "song");
    let mut summary = trf!("{total}, {minutes} min", "{count}곡, {minutes}분");
    if editable && count > 1 {
        summary.push_str(tr!(
            ". Drag songs to reorder them.",
            ". 끌어서 순서를 바꿀 수 있습니다."
        ));
    }
    ui.label(RichText::new(summary).weak());
    if draft.songs.is_empty() {
        theme::empty_state(
            ui,
            icon::MUSIC,
            tr!("This playlist is empty", "아직 담은 곡이 없습니다"),
            tr!(
                "Select songs in “Songs on iPod” and click “Add to playlist”",
                "‘아이팟 곡 목록’에서 곡을 고른 뒤 ‘재생목록에 넣기’를 누르세요."
            ),
        );
    }

    let page = (ui.available_height() / (ROW_HEIGHT + 2.0)) as usize;
    let moved = step.and_then(|step| step.target(selected, count, page.max(2) - 1));
    selected = moved.or(selected.filter(|&index| index < count));
    let mut rows = Rows {
        listing: &library.listing,
        songs: &songs,
        thumbnails: &mut app.thumbnails,
        playback: &app.playback,
        selected,
        editable,
    };
    let mut action = rows.show(draft, moved, ui);
    if editable
        && delete_pressed
        && let Some(index) = selected
    {
        action = Some(SongAction::Remove(index));
    }
    match action {
        None => {}
        Some(SongAction::Select(index)) => selected = Some(index),
        Some(SongAction::Move(from, to)) => {
            draft.move_song(from, to);
            selected = Some(if to > from { to - 1 } else { to });
        }
        Some(SongAction::Remove(index)) => {
            draft.songs.remove(index);
            let last = draft.songs.len().checked_sub(1);
            selected = last.map(|last| index.min(last));
        }
        Some(SongAction::Play(song)) => played = Some(song),
    }
    let key = draft.key;
    app.playlists.selected_song = selected;
    if delete {
        app.playlists.delete(key);
        app.playlists.selected_song = None;
    }
    if let Some(song) = played {
        library_view::play(app, ui.ctx(), song);
    }
}

struct Rows<'a> {
    listing: &'a Listing,
    songs: &'a HashMap<i64, &'a SongEntry>,
    thumbnails: &'a mut Thumbnails,
    playback: &'a Playback,
    selected: Option<usize>,
    editable: bool,
}

impl Rows<'_> {
    /// `moved`는 키보드로 옮겨 간 줄이다.
    fn show(&mut self, draft: &Draft, moved: Option<usize>, ui: &mut Ui) -> Option<SongAction> {
        ui.spacing_mut().item_spacing.y = 2.0;
        let mut action = None;
        egui::ScrollArea::vertical()
            .id_salt(("playlist-songs", draft.key))
            .auto_shrink(false)
            .show_rows(ui, ROW_HEIGHT, draft.songs.len(), |ui, rows| {
                if let Some(row) = moved {
                    keys::scroll_to_row(ui, row, rows.start, ROW_HEIGHT);
                }
                for index in rows {
                    let size = vec2(ui.available_width(), ROW_HEIGHT);
                    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
                    let sense = match self.editable {
                        true => Sense::click_and_drag(),
                        false => Sense::click(),
                    };
                    // 단추가 줄보다 위에 놓이도록 줄을 먼저 만든다.
                    let row = ui.interact(rect, ui.scope_id().with(index), sense);
                    let song = draft.songs[index];
                    let title = self.songs.get(&song).map_or("", |song| &song.title);
                    let is_selected = self.selected == Some(index);
                    row.widget_info(|| {
                        WidgetInfo::selected(Role::ListItem, true, is_selected, title)
                    });
                    if row.clicked() {
                        action = Some(SongAction::Select(index));
                    }
                    if row.double_clicked() {
                        action = Some(SongAction::Play(song));
                    }
                    let mut inside = ui.new_child(UiBuilder::new().id_salt(index).max_rect(rect));
                    self.row(&mut inside, index, draft.songs.len(), song, &mut action);
                    if !self.editable {
                        continue;
                    }
                    row.dnd_set_drag_payload(index);
                    if let Some(pointer) = ui.input(|input| input.pointer.interact_pos())
                        && row.dnd_hover_payload::<usize>().is_some()
                    {
                        let is_below = pointer.y > rect.center().y;
                        let y = if is_below { rect.bottom() } else { rect.top() };
                        let stroke = egui::Stroke::new(2.0, theme::palette(ui).accent);
                        ui.painter().hline(rect.x_range(), y, stroke);
                        if let Some(from) = row.dnd_release_payload::<usize>() {
                            action = Some(SongAction::Move(*from, index + usize::from(is_below)));
                        }
                    }
                }
            });
        action
    }

    fn row(
        &mut self,
        ui: &mut Ui,
        index: usize,
        count: usize,
        id: i64,
        action: &mut Option<SongAction>,
    ) {
        let rect = ui.max_rect();
        let hovered = ui.rect_contains_pointer(rect);
        let colors = theme::palette(ui);
        let is_selected = self.selected == Some(index);
        if is_selected {
            ui.painter().rect_filled(rect, 10.0, colors.selected);
        } else if hovered {
            ui.painter().rect_filled(rect, 10.0, colors.raised);
        }
        let song = self.songs.get(&id).copied();
        let unknown = tr!("Unknown song", "알 수 없는 곡");
        let title = song.map_or(unknown, |song| &song.title);
        let artist = song.and_then(|song| song.artist.as_deref()).unwrap_or("-");
        let middle = rect.center().y;

        let number = pos2(rect.left() + 24.0, middle);
        let center = Align2::CENTER_CENTER;
        let text = (index + 1).to_string();
        theme::text(ui, number, center, &text, 12.5, colors.weak, 34.0);
        let cover = Rect::from_center_size(pos2(rect.left() + 64.0, middle), Vec2::splat(36.0));
        let thumbnail = self.listing.thumbnails.get(&id);
        let texture = thumbnail.map(|image| self.thumbnails.texture(ui.ctx(), image));
        theme::paint_cover(ui, cover, texture, icon::MUSIC);
        let state = self.playback.state_of(TrackId::Ipod(id));
        if playback::cover_button(ui, cover, "play", title, state, hovered) {
            *action = Some(SongAction::Play(id));
        }
        let left = cover.right() + 12.0;
        let buttons = if self.editable { 104.0 } else { 12.0 };
        let width = (rect.right() - buttons - left).max(60.0);
        let (title_at, artist_at) = (pos2(left, rect.top() + 6.0), pos2(left, rect.top() + 26.0));
        let top = Align2::LEFT_TOP;
        theme::strong_text(ui, title_at, top, title, 14.0, colors.text, width);
        theme::text(ui, artist_at, top, artist, 12.5, colors.weak, width);
        if !self.editable {
            return;
        }

        let mut button = |slot: f32, glyph: &str, name: String, enabled: bool| {
            let center = pos2(rect.right() - 22.0 - slot * 32.0, middle);
            let place = Rect::from_center_size(center, Vec2::splat(30.0));
            let builder = UiBuilder::new().id_salt(glyph).max_rect(place);
            ui.new_child(builder)
                .add_enabled_ui(enabled, |ui| theme::icon_button(ui, glyph, &name))
                .inner
                .clicked()
        };
        let name = trf!("Move {title} up", "{title} 위로");
        if button(2.0, icon::UP, name, index > 0) {
            *action = Some(SongAction::Move(index, index - 1));
        }
        let name = trf!("Move {title} down", "{title} 아래로");
        if button(1.0, icon::DOWN, name, index + 1 < count) {
            *action = Some(SongAction::Move(index, index + 2));
        }
        let name = trf!("Remove {title}", "{title} 빼기");
        if button(0.0, icon::CLOSE, name, true) {
            *action = Some(SongAction::Remove(index));
        }
    }
}
