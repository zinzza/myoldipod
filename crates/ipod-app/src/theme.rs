//! 글꼴, 색, 자주 쓰는 모양.

use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use eframe::egui::{
    self, Align, Align2, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId,
    Frame, Layout, Margin, Pos2, Rect, Response, RichText, Sense, Stroke, StrokeKind, TextStyle,
    TextureHandle, Theme, Ui, Vec2, WidgetInfo, accesskit::Role, epaint::RectShape, vec2,
};
use ipod_core::Language;
use memmap2::Mmap;

/// 굵은 글자.
const STRONG: &str = "strong";
/// Windows에 들어 있는 그림 글꼴.
const ICONS: &str = "icons";

pub mod icon {
    pub const MUSIC: &str = "\u{ec4f}";
    pub const ADD: &str = "\u{e710}";
    pub const PLAYLIST: &str = "\u{e8fd}";
    pub const HISTORY: &str = "\u{e81c}";
    pub const SEARCH: &str = "\u{e721}";
    pub const DELETE: &str = "\u{e74d}";
    pub const CLOSE: &str = "\u{e711}";
    pub const UP: &str = "\u{e70e}";
    pub const DOWN: &str = "\u{e70d}";
    pub const FOLDER: &str = "\u{e8b7}";
    pub const PICTURE: &str = "\u{e8b9}";
    pub const PASTE: &str = "\u{e77f}";
    pub const PICTURE_SEARCH: &str = "\u{e7c5}";
    pub const ADD_TO_PLAYLIST: &str = "\u{e90b}";
    pub const MEDIA_FILE: &str = "\u{ea69}";
    pub const GLOBE: &str = "\u{e774}";
    pub const CHECK: &str = "\u{e73e}";
    pub const WARNING: &str = "\u{e7ba}";
    pub const SELECT_ALL: &str = "\u{e8b3}";
    pub const ALBUM: &str = "\u{e93c}";
    pub const EJECT: &str = "\u{f847}";
    pub const DEVICE: &str = "\u{e88e}";
    pub const RESTORE: &str = "\u{e7a7}";
    pub const SAVE: &str = "\u{e74e}";
    pub const EDIT: &str = "\u{e70f}";
    pub const EXPORT: &str = "\u{e896}";
    pub const PLAY: &str = "\u{f5b0}";
    pub const PAUSE: &str = "\u{f8ae}";
    pub const PREVIOUS: &str = "\u{e892}";
    pub const NEXT: &str = "\u{e893}";
    pub const LEVEL: &str = "\u{e9e9}";
    pub const VOLUME: &str = "\u{e767}";
}

pub struct Palette {
    pub window: Color32,
    pub side: Color32,
    pub card: Color32,
    /// 단추처럼 떠 있는 것.
    pub raised: Color32,
    pub hover: Color32,
    pub field: Color32,
    pub line: Color32,
    pub text: Color32,
    pub weak: Color32,
    pub accent: Color32,
    pub selected: Color32,
    pub warning: Color32,
    pub error: Color32,
    pub success: Color32,
}

const fn rgb(hex: u32) -> Color32 {
    Color32::from_rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

static DARK: Palette = Palette {
    window: rgb(0x131118),
    side: rgb(0x1a1721),
    card: rgb(0x1d1a25),
    raised: rgb(0x2a2633),
    hover: rgb(0x37313f),
    field: rgb(0x0e0c12),
    line: rgb(0x2b2734),
    text: rgb(0xece8f2),
    weak: rgb(0x9f97ad),
    accent: rgb(0xff7597),
    selected: rgb(0x402033),
    warning: rgb(0xf0b24a),
    error: rgb(0xff8a7a),
    success: rgb(0x5ccb8f),
};

static LIGHT: Palette = Palette {
    window: rgb(0xfbf9fd),
    side: rgb(0xf1edf6),
    card: rgb(0xffffff),
    raised: rgb(0xebe5f1),
    hover: rgb(0xe0d8e9),
    field: rgb(0xffffff),
    line: rgb(0xe1d9e9),
    text: rgb(0x231c2e),
    weak: rgb(0x6c637a),
    accent: rgb(0xc4295f),
    selected: rgb(0xfbdfe8),
    warning: rgb(0x935400),
    error: rgb(0xbd2719),
    success: rgb(0x1c7a4b),
};

/// 앱 아이콘과 같은 색. 흰 글자를 올려도 읽을 수 있게 조금 어둡다.
const GRADIENT: [Color32; 2] = [rgb(0xdb4f2a), rgb(0xcf2e68)];

pub fn palette(ui: &Ui) -> &'static Palette {
    match ui.visuals().dark_mode {
        true => &DARK,
        false => &LIGHT,
    }
}

