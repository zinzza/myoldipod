//! "아이팟 곡 목록" 화면: 곡을 골라 듣고, 사진을 넣고, 재생목록에 담고, 지운다.

use std::collections::HashMap;
use std::time::Duration;

use eframe::egui::{
    self, Align, Align2, Layout, Rect, RichText, Sense, TextureHandle, Ui, UiBuilder, Vec2,
    WidgetInfo, accesskit::Role, pos2, vec2,
};
use ipod_core::{Listing, SongEntry, Thumbnail, plural, tr, trf};

use crate::app::{self, App, Connection, CoverTarget, FileDialog};
use crate::backup_view;
use crate::covers::search_name;
use crate::keys;
use crate::playback::{self, Playback, Track, TrackId};
use crate::selection::{Selection, SortBy};
use crate::tag_view::TagEditor;
use crate::theme::{self, icon};

const HEADER_HEIGHT: f32 = 28.0;
const ROW_HEIGHT: f32 = 48.0;
const THUMBNAIL: f32 = 38.0;
/// 지우기 전에 이름을 보여 줄 곡 수.
const NAMED_SONGS: usize = 6;

/// 화면에 한 번이라도 나온 앨범 사진. 열쇠는 기기의 사진 번호다.
#[derive(Default)]
pub struct Thumbnails(HashMap<u32, TextureHandle>);

impl Thumbnails {
    pub fn texture(&mut self, ctx: &egui::Context, thumbnail: &Thumbnail) -> &TextureHandle {
        self.0.entry(thumbnail.image).or_insert_with(|| {
            let size = [thumbnail.side as usize; 2];
            let image = egui::ColorImage::from_rgb(size, &thumbnail.rgb);
            ctx.load_texture("thumbnail", image, egui::TextureOptions::LINEAR)
        })
    }
}

/// 고른 곡들로 할 일.
enum Action {
    SelectShown,
    SelectAlbums,
    FindCover,
    PickCover,
    /// `None`이면 새 재생목록을 만든다.
    AddToPlaylist(Option<u64>),
    Edit,
    Export,
    Remove,
    ReadEmbeddedCovers,
    LevelVolumes,
}

pub fn show(app: &mut App, ui: &mut Ui) {
    if app.selection.cover_count() > 0 && app.connected().is_some() {
        egui::Panel::bottom("cover-actions")
            .frame(theme::bar_frame(ui))
            .show(ui, |ui| cover_bar(app, ui));
    }
    egui::CentralPanel::default()
        .frame(theme::page_frame(ui))
        .show(ui, |ui| page(app, ui));
}

fn page(app: &mut App, ui: &mut Ui) {
    let title = tr!("Songs on iPod", "아이팟 곡 목록");
    let step = app.list_step(ui.ctx());
    let select_all = app.select_all_pressed(ui.ctx());
    let listing = match &app.connection {
        Connection::Connected(connected) => match &connected.library {
            Some(Ok(library)) => &library.listing,
            Some(Err(error)) => {
                theme::title(ui, title, "");
                ui.colored_label(ui.visuals().error_fg_color, error);
                return;
            }
            None => {
                theme::title(ui, title, "");
                ui.spinner();
                return;
            }
        },
        _ => {
            theme::title(ui, title, "");
            theme::empty_state(
                ui,
                icon::DEVICE,
                tr!("No iPod connected", "아이팟이 연결되지 않았습니다"),
                tr!(
                    "Connect an iPod to see the songs on it",
                    "아이팟을 연결하면 들어 있는 곡이 여기에 나옵니다."
                ),
            );
            return;
        }
    };
    ui.horizontal(|ui| {
        theme::title(ui, title, "");
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            filters(&mut app.selection, ui);
        });
    });
    counts(&app.selection, listing, ui);
    let playlists: Vec<(u64, String)> = app
        .playlists
        .drafts()
        .iter()
        .filter(|draft| draft.editable)
        .map(|draft| (draft.key, draft.name.clone()))
        .collect();
    let idle = app.busy.is_none();
    if select_all {
        let shown = app.selection.shown(listing);
        app.selection.select(shown.iter().map(|song| song.id));
    }
    let action = ui
        .add_enabled_ui(idle, |ui| actions(&app.selection, listing, &playlists, ui))
        .inner;
    warnings(listing, ui);
    let mut table = Table {
        selection: &mut app.selection,
        thumbnails: &mut app.thumbnails,
        playback: &app.playback,
        listing,
    };
    let played = table.show(step, ui);
    if let Some(action) = action {
        run(app, action);
    }
    if let Some(song) = played {
        play(app, ui.ctx(), song);
    }
}

