//! 표지를 검색해서 고르는 창.

use eframe::egui::{self, Align2, Color32, RichText, Sense, Vec2, vec2};

use crate::app::CoverTarget;
use crate::covers::Album;
use crate::queue::Art;
use crate::theme;

const TILE: f32 = 132.0;
const PREVIEW: f32 = 260.0;

pub struct CoverPicker {
    /// 이 표지를 쓸 곡들.
    pub target: CoverTarget,
    pub artist: String,
    pub album: String,
    /// 검색할 때마다 늘어난다. 지난 검색의 결과가 늦게 와도 섞이지 않게 한다.
    pub generation: u64,
    /// 고른 그림을 읽지 못한 까닭.
    pub warning: Option<String>,
    state: State,
    candidates: Vec<Candidate>,
    selected: Option<usize>,
}

enum State {
    Idle,
    /// 찾은 것이 있으면 먼저 보여 주면서 계속 찾는다.
    Searching,
    Done,
    Failed(String),
}

struct Candidate {
    album: Album,
    small: Image,
    large: Image,
}

pub enum Image {
    /// 아직 요청하지 않았다.
    NotLoaded,
    Loading,
    Ready(Art),
    /// 표지가 없거나 읽지 못했다.
    Missing,
}

/// 사용자가 창에서 고른 일.
pub enum Action {
    Search,
    /// 고른 표지의 큰 그림을 내려받는다.
    LoadLarge(usize),
    Use(Art),
    PickFile,
    /// 브라우저에서 구글 이미지 검색을 연다.
    OpenGoogle,
    /// 복사한 그림을 쓴다.
    Paste,
    Close,
}

impl CoverPicker {
    pub fn new(target: CoverTarget, artist: String, album: String) -> Self {
        Self {
            target,
            artist,
            album,
            generation: 0,
            warning: None,
            state: State::Idle,
            candidates: Vec::new(),
            selected: None,
        }
    }

    pub fn can_search(&self) -> bool {
        !(self.artist.trim().is_empty() && self.album.trim().is_empty())
    }

    /// 새 검색을 시작하고 그 번호를 돌려준다.
    pub fn start(&mut self) -> u64 {
        self.generation += 1;
        self.state = State::Searching;
        self.warning = None;
        self.candidates.clear();
        self.selected = None;
        self.generation
    }

    /// 찾은 음반을 뒤에 붙인다. 먼저 나온 음반의 자리는 바뀌지 않는다.
    pub fn found(&mut self, albums: Vec<Album>) {
        self.candidates
            .extend(albums.into_iter().map(|album| Candidate {
                album,
                small: Image::Loading,
                large: Image::NotLoaded,
            }));
    }

    /// 모든 서버의 답을 받았다.
    pub fn finish(&mut self, result: Result<(), String>) {
        self.state = match result {
            Ok(()) => State::Done,
            Err(message) => State::Failed(message),
        };
    }

    pub fn album(&self, index: usize) -> Option<&Album> {
        Some(&self.candidates.get(index)?.album)
    }

    pub fn set_image(&mut self, index: usize, large: bool, image: Image) {
        if let Some(candidate) = self.candidates.get_mut(index) {
            match large {
                true => candidate.large = image,
                false => candidate.small = image,
            }
        }
    }

