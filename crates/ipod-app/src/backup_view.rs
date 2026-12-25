//! "백업" 화면.

use eframe::egui::{self, Align, Layout, RichText};

use crate::app::App;
use crate::theme;

pub fn show(app: &mut App, ui: &mut egui::Ui) {
    egui::CentralPanel::default().show(ui, |ui| {
        ui.label("아이팟을 고치기 전마다 곡 목록과 앨범 사진을 PC에 백업합니다. 음악 파일은 지운 곡의 것만 담습니다.");
        let idle = app.busy.is_none();
        let Some(connected) = app.connected() else {
            ui.label("아이팟을 연결하면 그 아이팟의 백업이 여기에 나옵니다.");
            return;
        };
        let backups = connected.backups.clone();
        ui.add_space(4.0);
        let button = theme::primary_button("지금 백업하기");
        if ui.add_enabled(idle, button).clicked() {
            app.back_up();
        }
        ui.separator();
        let backups = match backups {
            None => {
                ui.spinner();
                return;
            }
            Some(Err(error)) => {
                ui.colored_label(ui.visuals().error_fg_color, error);
                return;
            }
            Some(Ok(backups)) => backups,
        };
        if backups.is_empty() {
            ui.label("아직 백업이 없습니다.");
        }
        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            for backup in &backups {
                ui.horizontal(|ui| {
                    ui.label(backup.name());
                    let size = format!("{:.1}MB", backup.size as f64 / 1e6);
                    ui.label(RichText::new(size).weak());
                    if backup.songs > 0 {
                        let text = format!("지운 {}곡의 음악 파일 포함", backup.songs);
                        ui.label(RichText::new(text).weak());
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let restore = ui.add_enabled(idle, egui::Button::new("복원…"));
                        restore.widget_info(|| {
                            let label = format!("{} 복원", backup.name());
                            egui::WidgetInfo::labeled(egui::accesskit::Role::Button, idle, label)
                        });
                        if restore.clicked() {
                            app.confirm_restore = Some(backup.clone());
                        }
                    });
                });
                ui.separator();
            }
        });
    });
}

pub fn show_confirmation(app: &mut App, ctx: &egui::Context) {
    let Some(backup) = app.confirm_restore.clone() else {
        return;
    };
    let mut confirmed = false;
    let mut cancelled = false;
    let modal = theme::modal(ctx, "confirm-restore").show(ctx, |ui| {
        ui.set_width(420.0);
        ui.heading("이 백업으로 되돌릴까요?");
        ui.label(RichText::new(backup.name()).strong());
        ui.label("백업한 뒤에 넣은 곡은 아이팟의 곡 목록에서 사라집니다. 그 음악 파일은 아이팟에 남습니다.");
        ui.label("백업한 뒤에 지운 곡은 음악 파일과 함께 돌아옵니다.");
        ui.label("지금 상태를 먼저 백업하므로 다시 되돌릴 수 있습니다.");
        ui.add_space(8.0);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            confirmed = ui.add(theme::primary_button("되돌리기")).clicked();
            cancelled = ui.button("취소").clicked();
        });
    });
    if confirmed {
        app.restore(&backup);
    }
    if confirmed || cancelled || modal.should_close() {
        app.confirm_restore = None;
    }
}