/// 아이팟에 있는 곡을 들어 본다. 음악 파일은 읽기만 한다.
pub fn play(app: &mut App, ctx: &egui::Context, id: i64) {
    if let Some(track) = track(app, ctx, id) {
        app.play(track);
    }
}

/// 재생할 곡의 정보. 아이팟에 없으면 `None`.
pub fn track(app: &mut App, ctx: &egui::Context, id: i64) -> Option<Track> {
    let connected = app.connected()?;
    let Some(Ok(library)) = &connected.library else {
        return None;
    };
    let song = library.listing.songs.iter().find(|song| song.id == id)?;
    let thumbnail = library.listing.thumbnails.get(&id).cloned();
    let mut track = Track {
        id: TrackId::Ipod(id),
        title: song.title.clone(),
        artist: song.artist.clone().unwrap_or_default(),
        duration: Duration::from_millis(song.duration_ms),
        cover: None,
        path: connected.device.music_dir().join(&song.location),
    };
    track.cover = match app.selection.cover(id) {
        Some(art) => Some(art.texture.clone()),
        None => thumbnail.map(|image| app.thumbnails.texture(ctx, &image).clone()),
    };
    Some(track)
}

fn cover_bar(app: &mut App, ui: &mut Ui) {
    let count = app.selection.cover_count();
    let covers = plural(count, "cover");
    ui.horizontal(|ui| {
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.add_enabled_ui(app.busy.is_none(), |ui| {
                let text = trf!("Write {covers} to iPod", "{count}곡의 사진을 아이팟에 쓰기");
                if ui.add(theme::primary_button(&text)).clicked() {
                    app.write_covers();
                }
                if ui.button(tr!("Discard", "고른 사진 취소")).clicked() {
                    app.selection.clear_covers();
                }
            });
            backup_view::bar_choice(app, ui);
            let text = trf!(
                "{covers} not on your iPod yet",
                "아직 아이팟에 쓰지 않은 사진 {count}곡"
            );
            theme::bar_note(ui, &text);
        });
    });
}

fn summary(listing: &Listing) -> String {
    let songs = &listing.songs;
    let count = songs.len();
    let size = songs.iter().map(|song| song.file_size).sum::<u64>() as f64 / 1e9;
    let without_art = songs.iter().filter(|song| !song.has_artwork).count();
    let total = plural(count, "song");
    trf!(
        "{total}, {size:.1} GB, {without_art} without a cover",
        "모두 {count}곡, {size:.1}GB. 사진 없는 곡 {without_art}곡"
    )
}

/// 아이팟에 있는 곡, 보이는 곡, 고른 곡의 수.
fn counts(selection: &Selection, listing: &Listing, ui: &mut Ui) {
    ui.horizontal(|ui| {
        ui.set_height(18.0);
        ui.label(RichText::new(summary(listing)).weak());
        let shown = listing.songs.iter().filter(|song| selection.shows(song));
        let shown = shown.count();
        if shown < listing.songs.len() {
            ui.label(RichText::new("·").weak());
            ui.label(trf!("{shown} shown", "{shown}곡 보임"));
        }
        let count = selection.len();
        if count > 0 {
            ui.label(RichText::new("·").weak());
            let text = trf!("{count} selected", "{count}곡 고름");
            ui.label(theme::strong(text).color(theme::palette(ui).accent));
        }
    });
}