/// 글꼴, 글자 크기, 색, 간격을 정한다.
pub fn apply(ctx: &egui::Context) {
    install_fonts(ctx);
    for (theme, colors) in [(Theme::Dark, &DARK), (Theme::Light, &LIGHT)] {
        ctx.style_mut_of(theme, |style| apply_style(style, colors));
    }
}

fn apply_style(style: &mut egui::Style, colors: &Palette) {
    let strong = FontFamily::Name(STRONG.into());
    for (text_style, font) in [
        (TextStyle::Heading, FontId::new(20.0, strong)),
        (TextStyle::Body, FontId::proportional(14.0)),
        (TextStyle::Button, FontId::proportional(14.0)),
        (TextStyle::Small, FontId::proportional(12.0)),
    ] {
        style.text_styles.insert(text_style, font);
    }
    style.spacing.item_spacing = vec2(8.0, 8.0);
    style.spacing.button_padding = vec2(12.0, 6.0);
    style.spacing.interact_size.y = 30.0;
    style.spacing.icon_width = 18.0;
    style.spacing.menu_margin = Margin::same(8);
    // 글자 위를 눌러도 그 줄이 선택되게 한다.
    style.interaction.selectable_labels = false;

    let visuals = &mut style.visuals;
    visuals.panel_fill = colors.window;
    visuals.window_fill = colors.card;
    visuals.window_stroke = Stroke::new(1.0, colors.line);
    visuals.window_corner_radius = CornerRadius::same(14);
    visuals.menu_corner_radius = CornerRadius::same(10);
    visuals.extreme_bg_color = colors.field;
    visuals.faint_bg_color = colors.card;
    visuals.weak_text_color = Some(colors.weak);
    visuals.warn_fg_color = colors.warning;
    visuals.error_fg_color = colors.error;
    visuals.hyperlink_color = colors.accent;
    visuals.selection.bg_fill = colors.selected;
    visuals.selection.stroke = Stroke::new(1.0, colors.accent);
    let widgets = &mut visuals.widgets;
    for (widget, fill, line) in [
        (&mut widgets.noninteractive, colors.window, colors.line),
        (&mut widgets.inactive, colors.raised, colors.line),
        (&mut widgets.hovered, colors.hover, colors.weak),
        (&mut widgets.active, colors.selected, colors.accent),
        (&mut widgets.open, colors.hover, colors.line),
    ] {
        widget.bg_fill = fill;
        widget.weak_bg_fill = fill;
        widget.bg_stroke = Stroke::new(1.0, line);
        widget.fg_stroke = Stroke::new(1.5, colors.text);
        widget.corner_radius = CornerRadius::same(8);
        widget.expansion = 0.0;
    }
    visuals.widgets.noninteractive.fg_stroke.width = 1.0;
}

