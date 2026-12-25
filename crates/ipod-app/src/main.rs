//! MyOldIPod: 아이팟 나노 6세대에 음악과 앨범 사진을 넣는 앱.

// 배포용 빌드에서는 검은 명령줄 창을 함께 띄우지 않는다.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod add_view;
mod app;
mod backup_view;
mod covers;
mod keys;
mod library_view;
mod picker;
mod playback;
mod playlist_view;
mod playlists;
mod queue;
mod selection;
mod settings;
mod tag_view;
#[cfg(test)]
mod tests;
mod theme;
mod work;

use std::error::Error;

use eframe::egui;
use ipod_core::{BackupStore, Cover, Device, Language, tr};

const ICON: &[u8] = include_bytes!("../../../assets/icon.png");

fn copied_image() -> Option<Cover> {
    let image = arboard::Clipboard::new().ok()?.get_image().ok()?;
    let (width, height) = (image.width.try_into().ok()?, image.height.try_into().ok()?);
    Cover::from_rgba(width, height, image.bytes.into_owned())
}

fn main() -> Result<(), Box<dyn Error>> {
    Language::of_system().apply();
    let backups = BackupStore::in_home().ok_or(tr!(
        "The user folder was not found",
        "사용자 폴더를 찾지 못했습니다"
    ))?;
    let services = work::Services {
        settings: settings::SettingsFile::new(backups.root().with_file_name("settings.json")),
        find_devices: Box::new(Device::find_all),
        eject: Box::new(Device::eject),
        backups,
        covers: covers::CoverSearch::online(),
        clipboard: Box::new(copied_image),
        speaker: Box::new(playback::play_on_speaker),
    };
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("MyOldIPod")
            .with_icon(eframe::icon_data::from_png_bytes(ICON)?)
            .with_inner_size([1180.0, 760.0])
            .with_min_inner_size([900.0, 600.0]),
        ..Default::default()
    };
    eframe::run_native(
        "MyOldIPod",
        options,
        Box::new(|creation| {
            let app = app::App::new(&creation.egui_ctx, services);
            Ok(Box::new(app))
        }),
    )?;
    Ok(())
}