/// 오른쪽부터 놓는다.
fn filters(selection: &mut Selection, ui: &mut Ui) {
    let edit = egui::TextEdit::singleline(&mut selection.filter)
        .hint_text(tr!("Title, artist or album", "제목, 아티스트, 앨범"))
        .margin(vec2(9.0, 6.0))
        .desired_width(200.0);
    let edit = ui.add(edit);
    let label = tr!("Search", "찾기");
    ui.ctx()
        .accesskit_node_builder(edit.id, |node| node.set_label(label));
    let icon = RichText::new(icon::SEARCH).font(theme::icon_font(14.0));
    ui.label(icon.weak());
    ui.add_space(6.0);
    ui.checkbox(
        &mut selection.only_without_art,
        tr!("Missing covers", "사진 없는 곡만"),
    );
}

fn actions(
    selection: &Selection,
    listing: &Listing,
    playlists: &[(u64, String)],
    ui: &mut Ui,
) -> Option<Action> {
    let mut action = None;
    let any = selection.len() > 0;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        let mut press = |clicked: bool, pressed: Action| {
            if clicked {
                action = Some(pressed);
            }
        };
        // 고른 곡에 하는 일. 고른 곡이 없으면 누를 수 없는 까닭을 알린다.
        let selected = |ui: &mut Ui, icon: &str, name: &str, description: &str| {
            let hint = tr!("Select songs first", "먼저 곡을 고르세요");
            theme::tool_button(ui, icon, name, description, (!any).then_some(hint))
        };
        let all = theme::tool_button(
            ui,
            icon::SELECT_ALL,
            tr!("Select all", "모두 고르기"),
            tr!(
                "Selects every song shown, or clears the selection if they are all selected",
                "보이는 곡을 모두 고릅니다. 이미 모두 골랐으면 해제합니다"
            ),
            None,
        );
        press(all.clicked(), Action::SelectShown);
        let album = selected(
            ui,
            icon::ALBUM,
            tr!("Select album", "같은 앨범 고르기"),
            tr!(
                "Selects every song on the same album",
                "고른 곡과 같은 앨범의 곡을 모두 고릅니다"
            ),
        );
        press(album.clicked(), Action::SelectAlbums);
        theme::tool_gap(ui);
        let find = selected(
            ui,
            icon::PICTURE_SEARCH,
            tr!("Find cover", "표지 검색"),
            tr!(
                "Searches the internet for a cover for the selected songs",
                "고른 곡에 넣을 앨범 사진을 인터넷에서 찾습니다"
            ),
        );
        press(find.clicked(), Action::FindCover);
        let file = selected(
            ui,
            icon::PICTURE,
            tr!("Cover file…", "사진 파일…"),
            tr!(
                "Uses a picture file on this PC as the cover of the selected songs",
                "PC에 있는 그림 파일을 고른 곡의 앨범 사진으로 씁니다"
            ),
        );
        press(file.clicked(), Action::PickCover);
        theme::tool_gap(ui);
        let menu = selected(
            ui,
            icon::ADD_TO_PLAYLIST,
            tr!("Add to playlist", "재생목록에 넣기"),
            tr!(
                "Adds the selected songs to a playlist",
                "고른 곡을 재생목록에 넣습니다"
            ),
        );
        egui::Popup::menu(&menu).show(|ui| {
            for (key, name) in playlists {
                press(
                    ui.button(name).clicked(),
                    Action::AddToPlaylist(Some(*key)),
                );
            }
            if !playlists.is_empty() {
                ui.separator();
            }
            let new = tr!("To a new playlist", "새 재생목록에 넣기");
            press(ui.button(new).clicked(), Action::AddToPlaylist(None));
        });
        let edit = selected(
            ui,
            icon::EDIT,
            tr!("Edit info…", "정보 고치기…"),
            tr!(
                "Changes the title, artist, album and other details the iPod shows",
                "아이팟에 보이는 제목, 아티스트, 앨범 같은 정보를 고칩니다"
            ),
        );
        press(edit.clicked(), Action::Edit);
        let export = selected(
            ui,
            icon::EXPORT,
            tr!("Copy to PC…", "PC에 저장…"),
            tr!(
                "Copies the music files to a folder on this PC",
                "고른 곡의 음악 파일을 PC의 폴더에 저장합니다"
            ),
        );
        press(export.clicked(), Action::Export);
        let delete = selected(
            ui,
            icon::DELETE,
            tr!("Delete…", "삭제…"),
            tr!(
                "Deletes the selected songs from the iPod after asking you",
                "고른 곡을 아이팟에서 지웁니다. 지우기 전에 한 번 더 묻습니다"
            ),
        );
        press(delete.clicked(), Action::Remove);
        // 고른 곡과 상관없이 아이팟 전체에 하는 일. 할 것이 있을 때만 나온다.
        let without_art = listing.songs.iter().any(|song| !song.has_artwork);
        let without_volume = listing.songs.iter().any(app::needs_volume);
        if without_art || without_volume {
            theme::tool_gap(ui);
        }
        if without_art {
            let find = theme::tool_button(
                ui,
                icon::MEDIA_FILE,
                tr!("Covers inside files", "파일 안의 사진 찾기"),
                tr!(
                    "Reads the music files of songs without a cover from the iPod and looks for a picture inside",
                    "사진이 없는 곡의 음악 파일을 아이팟에서 읽어, 안에 들어 있는 사진을 찾습니다"
                ),
                None,
            );
            press(find.clicked(), Action::ReadEmbeddedCovers);
        }
        if without_volume {
            let level = theme::tool_button(
                ui,
                icon::LEVEL,
                tr!("Level volume", "음량 맞추기"),
                tr!(
                    "Measures how loud each song is, so that the iPod's Sound Check can play them all at a similar volume. The music files stay as they are",
                    "곡마다 소리 크기를 재어, 아이팟의 ‘음량 자동 조절’이 모든 곡을 비슷한 크기로 들려주게 합니다. 음악 파일은 그대로입니다"
                ),
                None,
            );
            press(level.clicked(), Action::LevelVolumes);
        }
    });
    action
}

