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

use std::cell::Cell;
use std::error::Error;
use std::sync::Arc;

use eframe::egui;
use eframe::egui_wgpu::WgpuSetup;
use eframe::wgpu::{Backends, DeviceDescriptor, MemoryHints, PowerPreference};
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
    let services = Cell::new(Some(services));
    let result = run(Backends::from_env().unwrap_or(Backends::VULKAN), &services);
    let not_started = services.take();
    match (result, not_started) {
        // Vulkan을 쓸 수 없는 PC에서는 되는 것을 찾는다.
        (Err(_), Some(services)) => run(Backends::all(), &Cell::new(Some(services)))?,
        (result, _) => result?,
    }
    Ok(())
}

/// 창을 띄우고 닫힐 때까지 기다린다. `services`는 화면을 그릴 준비가 끝나야 가져간다.
///
/// 그리는 방식을 여럿 주면 그래픽 장치마다 드라이버를 모두 불러와 메모리를 더 쓴다.
fn run(backends: Backends, services: &Cell<Option<work::Services>>) -> eframe::Result {
    let mut options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("MyOldIPod")
            .with_icon(eframe::icon_data::from_png_bytes(ICON).expect("앱에 넣은 그림이다"))
            .with_inner_size([1180.0, 760.0])
            .with_min_inner_size([900.0, 600.0]),
        ..Default::default()
    };
    if let WgpuSetup::CreateNew(setup) = &mut options.wgpu_options.wgpu_setup {
        setup.instance_descriptor.backends = backends;
        setup.power_preference = PowerPreference::LowPower;
        let describe = setup.device_descriptor.clone();
        setup.device_descriptor = Arc::new(move |adapter| DeviceDescriptor {
            memory_hints: MemoryHints::MemoryUsage,
            ..describe(adapter)
        });
    }
    eframe::run_native(
        "MyOldIPod",
        options,
        Box::new(|creation| {
            let services = services.take().expect("창은 한 번만 만든다");
            Ok(Box::new(app::App::new(&creation.egui_ctx, services)))
        }),
    )
}