/// Windows의 글꼴을 쓴다. 없으면 egui의 기본 글꼴을 쓴다.
fn install_fonts(ctx: &egui::Context) {
    let windows =
        std::env::var_os("SystemRoot").map_or_else(|| r"C:\Windows".into(), PathBuf::from);
    let mut fonts = FontDefinitions::default();
    let default = fonts.families[&FontFamily::Proportional].clone();
    // 한글이 없는 글꼴을 앞에 두면 한글만 맑은 고딕으로 나온다. 일본어 한자는 맑은 고딕에 없는 것이 있다.
    let (regular, strong) = match Language::current() {
        Language::English => (
            ["segoeui.ttf", "malgun.ttf", "msgothic.ttc"],
            ["seguisb.ttf", "malgunbd.ttf", "msgothic.ttc"],
        ),
        Language::Korean => (
            ["malgun.ttf", "segoeui.ttf", "msgothic.ttc"],
            ["malgunbd.ttf", "seguisb.ttf", "msgothic.ttc"],
        ),
    };
    for (family, files) in [
        (FontFamily::Proportional, &regular[..]),
        (FontFamily::Name(STRONG.into()), &strong[..]),
        // Windows 11과 10의 글꼴이다. 그림의 번호가 서로 같다.
        (
            FontFamily::Name(ICONS.into()),
            &["SegoeIcons.ttf", "segmdl2.ttf"][..],
        ),
    ] {
        let mut names = Vec::new();
        for file in files {
            if !fonts.font_data.contains_key(*file) {
                let Ok(font) = map_file(&windows.join("Fonts").join(file)) else {
                    continue;
                };
                let data = Arc::new(FontData::from_blob(Arc::new(font), 0));
                fonts.font_data.insert((*file).to_owned(), data);
            }
            names.push((*file).to_owned());
        }
        names.extend(default.iter().cloned());
        fonts.families.insert(family, names);
    }
    ctx.set_fonts(fonts);
}

/// 파일을 메모리에 잇는다. 읽은 부분만 메모리에 올라온다.
fn map_file(path: &Path) -> io::Result<Mmap> {
    let file = File::open(path)?;
    // SAFETY: Windows의 글꼴이라 앱이 쓰는 동안 내용이 바뀌지 않는다.
    unsafe { Mmap::map(&file) }
}

pub fn strong(text: impl Into<String>) -> RichText {
    RichText::new(text).family(FontFamily::Name(STRONG.into()))
}

pub fn icon_font(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(ICONS.into()))
}

fn strong_font(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(STRONG.into()))
}

fn gradient(ctx: &egui::Context) -> egui::TextureId {
    let id = egui::Id::unique("gradient");
    if let Some(texture) = ctx.data(|data| data.get_temp::<TextureHandle>(id)) {
        return texture.id();
    }
    let image = egui::ColorImage::new([2, 1], GRADIENT.to_vec());
    let texture = ctx.load_texture("gradient", image, egui::TextureOptions::LINEAR);
    let texture_id = texture.id();
    ctx.data_mut(|data| data.insert_temp(id, texture));
    texture_id
}

/// 앱의 대표 색으로 칠한 둥근 네모.
pub fn paint_gradient(ui: &Ui, rect: Rect, radius: u8, tint: Color32) {
    // 두 픽셀의 가운데 사이만 써야 색이 끝까지 고르게 바뀐다.
    let uv = Rect::from_min_max(egui::pos2(0.25, 0.0), egui::pos2(0.75, 1.0));
    let shape = RectShape::filled(rect, CornerRadius::same(radius), tint);
    ui.painter().add(shape.with_texture(gradient(ui.ctx()), uv));
}

/// 화면에서 가장 중요한 단추.
pub struct PrimaryButton {
    text: String,
    icon: Option<&'static str>,
}

pub fn primary_button(text: &str) -> PrimaryButton {
    PrimaryButton {
        text: text.to_owned(),
        icon: None,
    }
}

impl PrimaryButton {
    pub fn icon(mut self, icon: &'static str) -> Self {
        self.icon = Some(icon);
        self
    }
}

impl egui::Widget for PrimaryButton {
    fn ui(self, ui: &mut Ui) -> Response {
        const ICON: f32 = 22.0;
        let enabled = ui.is_enabled();
        let color = match enabled {
            true => Color32::WHITE,
            false => palette(ui).weak,
        };
        let text = self.text.clone();
        let galley = ui
            .painter()
            .layout_no_wrap(text.clone(), strong_font(14.0), color);
        let icon_width = if self.icon.is_some() { ICON } else { 0.0 };
        let size = vec2(galley.size().x + icon_width + 32.0, 34.0);
        let (rect, response) = ui.allocate_exact_size(size, Sense::click());
        response.widget_info(|| WidgetInfo::labeled(Role::Button, enabled, &text));
        if !enabled {
            ui.painter().rect_filled(rect, 9.0, palette(ui).raised);
        } else {
            let tint = match (response.is_pointer_button_down_on(), response.hovered()) {
                (true, _) => Color32::from_gray(205),
                (false, true) => Color32::WHITE,
                (false, false) => Color32::from_gray(238),
            };
            paint_gradient(ui, rect, 9, tint);
        }
        if response.has_focus() {
            focus_ring(ui, rect, 9);
        }
        if let Some(icon) = self.icon {
            let position = rect.left_center() + vec2(16.0, 0.0);
            let font = icon_font(14.0);
            ui.painter()
                .text(position, Align2::LEFT_CENTER, icon, font, color);
        }
        let left = rect.left() + 16.0 + icon_width;
        let top = rect.center().y - galley.size().y / 2.0 - 1.0;
        ui.painter().galley(egui::pos2(left, top), galley, color);
        response
    }
}

