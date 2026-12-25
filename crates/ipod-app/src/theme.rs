//! 글꼴, 색, 자주 쓰는 모양.

use std::fs;
use std::path::PathBuf;
use std::sync::Arc;

use eframe::egui::{
    self, Align2, Color32, FontData, FontDefinitions, FontFamily, FontId, RichText, TextStyle, vec2,
};

const ACCENT: Color32 = Color32::from_rgb(0x2f, 0x6f, 0xde);
pub const WARNING: Color32 = Color32::from_rgb(0xc9, 0x7a, 0x12);

/// 한글을 보여 줄 수 있게 하고 글자 크기와 간격을 정한다.
pub fn apply(ctx: &egui::Context) {
    install_fonts(ctx);
    ctx.all_styles_mut(|style| {
        for (text_style, size) in [
            (TextStyle::Heading, 20.0),
            (TextStyle::Body, 14.5),
            (TextStyle::Button, 14.5),
            (TextStyle::Small, 12.0),
        ] {
            style
                .text_styles
                .insert(text_style, FontId::proportional(size));
        }
        style.spacing.item_spacing = vec2(8.0, 6.0);
        style.spacing.button_padding = vec2(12.0, 6.0);
        // 글자 위를 눌러도 그 줄이 선택되게 한다.
        style.interaction.selectable_labels = false;
        // 기본값은 한글 본문을 읽기에 흐리다.
        style.visuals.widgets.noninteractive.fg_stroke.color = match style.visuals.dark_mode {
            true => Color32::from_gray(0xd4),
            false => Color32::from_gray(0x2a),
        };
        style.visuals.selection.bg_fill = ACCENT;
        style.visuals.selection.stroke.color = Color32::WHITE;
    });
}

/// Windows의 맑은 고딕을 기본 글꼴로 쓴다. 없으면 egui의 기본 글꼴을 쓴다.
fn install_fonts(ctx: &egui::Context) {
    let windows =
        std::env::var_os("SystemRoot").map_or_else(|| r"C:\Windows".into(), PathBuf::from);
    let mut fonts = FontDefinitions::default();
    // 일본어 한자는 맑은 고딕에 없는 것이 있다.
    for (position, file) in ["malgun.ttf", "msgothic.ttc"].into_iter().enumerate() {
        let Ok(bytes) = fs::read(windows.join("Fonts").join(file)) else {
            continue;
        };
        let data = Arc::new(FontData::from_owned(bytes));
        fonts.font_data.insert(file.to_owned(), data);
        let family = fonts.families.entry(FontFamily::Proportional).or_default();
        family.insert(position.min(family.len()), file.to_owned());
    }
    ctx.set_fonts(fonts);
}

/// 뒤의 화면을 가리고 뜨는 창.
pub fn modal(ctx: &egui::Context, name: &'static str) -> egui::Modal {
    let frame = egui::Frame::popup(&ctx.global_style()).inner_margin(18.0);
    egui::Modal::new(egui::Id::unique(name)).frame(frame)
}

/// 화면에서 가장 중요한 단추.
pub fn primary_button(text: &str) -> egui::Button<'static> {
    egui::Button::new(RichText::new(text).color(Color32::WHITE).strong()).fill(ACCENT)
}

/// `width`를 넘으면 끝을 `…`로 줄여서 한 줄로 그린다.
pub fn clipped_text(
    ui: &egui::Ui,
    position: egui::Pos2,
    align: Align2,
    text: &str,
    size: f32,
    color: Color32,
    width: f32,
) {
    let mut job = egui::text::LayoutJob::simple_singleline(
        text.to_owned(),
        FontId::proportional(size),
        color,
    );
    job.wrap = egui::text::TextWrapping::truncate_at_width(width);
    let galley = ui.painter().layout_job(job);
    let rect = align.anchor_size(position, galley.size());
    ui.painter().galley(rect.min, galley, color);
}
