//! "백업" 화면.

use std::slice;

use eframe::egui::{self, Align, Align2, Layout, RichText, Sense, Ui, Vec2};
use ipod_core::{BackupReason, freed_size, plural, tr, trf};

use crate::app::App;
use crate::theme::{self, icon};
use crate::work::BackupInfo;

/// 백업한 날짜와 시각. 폴더 이름을 읽을 수 없으면 그대로 보여 준다.
fn time(backup: &BackupInfo) -> String {
    let name = backup.name();
    format_time(&name).unwrap_or(name)
}

/// `2026-12-25_172120_…`에서 날짜와 시각을 읽는다.
fn format_time(name: &str) -> Option<String> {
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let mut parts = name.split('_');
    let (date, time) = (parts.next()?, parts.next()?);
    let mut date = date.split('-').map(|part| part.parse::<usize>().ok());
    let (year, month, day) = (date.next()??, date.next()??, date.next()??);
    let name = MONTHS.get(month.checked_sub(1)?)?;
    let is_time = time.len() == 6 && time.bytes().all(|byte| byte.is_ascii_digit());
    let (hour, minute, second) = is_time.then(|| (&time[..2], &time[2..4], &time[4..]))?;
    Some(trf!(
        "{name} {day}, {year}, {hour}:{minute}:{second}",
        "{year}년 {month}월 {day}일 {hour}:{minute}:{second}"
    ))
}

fn reason(backup: &BackupInfo) -> &'static str {
    match BackupReason::of(&backup.name()) {
        BackupReason::Manual => tr!("Backed up by you", "직접 백업"),
        BackupReason::Adding => tr!("Before adding songs", "곡 넣기 전"),
        BackupReason::Covers => tr!("Before adding covers", "사진 넣기 전"),
        BackupReason::Deleting => tr!("Before deleting songs", "곡 지우기 전"),
        BackupReason::Editing => tr!("Before editing song info", "곡 정보 고치기 전"),
        BackupReason::Playlists => tr!("Before saving playlists", "재생목록 저장 전"),
        BackupReason::Volume => tr!("Before leveling volume", "음량 맞추기 전"),
        BackupReason::Restoring => tr!("Before restoring", "복원하기 전"),
    }
}

/// 이 백업들을 모두 지우면 비는 크기(MB).
fn megabytes(backups: &[BackupInfo]) -> f64 {
    freed_size(backups.iter().flat_map(|backup| &backup.files)) as f64 / 1e6
}

/// 아이팟에 저장하는 단추 곁에 두는, 백업을 남길지 고르는 칸.
pub fn choice(ui: &mut Ui, keep: &mut bool) {
    let help = tr!(
        "Keeps a copy of the song list and covers on this PC, so you can undo the change in “Backups”. When this is off, the copy is deleted once everything has been written. Your choice is remembered",
        "곡 목록과 앨범 사진의 사본을 이 PC에 남겨, ‘백업’ 화면에서 되돌릴 수 있게 합니다. 끄면 잘 저장한 뒤에 사본을 지웁니다. 고른 값은 다음에도 그대로입니다"
    );
    ui.checkbox(keep, tr!("Back up", "먼저 백업"))
        .on_hover_text(help);
}

/// 화면 아래 줄에 두는 `choice`. 고르면 바로 저장한다.
pub fn bar_choice(app: &mut App, ui: &mut Ui) {
    let mut keep = app.keeps_backup();
    ui.add_enabled_ui(app.busy.is_none(), |ui| choice(ui, &mut keep));
    app.set_keeps_backup(keep);
}

/// 백업 하나에서 누른 단추.
enum Action {
    Restore,
    Delete,
}

pub fn show(app: &mut App, ui: &mut Ui) {
    let frame = theme::page_frame(ui);
    egui::CentralPanel::default()
        .frame(frame)
        .show(ui, |ui| page(app, ui));
}