fn focus_ring(ui: &Ui, rect: Rect, radius: u8) {
    let stroke = Stroke::new(2.0, palette(ui).text);
    ui.painter()
        .rect_stroke(rect, radius, stroke, StrokeKind::Outside);
}

/// 그림과 글자가 있는 단추.
pub fn button(ui: &mut Ui, icon: &str, text: &str) -> Response {
    button_if(ui, true, icon, text)
}

/// `enabled`가 아니면 누를 수 없는 단추.
pub fn button_if(ui: &mut Ui, enabled: bool, icon: &str, text: &str) -> Response {
    let icon = RichText::new(icon).font(icon_font(14.0));
    let response = ui.add_enabled(enabled, egui::Button::new((icon, text)));
    let enabled = enabled && ui.is_enabled();
    response.widget_info(|| WidgetInfo::labeled(Role::Button, enabled, text));
    response
}

/// 그림만 있는 단추. `name`은 화면 낭독기와 풍선 도움말이 쓴다.
pub fn icon_button(ui: &mut Ui, icon: &str, name: &str) -> Response {
    let enabled = ui.is_enabled();
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(30.0), Sense::click());
    response.widget_info(|| WidgetInfo::labeled(Role::Button, enabled, name));
    let colors = palette(ui);
    let hovered = enabled && response.hovered();
    if hovered {
        ui.painter().rect_filled(rect, 8.0, colors.hover);
    }
    if response.has_focus() {
        focus_ring(ui, rect, 8);
    }
    let color = match (enabled, hovered) {
        (false, _) => colors.weak.gamma_multiply(0.4),
        (true, true) => colors.text,
        (true, false) => colors.weak,
    };
    let font = icon_font(13.0);
    ui.painter()
        .text(rect.center(), Align2::CENTER_CENTER, icon, font, color);
    response
}

/// 도구 줄에 놓는, 그림만 있는 단추. 마우스를 올리면 이름과 설명이 나온다.
/// `blocked`에 까닭을 적으면 누를 수 없고, 설명 아래에 그 까닭이 나온다.
pub fn tool_button(
    ui: &mut Ui,
    icon: &str,
    name: &str,
    description: &str,
    blocked: Option<&str>,
) -> Response {
    let button = egui::Button::new(RichText::new(icon).font(icon_font(16.0)))
        .min_size(vec2(38.0, 32.0))
        .wrap_mode(egui::TextWrapMode::Extend);
    let response = ui
        .scope(|ui| {
            ui.spacing_mut().button_padding.x = 8.0;
            ui.add_enabled(blocked.is_none(), button)
        })
        .inner;
    let enabled = response.enabled();
    response.widget_info(|| WidgetInfo::labeled(Role::Button, enabled, name));
    ui.ctx().accesskit_node_builder(response.id, |node| {
        node.set_description(description);
    });
    let help = |ui: &mut Ui| {
        ui.set_max_width(280.0);
        ui.spacing_mut().item_spacing.y = 4.0;
        ui.label(strong(name));
        ui.label(RichText::new(description).weak());
        if let Some(reason) = blocked {
            ui.label(RichText::new(reason).color(palette(ui).warning));
        }
    };
    response.on_hover_ui(help).on_disabled_hover_ui(help)
}

/// 도구 줄에서 하는 일이 다른 단추 사이를 나누는 선.
pub fn tool_gap(ui: &mut Ui) {
    let (rect, _) = ui.allocate_exact_size(vec2(13.0, 32.0), Sense::hover());
    let line = Stroke::new(1.0, palette(ui).line);
    ui.painter()
        .vline(rect.center().x, rect.y_range().shrink(7.0), line);
}