    pub fn show(&mut self, ctx: &egui::Context) -> Option<Action> {
        let mut action = None;
        let modal = theme::modal(ctx, "cover-picker").show(ctx, |ui| {
            let size = ctx.content_rect().size();
            ui.set_width((size.x - 80.0).min(880.0));
            ui.heading("표지 고르기");
            ui.label(
                RichText::new(format!("고른 표지는 {}곡에 쓰입니다.", self.target.len())).weak(),
            );
            ui.add_space(6.0);
            self.search_bar(ui, &mut action);
            ui.separator();
            // 내용이 많아도 창이 화면 밖으로 자라지 않게 크기를 먼저 정한다.
            let height = (size.y - 270.0).clamp(200.0, 440.0);
            let (area, _) =
                ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
            let (list, preview) = area.split_left_right_at_x(area.right() - PREVIEW);
            let list = list.with_max_x(list.right() - 20.0);
            // 두 영역의 실제 높이는 내용에 따라 다르므로 아래 단추의 자리에 영향을 주지 않게 한다.
            let mut child = |rect| ui.new_child(egui::UiBuilder::new().max_rect(rect));
            self.results(&mut child(list), height, &mut action);
            self.preview(&mut child(preview), height);
            ui.separator();
            if let Some(warning) = &self.warning {
                ui.colored_label(ui.visuals().error_fg_color, warning);
            }
            ui.horizontal(|ui| {
                if ui.button("그림 파일…").clicked() {
                    action = Some(Action::PickFile);
                }
                let google = ui
                    .add_enabled(self.can_search(), egui::Button::new("구글에서 찾기"))
                    .on_hover_text(
                        "브라우저에서 구글 이미지 검색을 엽니다. 마음에 드는 그림을 오른쪽 단추로 눌러 복사한 뒤 여기로 돌아와 ‘복사한 그림 붙여넣기’를 누르세요",
                    );
                if google.clicked() {
                    action = Some(Action::OpenGoogle);
                }
                if ui.button("복사한 그림 붙여넣기").clicked() {
                    self.warning = None;
                    action = Some(Action::Paste);
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let art = self.chosen_art();
                    let use_button = theme::primary_button("이 표지 쓰기");
                    if ui.add_enabled(art.is_some(), use_button).clicked() {
                        action = art.map(Action::Use);
                    }
                    if ui.button("취소").clicked() {
                        action = Some(Action::Close);
                    }
                });
            });
        });
        if modal.should_close() && action.is_none() {
            action = Some(Action::Close);
        }
        action
    }

    fn search_bar(&mut self, ui: &mut egui::Ui, action: &mut Option<Action>) {
        ui.horizontal(|ui| {
            let mut submitted = false;
            for (label, text) in [("아티스트", &mut self.artist), ("앨범", &mut self.album)] {
                let label = ui.label(label);
                let edit = egui::TextEdit::singleline(text).desired_width(250.0);
                let response = ui.add(edit).labelled_by(label.id);
                submitted |=
                    response.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter));
            }
            let searching = matches!(self.state, State::Searching);
            let enabled = self.can_search() && !searching;
            let clicked = ui.add_enabled(enabled, egui::Button::new("검색")).clicked();
            if enabled && (clicked || submitted) {
                *action = Some(Action::Search);
            }
            if searching && !self.candidates.is_empty() {
                ui.spinner();
                ui.label(RichText::new("더 찾는 중…").weak());
            }
        });
    }

    fn results(&mut self, ui: &mut egui::Ui, height: f32, action: &mut Option<Action>) {
        let has_image = |candidate: &&Candidate| !matches!(candidate.small, Image::Missing);
        let message = match &self.state {
            State::Idle => Some("아티스트나 앨범 이름을 적고 검색하세요."),
            State::Searching if self.candidates.is_empty() => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label("검색하는 중…");
                });
                return;
            }
            State::Failed(message) => Some(&message[..]),
            State::Done if self.candidates.iter().filter(has_image).count() == 0 => Some(
                "표지를 찾지 못했습니다. 이름을 짧게 고쳐 다시 검색하거나, 아래의 ‘구글에서 찾기’를 써 보세요.",
            ),
            State::Searching | State::Done => None,
        };
        if let Some(message) = message {
            ui.label(message);
            return;
        }
        egui::ScrollArea::vertical()
            .max_height(height)
            .auto_shrink(false)
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    for (index, candidate) in self.candidates.iter().enumerate() {
                        if matches!(candidate.small, Image::Missing) {
                            continue;
                        }
                        let selected = self.selected == Some(index);
                        if tile(ui, candidate, selected).clicked() {
                            self.selected = Some(index);
                            if matches!(candidate.large, Image::NotLoaded) {
                                *action = Some(Action::LoadLarge(index));
                            }
                        }
                    }
                });
            });
    }

    fn preview(&self, ui: &mut egui::Ui, height: f32) {
        let Some(candidate) = self.selected.and_then(|index| self.candidates.get(index)) else {
            ui.label(RichText::new("왼쪽에서 표지를 고르면 크게 보입니다.").weak());
            return;
        };
        let art = match (&candidate.large, &candidate.small) {
            (Image::Ready(art), _) | (_, Image::Ready(art)) => art,
            _ => return,
        };
        ui.add(
            egui::Image::new(&art.texture)
                .fit_to_exact_size(Vec2::splat(PREVIEW.min(height - 100.0)))
                .alt_text("고른 표지"),
        );
        let title = RichText::new(&candidate.album.title).strong();
        ui.add(egui::Label::new(title).truncate());
        ui.add(egui::Label::new(&candidate.album.artist).truncate());
        if let Some(year) = &candidate.album.year {
            ui.label(RichText::new(year).weak());
        }
        if matches!(candidate.large, Image::Loading) {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("큰 그림을 받는 중…");
            });
        }
    }

    /// 큰 그림을 받는 중이면 기다리고, 받지 못했으면 작은 그림을 쓴다.
    fn chosen_art(&self) -> Option<Art> {
        let candidate = self.candidates.get(self.selected?)?;
        match (&candidate.large, &candidate.small) {
            (Image::Ready(art), _) => Some(art.clone()),
            (Image::Missing, Image::Ready(art)) => Some(art.clone()),
            _ => None,
        }
    }
}

fn tile(ui: &mut egui::Ui, candidate: &Candidate, selected: bool) -> egui::Response {
    let size = vec2(TILE, TILE + 40.0);
    let is_ready = matches!(candidate.small, Image::Ready(_));
    let sense = if is_ready {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(size, sense);
    let album = &candidate.album;
    let name = format!("{} - {}", album.artist, album.title);
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::accesskit::Role::Button, is_ready, selected, &name)
    });
    let visuals = ui.visuals();
    let image_rect = egui::Rect::from_min_size(rect.min, Vec2::splat(TILE)).shrink(3.0);
    match &candidate.small {
        Image::Ready(art) => {
            egui::Image::new(&art.texture)
                .maintain_aspect_ratio(true)
                .paint_at(ui, image_rect);
        }
        _ => {
            ui.painter()
                .rect_filled(image_rect, 4.0, visuals.faint_bg_color);
            egui::Spinner::new().paint_at(ui, image_rect.shrink(TILE * 0.35));
        }
    }
    let stroke = match (selected, response.hovered()) {
        (true, _) => egui::Stroke::new(3.0, visuals.selection.bg_fill),
        (false, true) => egui::Stroke::new(1.0, visuals.weak_text_color()),
        (false, false) => egui::Stroke::new(1.0, Color32::TRANSPARENT),
    };
    ui.painter()
        .rect_stroke(image_rect, 4.0, stroke, egui::StrokeKind::Outside);
    let lines = [
        (&album.title, visuals.text_color()),
        (&album.artist, visuals.weak_text_color()),
    ];
    for (i, (text, color)) in lines.into_iter().enumerate() {
        let position = rect.left_bottom() + vec2(3.0, -36.0 + 17.0 * i as f32);
        theme::clipped_text(
            ui,
            position,
            Align2::LEFT_TOP,
            text,
            12.5,
            color,
            TILE - 6.0,
        );
    }
    response.on_hover_text(name)
}