fn page(app: &mut App, ui: &mut Ui) {
    let idle = app.busy.is_none();
    let backups = app.connected().map(|connected| connected.backups.clone());
    ui.horizontal(|ui| {
        theme::title(ui, tr!("Backups", "백업"), "");
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let button =
                theme::primary_button(tr!("Back up now", "지금 백업하기")).icon(icon::SAVE);
            if ui.add_enabled(idle && backups.is_some(), button).clicked() {
                app.back_up();
            }
        });
    });
    let mut keep = app.keeps_backup();
    ui.add_enabled_ui(idle, |ui| {
        let text = tr!(
            "Back up to this PC before every change to your iPod",
            "아이팟을 고치기 전마다 이 PC에 백업"
        );
        ui.checkbox(&mut keep, text);
    });
    app.set_keeps_backup(keep);
    let Some(backups) = backups else {
        theme::empty_state(
            ui,
            icon::DEVICE,
            tr!("No iPod connected", "아이팟이 연결되지 않았습니다"),
            tr!(
                "Connect an iPod to see its backups",
                "아이팟을 연결하면 그 아이팟의 백업이 여기에 나옵니다."
            ),
        );
        return;
    };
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
        theme::empty_state(
            ui,
            icon::HISTORY,
            tr!("No backups yet", "아직 백업이 없습니다"),
            match keep {
                true => tr!(
                    "One is made for you before anything on the iPod changes",
                    "아이팟을 고치기 전에 자동으로 만들어집니다"
                ),
                false => tr!(
                    "Click “Back up now” to make one",
                    "‘지금 백업하기’를 누르면 만들어집니다"
                ),
            },
        );
        return;
    }
    ui.horizontal(|ui| {
        let count = backups.len();
        let (total, size) = (plural(count, "backup"), megabytes(&backups));
        let text = trf!("{total}, {size:.0} MB", "모두 {count}개, {size:.0} MB");
        ui.label(RichText::new(text).weak());
        let outdated = backups.iter().filter(|backup| backup.outdated);
        let outdated: Vec<_> = outdated.cloned().collect();
        if !outdated.is_empty() {
            let text = tr!("Delete old backups…", "오래된 백업 정리…");
            if theme::button_if(ui, idle, icon::DELETE, text).clicked() {
                app.confirm_delete = outdated;
            }
        }
    });
    ui.add_space(4.0);
    egui::ScrollArea::vertical()
        .auto_shrink(false)
        .show(ui, |ui| {
            for backup in &backups {
                match card(ui, backup, idle) {
                    Some(Action::Restore) => app.confirm_restore = Some(backup.clone()),
                    Some(Action::Delete) => app.confirm_delete = vec![backup.clone()],
                    None => {}
                }
            }
            let note = tr!(
                "A backup holds the song list and covers. Music files are included only for songs you deleted. Files that didn't change are stored once and shared, so each backup shows only the space you'd get back by deleting it.",
                "백업에는 곡 목록과 앨범 사진이 들어 있습니다. 음악 파일은 지운 곡의 것만 담습니다. 바뀌지 않은 파일은 한 번만 저장해 함께 쓰므로, 백업마다 지우면 비는 크기를 적었습니다."
            );
            ui.label(RichText::new(note).small().weak());
        });
}

fn card(ui: &mut Ui, backup: &BackupInfo, idle: bool) -> Option<Action> {
    let frame = theme::card_frame(ui).inner_margin(egui::Margin::symmetric(14, 10));
    let card = frame.show(ui, |ui| {
        ui.horizontal(|ui| {
            let (rect, _) = ui.allocate_exact_size(Vec2::splat(36.0), Sense::hover());
            let colors = theme::palette(ui);
            ui.painter().rect_filled(rect, 9.0, colors.raised);
            let (glyph, font) = (icon::HISTORY, theme::icon_font(16.0));
            let center = Align2::CENTER_CENTER;
            ui.painter()
                .text(rect.center(), center, glyph, font, colors.weak);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                ui.label(theme::strong(reason(backup)).size(14.5));
                let mut text = format!(
                    "{}  ·  {:.1} MB",
                    time(backup),
                    megabytes(slice::from_ref(backup))
                );
                if backup.songs > 0 {
                    let count = backup.songs;
                    let songs = plural(count, "deleted song");
                    text.push_str("  ·  ");
                    text.push_str(&trf!("includes {songs}", "지운 {count}곡의 음악 파일 포함"));
                }
                ui.label(RichText::new(text).weak());
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add_enabled_ui(idle, |ui| {
                    let mut action = None;
                    let restore = theme::button(ui, icon::RESTORE, tr!("Restore…", "복원…"));
                    let (reason, time) = (reason(backup), time(backup));
                    let label = trf!("Restore {reason}, {time}", "{reason} {time} 복원");
                    restore.widget_info(|| {
                        egui::WidgetInfo::labeled(egui::accesskit::Role::Button, idle, &label)
                    });
                    if restore.clicked() {
                        action = Some(Action::Restore);
                    }
                    let label = trf!("Delete {reason}, {time}", "{reason} {time} 지우기");
                    if theme::icon_button(ui, icon::DELETE, &label)
                        .on_hover_text(tr!("Delete this backup", "이 백업 지우기"))
                        .clicked()
                    {
                        action = Some(Action::Delete);
                    }
                    action
                })
                .inner
            })
            .inner
        })
        .inner
    });
    card.inner
}