/// 왼쪽 메뉴의 한 줄. `label`에는 수를 붙인 이름을 적는다.
pub fn navigation_item(
    ui: &mut Ui,
    icon: &str,
    text: &str,
    count: usize,
    selected: bool,
) -> Response {
    let label = match count {
        0 => text.to_owned(),
        count => format!("{text} ({count})"),
    };
    let size = vec2(ui.available_width(), 38.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    response.widget_info(|| WidgetInfo::selected(Role::Tab, true, selected, &label));
    let colors = palette(ui);
    let fill = match (selected, response.hovered()) {
        (true, _) => colors.selected,
        (false, true) => colors.raised,
        (false, false) => Color32::TRANSPARENT,
    };
    ui.painter().rect_filled(rect, 9.0, fill);
    if response.has_focus() {
        focus_ring(ui, rect, 9);
    }
    let (icon_color, color) = match selected {
        true => (colors.accent, colors.text),
        false => (colors.weak, colors.text),
    };
    let painter = ui.painter();
    let left = rect.left_center() + vec2(12.0, 0.0);
    painter.text(left, Align2::LEFT_CENTER, icon, icon_font(16.0), icon_color);
    let mut right = rect.right() - 12.0;
    if count > 0 {
        let position = egui::pos2(right, rect.center().y);
        let font = FontId::proportional(12.5);
        let count = count.to_string();
        let count = painter.text(position, Align2::RIGHT_CENTER, count, font, colors.weak);
        right = count.left() - 8.0;
    }
    let font = if selected {
        strong_font(14.0)
    } else {
        FontId::proportional(14.0)
    };
    let left = left + vec2(28.0, 0.0);
    let width = right - left.x;
    clipped(ui, left, Align2::LEFT_CENTER, text, font, color, width);
    response
}

/// 앱의 아이콘.
pub fn paint_logo(ui: &Ui, rect: Rect) {
    paint_gradient(
        ui,
        rect,
        (rect.width() * 0.24) as u8,
        Color32::from_gray(250),
    );
    let screen = rect.shrink(rect.width() * 0.2);
    ui.painter()
        .rect_filled(screen, rect.width() * 0.09, rgb(0x241229));
    let font = icon_font(rect.width() * 0.36);
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        icon::MUSIC,
        font,
        Color32::WHITE,
    );
}

/// 화면의 제목과 설명.
pub fn title(ui: &mut Ui, title: &str, description: &str) {
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 3.0;
        ui.label(strong(title).size(24.0));
        if !description.is_empty() {
            ui.label(RichText::new(description).weak());
        }
    });
}

/// 화면 가운데에 놓는 안내.
pub fn empty_state(ui: &mut Ui, icon: &str, title: &str, description: &str) {
    ui.vertical_centered(|ui| {
        ui.add_space((ui.available_height() * 0.28).max(12.0));
        let (rect, _) = ui.allocate_exact_size(Vec2::splat(76.0), Sense::hover());
        let colors = palette(ui);
        ui.painter()
            .circle_filled(rect.center(), 38.0, colors.selected);
        ui.painter().text(
            rect.center(),
            Align2::CENTER_CENTER,
            icon,
            icon_font(30.0),
            colors.accent,
        );
        ui.add_space(6.0);
        ui.label(strong(title).size(19.0));
        ui.label(RichText::new(description).weak());
    });
}

/// 화면 아래 줄의 왼쪽에 놓는 안내. 오른쪽 단추를 먼저 놓은 뒤에 부르면 남은 너비에 맞춰 줄인다.
pub fn bar_note(ui: &mut Ui, text: &str) {
    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
        let text = RichText::new(text).color(palette(ui).warning);
        ui.add(egui::Label::new(text).truncate());
    });
}

pub fn side_frame(ui: &Ui) -> Frame {
    Frame::new().fill(palette(ui).side).inner_margin(14)
}

pub fn page_frame(ui: &Ui) -> Frame {
    Frame::new()
        .fill(palette(ui).window)
        .inner_margin(Margin::symmetric(22, 18))
}

/// 화면 아래에서 할 일을 보여 주는 줄.
pub fn bar_frame(ui: &Ui) -> Frame {
    Frame::new()
        .fill(palette(ui).side)
        .inner_margin(Margin::symmetric(22, 11))
}