fn warnings(listing: &Listing, ui: &mut Ui) {
    let missing = listing.songs.iter().filter(|song| !song.file_exists);
    let missing = missing.count();
    let unlisted = listing.unlisted_files.len();
    let color = theme::palette(ui).warning;
    if missing > 0 {
        let songs = plural(missing, "song");
        let text = trf!(
            "{songs} can't play because the music file is missing",
            "음악 파일이 없어 재생되지 않는 곡이 {missing}곡 있습니다."
        );
        ui.colored_label(color, text);
    }
    if unlisted > 0 {
        let files = plural(unlisted, "music file");
        let text = trf!(
            "{files} not in the song list, so the iPod doesn't show them",
            "곡 목록에 없어 아이팟에 보이지 않는 음악 파일이 {unlisted}개 있습니다."
        );
        ui.colored_label(color, text);
    }
}

/// 표의 열이 놓이는 가로 자리. 창의 너비에 맞춰 나눈다.
#[derive(Clone, Copy)]
struct Columns {
    checkbox: f32,
    cover: f32,
    title: (f32, f32),
    artist: (f32, f32),
    album: (f32, f32),
    /// 오른쪽 끝.
    time: f32,
}

impl Columns {
    fn new(rect: Rect) -> Self {
        const GAP: f32 = 14.0;
        let checkbox = rect.left() + 20.0;
        let cover = checkbox + 36.0;
        let left = cover + THUMBNAIL / 2.0 + 12.0;
        let time = rect.right() - 12.0;
        let width = (time - 44.0 - left).max(120.0);
        let column = |from: f32, to: f32| (left + width * from, width * (to - from) - GAP);
        Self {
            checkbox,
            cover,
            title: column(0.0, 0.42),
            artist: column(0.42, 0.68),
            album: column(0.68, 1.0),
            time,
        }
    }
}

struct Table<'a> {
    selection: &'a mut Selection,
    thumbnails: &'a mut Thumbnails,
    playback: &'a Playback,
    listing: &'a Listing,
}