pub fn show_confirmation(app: &mut App, ctx: &egui::Context) {
    let Some(backup) = app.confirm_restore.clone() else {
        return;
    };
    let modal = theme::modal(ctx, "confirm-restore").show(ctx, |ui| {
        ui.set_width(430.0);
        ui.heading(tr!("Restore this backup?", "이 백업으로 되돌릴까요?"));
        let name = format!("{}  ·  {}", reason(&backup), time(&backup));
        ui.label(RichText::new(name).color(theme::palette(ui).accent));
        for text in [
            tr!(
                "Songs added after this backup disappear from the iPod's song list. Their music files stay on the iPod.",
                "백업한 뒤에 넣은 곡은 아이팟의 곡 목록에서 사라집니다. 그 음악 파일은 아이팟에 남습니다."
            ),
            tr!(
                "Songs you deleted in this app after this backup come back with their music files.",
                "백업한 뒤에 이 앱에서 지운 곡은 음악 파일과 함께 돌아옵니다."
            ),
            tr!(
                "The current state is backed up first, so you can undo this.",
                "지금 상태를 먼저 백업하므로 다시 되돌릴 수 있습니다."
            ),
        ] {
            ui.label(text);
        }
        let restore = theme::primary_button(tr!("Restore", "되돌리기"));
        theme::modal_buttons(ui, restore, tr!("Cancel", "취소"))
    });
    let (confirmed, cancelled) = modal.inner;
    if confirmed {
        app.restore(&backup);
    }
    if confirmed || cancelled || modal.should_close() {
        app.confirm_restore = None;
    }
}

pub fn show_delete_confirmation(app: &mut App, ctx: &egui::Context) {
    let backups = &app.confirm_delete[..];
    if backups.is_empty() {
        return;
    }
    let modal = theme::modal(ctx, "confirm-delete-backups").show(ctx, |ui| {
        ui.set_width(430.0);
        let size = format!("{:.1} MB", megabytes(backups));
        let songs: usize = backups.iter().map(|backup| backup.songs).sum();
        match backups {
            [backup] => {
                ui.heading(tr!("Delete this backup?", "이 백업을 지울까요?"));
                let name = format!("{}  ·  {}  ·  {size}", reason(backup), time(backup));
                ui.label(RichText::new(name).color(theme::palette(ui).accent));
            }
            _ => {
                let count = backups.len();
                ui.heading(trf!(
                    "Delete {count} old backups?",
                    "오래된 백업 {count}개를 지울까요?"
                ));
                ui.label(trf!("This frees {size}.", "{size}를 비웁니다."));
                ui.label(tr!(
                    "The 5 newest backups, the very first one, the ones you made yourself, and the ones with deleted songs are kept.",
                    "최근 백업 5개, 맨 처음 백업, 직접 만든 백업, 지운 곡이 든 백업은 남겨 둡니다."
                ));
            }
        }
        if songs > 0 {
            let color = theme::palette(ui).warning;
            let files = plural(songs, "deleted song");
            ui.colored_label(color, trf!(
                "It holds the music files of {files}. You won't be able to bring them back.",
                "지운 {songs}곡의 음악 파일이 들어 있습니다. 백업을 지우면 그 곡을 되살릴 수 없습니다."
            ));
        }
        ui.label(tr!(
            "This can't be undone. Nothing on your iPod changes.",
            "지운 백업은 되돌릴 수 없습니다. 아이팟은 바뀌지 않습니다."
        ));
        let delete = theme::primary_button(tr!("Delete", "지우기"));
        theme::modal_buttons(ui, delete, tr!("Cancel", "취소"))
    });
    let (confirmed, cancelled) = modal.inner;
    if confirmed {
        app.delete_backups();
    } else if cancelled || modal.should_close() {
        app.confirm_delete.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_time_of_a_backup() {
        ipod_core::Language::Korean.apply();
        for (name, expected) in [
            (
                "2026-12-25_172120_before-adding",
                Some("2026년 12월 25일 17:21:20"),
            ),
            ("2026-12-25_170030", Some("2026년 12월 25일 17:00:30")),
            ("2026-13-25_170030", None),
            ("2026-12-25_시각없음", None),
            ("내 백업", None),
        ] {
            assert_eq!(format_time(name).as_deref(), expected, "{name}");
        }
    }
}