pub fn card_frame(ui: &Ui) -> Frame {
    let colors = palette(ui);
    Frame::new()
        .fill(colors.card)
        .stroke(Stroke::new(1.0, colors.line))
        .corner_radius(12)
        .inner_margin(14)
}

/// 뒤의 화면을 가리고 뜨는 창.
pub fn modal(ctx: &egui::Context, name: &'static str) -> egui::Modal {
    let frame = Frame::popup(&ctx.global_style())
        .corner_radius(16)
        .inner_margin(22);
    egui::Modal::new(egui::Id::unique(name))
        .frame(frame)
        .backdrop_color(Color32::from_black_alpha(150))
}

/// 창 아래의 단추들. 가장 중요한 것이 오른쪽에 온다.
pub fn modal_buttons(ui: &mut Ui, primary: PrimaryButton, cancel: &str) -> (bool, bool) {
    modal_buttons_if(ui, true, primary, cancel)
}

/// `enabled`가 아니면 가장 중요한 단추를 누를 수 없다.
pub fn modal_buttons_if(
    ui: &mut Ui,
    enabled: bool,
    primary: PrimaryButton,
    cancel: &str,
) -> (bool, bool) {
    ui.add_space(10.0);
    // 높이를 정하지 않으면 전에 띄운 더 긴 창의 높이만큼 자리를 차지한다.
    let size = vec2(ui.available_width(), 34.0);
    ui.allocate_ui_with_layout(size, Layout::right_to_left(Align::Center), |ui| {
        let confirmed = ui.add_enabled(enabled, primary).clicked();
        let cancelled = ui.add(egui::Button::new(cancel)).clicked();
        (confirmed, cancelled)
    })
    .inner
}

/// 채운 만큼 색이 차는 막대.
pub fn progress(ui: &mut Ui, fraction: f32, height: f32) {
    let size = vec2(ui.available_width(), height);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    paint_progress(ui, rect, fraction);
}

pub fn paint_progress(ui: &Ui, rect: Rect, fraction: f32) {
    let radius = (rect.height() / 2.0) as u8;
    ui.painter().rect_filled(rect, radius, palette(ui).hover);
    let width = rect.width() * fraction.clamp(0.0, 1.0);
    if width >= rect.height() {
        let filled = Rect::from_min_size(rect.min, vec2(width, rect.height()));
        paint_gradient(ui, filled, radius, Color32::WHITE);
    }
}

/// 앨범 사진. 없으면 `mark`를 대신 그린다.
pub fn paint_cover(ui: &Ui, rect: Rect, texture: Option<&TextureHandle>, mark: &str) {
    let radius = (rect.width() * 0.13).clamp(5.0, 14.0) as u8;
    if let Some(texture) = texture {
        egui::Image::new(texture)
            .corner_radius(radius)
            .paint_at(ui, rect);
        return;
    }
    let colors = palette(ui);
    ui.painter().rect_filled(rect, radius, colors.raised);
    let font = icon_font((rect.width() * 0.38).min(44.0));
    let color = colors.weak.gamma_multiply(0.7);
    ui.painter()
        .text(rect.center(), Align2::CENTER_CENTER, mark, font, color);
}

pub fn text(
    ui: &Ui,
    position: Pos2,
    align: Align2,
    text: &str,
    size: f32,
    color: Color32,
    width: f32,
) {
    let font = FontId::proportional(size);
    clipped(ui, position, align, text, font, color, width);
}

pub fn strong_text(
    ui: &Ui,
    position: Pos2,
    align: Align2,
    text: &str,
    size: f32,
    color: Color32,
    width: f32,
) {
    clipped(ui, position, align, text, strong_font(size), color, width);
}

/// `width`를 넘으면 끝을 `…`로 줄여서 한 줄로 그린다.
fn clipped(
    ui: &Ui,
    position: Pos2,
    align: Align2,
    text: &str,
    font: FontId,
    color: Color32,
    width: f32,
) {
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_owned(), font, color);
    job.wrap = egui::text::TextWrapping::truncate_at_width(width);
    let galley = ui.painter().layout_job(job);
    let rect = align.anchor_size(position, galley.size());
    ui.painter().galley(rect.min, galley, color);
}