/// 줄에서 한 일.
#[derive(Default)]
struct RowChanges {
    toggled: Option<i64>,
    clicked: Option<i64>,
    played: Option<i64>,
}

impl Table<'_> {
    /// 듣기로 한 곡을 돌려준다.
    fn show(&mut self, step: Option<keys::Step>, ui: &mut Ui) -> Option<i64> {
        ui.spacing_mut().item_spacing.y = 2.0;
        self.header(ui);
        let listing = self.listing;
        let shown = self.selection.shown(listing);
        let order: Vec<i64> = shown.iter().map(|song| song.id).collect();
        let page = (ui.available_height() / (ROW_HEIGHT + 2.0)) as usize;
        let moved = step.and_then(|step| {
            let current = self.selection.cursor();
            let current = order.iter().position(|&id| Some(id) == current);
            let row = step.target(current, order.len(), page.max(2) - 1)?;
            self.selection.move_to(order[row], step.extend, &order);
            Some(row)
        });
        if order.is_empty() {
            let text = match listing.songs.is_empty() {
                true => tr!(
                    "There are no songs on this iPod yet",
                    "아이팟에 곡이 없습니다"
                ),
                false => tr!("No songs match", "조건에 맞는 곡이 없습니다"),
            };
            theme::empty_state(ui, icon::MUSIC, text, "");
        }

        let mut changes = RowChanges::default();
        egui::ScrollArea::vertical().auto_shrink(false).show_rows(
            ui,
            ROW_HEIGHT,
            shown.len(),
            |ui, rows| {
                if let Some(row) = moved {
                    keys::scroll_to_row(ui, row, rows.start, ROW_HEIGHT);
                }
                for song in &shown[rows] {
                    self.row(ui, song, &mut changes);
                }
            },
        );
        if let Some(song) = changes.toggled {
            self.selection.toggle(song);
        } else if let Some(song) = changes.clicked {
            let modifiers = ui.input(|input| input.modifiers);
            self.selection.click(song, modifiers, &order);
        }
        changes.played
    }

    fn header(&mut self, ui: &mut Ui) {
        let size = vec2(ui.available_width(), HEADER_HEIGHT);
        let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
        let columns = Columns::new(rect);
        for (by, title, (left, width)) in [
            (SortBy::Title, tr!("Title", "제목"), columns.title),
            (SortBy::Artist, tr!("Artist", "아티스트"), columns.artist),
            (SortBy::Album, tr!("Album", "앨범"), columns.album),
        ] {
            let place = Rect::from_min_size(pos2(left, rect.top()), vec2(width, HEADER_HEIGHT));
            self.sort_header(ui, place, by, title);
        }
        let colors = theme::palette(ui);
        let time = pos2(columns.time, rect.center().y);
        let align = Align2::RIGHT_CENTER;
        let text = tr!("Time", "시간");
        theme::text(ui, time, align, text, 12.5, colors.weak, 60.0);
        let line = egui::Stroke::new(1.0, colors.line);
        ui.painter().hline(rect.x_range(), rect.bottom(), line);
    }

    /// 누르면 그 순서로 정렬하는 머리글.
    fn sort_header(&mut self, ui: &mut Ui, rect: Rect, by: SortBy, title: &str) {
        let is_current = self.selection.sort_by == by;
        let text = match (is_current, self.selection.descending) {
            (false, _) => title.to_owned(),
            (true, false) => format!("{title} ▲"),
            (true, true) => format!("{title} ▼"),
        };
        let id = ui.scope_id().with(("sort", by as u8));
        let response = ui.interact(rect, id, Sense::click());
        response.widget_info(|| WidgetInfo::labeled(Role::Button, true, &text));
        let colors = theme::palette(ui);
        let color = match (is_current, response.hovered() || response.has_focus()) {
            (true, _) => colors.accent,
            (false, true) => colors.text,
            (false, false) => colors.weak,
        };
        let (position, align) = (rect.left_center(), Align2::LEFT_CENTER);
        theme::strong_text(ui, position, align, &text, 12.5, color, rect.width());
        if response.clicked() {
            self.selection.sort(by);
        }
        response
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text(trf!(
                "Sort by {title}. Click again to reverse",
                "{title} 순으로 정렬. 다시 누르면 거꾸로"
            ));
    }

    fn row(&mut self, ui: &mut Ui, song: &SongEntry, changes: &mut RowChanges) {
        let size = vec2(ui.available_width(), ROW_HEIGHT);
        let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
        let mut is_selected = self.selection.contains(song.id);
        // 단추가 줄보다 위에 놓이도록 줄을 먼저 만든다.
        let row = ui.interact(rect, ui.scope_id().with(("row", song.id)), Sense::click());
        row.widget_info(|| WidgetInfo::selected(Role::ListItem, true, is_selected, &song.title));
        let artist = song.artist.as_deref().unwrap_or("-");
        let album = song.album.as_deref().unwrap_or("-");
        ui.ctx().accesskit_node_builder(row.id, |node| {
            node.set_description(format!("{artist}, {album}"));
        });
        if row.clicked() {
            changes.clicked = Some(song.id);
        }
        if row.double_clicked() {
            changes.played = Some(song.id);
        }

        let hovered = ui.rect_contains_pointer(rect);
        let colors = theme::palette(ui);
        if is_selected {
            ui.painter().rect_filled(rect, 9.0, colors.selected);
        } else if hovered {
            ui.painter().rect_filled(rect, 9.0, colors.raised);
        }
        if row.has_focus() || self.selection.cursor() == Some(song.id) && self.selection.len() > 1 {
            let stroke = egui::Stroke::new(1.0, colors.accent);
            let inside = egui::StrokeKind::Inside;
            ui.painter().rect_stroke(rect, 9.0, stroke, inside);
        }

        let columns = Columns::new(rect);
        let middle = rect.center().y;
        let place = Rect::from_center_size(pos2(columns.checkbox, middle), vec2(20.0, 30.0));
        let builder = UiBuilder::new().id_salt(("check", song.id)).max_rect(place);
        let checkbox = ui
            .new_child(builder.layout(Layout::left_to_right(Align::Center)))
            .checkbox(&mut is_selected, "");
        checkbox.widget_info(|| {
            let title = &song.title;
            let label = trf!("Select {title}", "{title} 고르기");
            WidgetInfo::selected(Role::CheckBox, true, is_selected, label)
        });
        if checkbox.changed() {
            changes.toggled = Some(song.id);
        }
        self.cover(ui, song, pos2(columns.cover, middle), hovered, changes);

        let left = Align2::LEFT_CENTER;
        let color = match song.file_exists {
            true => colors.text,
            false => colors.warning,
        };
        let (x, width) = columns.title;
        theme::strong_text(ui, pos2(x, middle), left, &song.title, 14.0, color, width);
        for ((x, width), text) in [(columns.artist, artist), (columns.album, album)] {
            theme::text(ui, pos2(x, middle), left, text, 13.5, colors.weak, width);
        }
        let seconds = song.duration_ms / 1000;
        let time = format!("{}:{:02}", seconds / 60, seconds % 60);
        let position = pos2(columns.time, middle);
        let right = Align2::RIGHT_CENTER;
        theme::text(ui, position, right, &time, 13.0, colors.weak, 60.0);
    }

    /// 곡의 앨범 사진과 재생 단추. 아직 아이팟에 쓰지 않은 사진에는 테두리를 두른다.
    fn cover(
        &mut self,
        ui: &mut Ui,
        song: &SongEntry,
        center: egui::Pos2,
        hovered: bool,
        changes: &mut RowChanges,
    ) {
        let rect = Rect::from_center_size(center, Vec2::splat(THUMBNAIL));
        let title = &song.title;
        let new = self.selection.cover(song.id);
        let thumbnail = self.listing.thumbnails.get(&song.id);
        let texture = match (new, thumbnail) {
            (Some(art), _) => Some(&art.texture),
            (None, Some(image)) => Some(self.thumbnails.texture(ui.ctx(), image)),
            (None, None) => None,
        };
        // 사진이 있다고 적혀 있는데 읽지 못한 곡은 경고 그림으로 구별한다.
        let mark = match song.has_artwork {
            true => icon::WARNING,
            false => icon::MUSIC,
        };
        theme::paint_cover(ui, rect, texture, mark);
        if texture.is_some() {
            let label = match new {
                Some(_) => trf!("New cover of {title}", "{title} 새 사진"),
                None => trf!("Cover of {title}", "{title} 사진"),
            };
            let id = ui.scope_id().with(("cover", song.id));
            ui.interact(rect, id, Sense::hover())
                .widget_info(|| WidgetInfo::labeled(Role::Image, true, &label));
        }
        if new.is_some() {
            let stroke = egui::Stroke::new(2.0, theme::palette(ui).warning);
            let outside = egui::StrokeKind::Outside;
            ui.painter().rect_stroke(rect, 5.0, stroke, outside);
        }
        if song.file_exists {
            let state = self.playback.state_of(TrackId::Ipod(song.id));
            if playback::cover_button(ui, rect, ("play", song.id), title, state, hovered) {
                changes.played = Some(song.id);
            }
        }
    }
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
            let ordered = app.selection.sorted(&library.listing);
            let ordered = ordered.into_iter().map(|song| song.id);
            let ordered: Vec<i64> = ordered.filter(|&id| app.selection.contains(id)).collect();
            app.add_to_playlist(key, &ordered);
        }
        Action::Edit => {
            let is_selected = |song: &&SongEntry| app.selection.contains(song.id);
            let selected: Vec<&SongEntry> = songs.iter().filter(is_selected).collect();
            app.tag_editor = TagEditor::new(&selected);
        }
        Action::Export => app.open_dialog(FileDialog::Export(selected)),
        Action::Remove => app.confirm_remove = true,
        Action::ReadEmbeddedCovers => app.read_embedded_covers(),
        Action::LevelVolumes => app.level_volumes(),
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
    let mut keep = app.keeps_backup();
    let modal = theme::modal(ctx, "confirm-remove").show(ctx, |ui| {
        ui.set_width(430.0);
        let count = songs.len();
        let total = plural(count, "song");
        ui.heading(trf!(
            "Delete {total} from iPod?",
            "아이팟에서 {count}곡을 지울까요?"
        ));
        theme::card_frame(ui).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 4.0;
            for song in songs.iter().take(NAMED_SONGS) {
                let unknown = tr!("No artist", "아티스트 없음");
                let artist = song.artist.as_deref().unwrap_or(unknown);
                let text = format!("{} - {artist}", song.title);
                ui.add(egui::Label::new(text).truncate());
            }
            if songs.len() > NAMED_SONGS {
                let rest = songs.len() - NAMED_SONGS;
                ui.label(RichText::new(trf!("and {rest} more", "외 {rest}곡")).weak());
            }
        });
        ui.label(tr!(
            "The music files are deleted from the iPod too.",
            "음악 파일도 아이팟에서 지웁니다."
        ));
        backup_view::choice(ui, &mut keep);
        match keep {
            true => ui.label(tr!(
                "The music files are backed up to this PC first, so you can bring them back in “Backups”.",
                "음악 파일까지 PC에 백업하므로 ‘백업’ 화면에서 되돌릴 수 있습니다."
            )),
            false => ui.colored_label(
                theme::palette(ui).warning,
                tr!(
                    "Without a backup, you won't be able to bring these songs back.",
                    "백업하지 않으면 지운 곡을 되살릴 수 없습니다."
                ),
            ),
        };
        let delete = theme::primary_button(tr!("Delete", "지우기")).icon(icon::DELETE);
        theme::modal_buttons(ui, delete, tr!("Cancel", "취소"))
    });
    let (confirmed, cancelled) = modal.inner;
    app.set_keeps_backup(keep);
    if confirmed || cancelled || modal.should_close() {
        app.confirm_remove = false;
    }
    if confirmed {
        app.remove_selected_songs();
    }
}
