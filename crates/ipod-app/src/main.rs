//! MyOldIpod: 아이팟 나노 6세대에 MP3와 앨범 사진을 넣는 앱.

// 배포용 빌드에서는 검은 명령줄 창을 함께 띄우지 않는다.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod add_view;
mod app;
mod backup_view;
mod covers;
mod library_view;
mod picker;
mod playlist_view;
mod playlists;
mod queue;
mod selection;
#[cfg(test)]
mod tests;
mod theme;
mod work;

use std::error::Error;

use eframe::egui;
use ipod_core::{BackupStore, Device};

const ICON: &[u8] = include_bytes!("../../../assets/icon.png");

fn main() -> Result<(), Box<dyn Error>> {
    let services = work::Services {
        find_devices: Box::new(Device::find_all),
        backups: BackupStore::in_home().ok_or("사용자 폴더를 찾지 못했습니다")?,
        covers: covers::CoverSearch::online(),
    };
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("MyOldIpod")
            .with_icon(eframe::icon_data::from_png_bytes(ICON)?)
            .with_inner_size([1080.0, 720.0])
            .with_min_inner_size([820.0, 560.0]),
        ..Default::default()
    };
    eframe::run_native(
        "MyOldIpod",
        options,
        Box::new(|creation| Ok(Box::new(app::App::new(&creation.egui_ctx, services)))),
    )?;
    Ok(())
}
