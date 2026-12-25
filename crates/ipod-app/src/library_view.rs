//! "아이팟 곡 목록" 화면.

use eframe::egui::{self, RichText};
use egui_extras::{Column, TableBuilder};

use crate::app::{App, Connection};
use crate::theme;

const ROW_HEIGHT: f32 = 26.0;

pub fn show(app: &mut App, ui: &mut egui::Ui) {
    egui::CentralPanel::default().show(ui, |ui| {
        let library = match &app.connection {
            Connection::Connected(connected) => match &connected.library {
                Some(Ok(library)) => library,
                Some(Err(error)) => {
                    ui.colored_label(ui.visuals().error_fg_color, error);
                    return;
                }
                None => {
                    ui.spinner();
                    return;
                }
            },
            _ => {
                ui.label("아이팟을 연결하면 들어 있는 곡이 여기에 나옵니다.");
                return;
            }
        };
        let songs = &library.listing.songs;
        let filter = app.library_filter.trim().to_lowercase();
        let matches = |text: &str| text.to_lowercase().contains(&filter);
        let shown: Vec<_> = songs
            .iter()
            .filter(|song| {
                let artist = song.artist.as_deref().unwrap_or_default();
                let album = song.album.as_deref().unwrap_or_default();
                [&song.title, artist, album].into_iter().any(matches)
            })
            .collect();

        ui.horizontal(|ui| {
            let label = ui.label("찾기");
            ui.add(
                egui::TextEdit::singleline(&mut app.library_filter)
                    .hint_text("제목, 아티스트, 앨범")
                    .desired_width(260.0),
            )
            .labelled_by(label.id);
            let size: u64 = songs.iter().map(|song| song.file_size).sum();
            let with_art = songs.iter().filter(|song| song.has_artwork).count();
            let mut summary = format!(
                "모두 {}곡, {:.1}GB. 앨범 사진이 있는 곡 {with_art}곡",
                songs.len(),
                size as f64 / 1e9
            );
            if !filter.is_empty() {
                summary = format!("{}곡 찾음  ·  {summary}", shown.len());
            }
            ui.label(RichText::new(summary).weak());
        });
        let missing = songs.iter().filter(|song| !song.file_exists).count();
        let unlisted = library.listing.unlisted_files.len();
        if missing > 0 {
            let text = format!("음악 파일이 없어 재생되지 않는 곡이 {missing}곡 있습니다.");
            ui.colored_label(theme::WARNING, text);
        }
        if unlisted > 0 {
            let text =
                format!("곡 목록에 없어 아이팟에 보이지 않는 음악 파일이 {unlisted}개 있습니다.");
            ui.colored_label(theme::WARNING, text);
        }
        ui.add_space(4.0);

        let available = ui.available_height();
        TableBuilder::new(ui)
            .striped(true)
            .max_scroll_height(available)
            .auto_shrink(false)
            .column(Column::remainder().at_least(160.0).clip(true))
            .column(
                Column::initial(200.0)
                    .at_least(80.0)
                    .clip(true)
                    .resizable(true),
            )
            .column(
                Column::initial(240.0)
                    .at_least(80.0)
                    .clip(true)
                    .resizable(true),
            )
            .column(Column::exact(56.0))
            .column(Column::exact(44.0))
            .header(ROW_HEIGHT, |mut header| {
                for title in ["제목", "아티스트", "앨범", "시간", "사진"] {
                    header.col(|ui| {
                        ui.strong(title);
                    });
                }
            })
            .body(|body| {
                body.rows(ROW_HEIGHT, shown.len(), |mut row| {
                    let song = shown[row.index()];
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
                    row.col(|ui| truncated(ui, if song.has_artwork { "있음" } else { "-" }.into()));
                });
            });
    });
}

fn truncated(ui: &mut egui::Ui, text: RichText) {
    ui.add(egui::Label::new(text).truncate());
}
