use std::env;
use std::error::Error;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use ipod_core::{Backup, Cover, Device, Mp3, add_song, list_songs};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

type Result<T> = std::result::Result<T, Box<dyn Error>>;

const USAGE: &str = "\
사용법: myoldipod-cli <명령>

명령:
  verify              아이팟의 DB 서명을 확인한다(읽기 전용)
  list                아이팟에 들어 있는 곡을 보여 준다(읽기 전용)
  add <MP3> [--cover <그림>]
                      MP3 한 곡과 앨범 사진을 넣는다. 먼저 백업한다
                      그림을 생략하면 MP3에 들어 있는 사진을 쓴다
  backup [폴더]       DB와 앨범 사진을 PC에 백업한다(읽기 전용)
                      폴더를 생략하면 사용자 폴더의 MyOldIpod\\Backups 아래에 만든다
  restore <백업 폴더> 백업한 상태로 아이팟을 되돌린다";

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let result = match args[..] {
        ["verify"] => verify(),
        ["list"] => list(),
        ["add", mp3] => add(Path::new(mp3), None),
        ["add", mp3, "--cover", cover] | ["add", "--cover", cover, mp3] => {
            add(Path::new(mp3), Some(Path::new(cover)))
        }
        ["backup"] => default_backup_dir("").and_then(|dir| backup(&dir)),
        ["backup", dir] => backup(Path::new(dir)),
        ["restore", dir] => restore(Path::new(dir)),
        _ => {
            eprintln!("{USAGE}");
            return ExitCode::from(2);
        }
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("오류: {error}");
            ExitCode::FAILURE
        }
    }
}

fn connected_device() -> Result<Device> {
    let mut devices = Device::find_all()?;
    match devices.len() {
        0 => Err("연결된 아이팟 나노 6세대를 찾지 못했습니다".into()),
        1 => Ok(devices.remove(0)),
        _ => Err("아이팟이 여러 대 연결돼 있습니다. 한 대만 남기고 분리해 주세요".into()),
    }
}

fn verify() -> Result<()> {
    let device = connected_device()?;
    let report = device.verify_signatures()?;
    let verdict = |valid| {
        if valid {
            "서명 일치"
        } else {
            "서명 불일치"
        }
    };
    println!("아이팟 나노 6세대 ({})", device.root().display());
    println!("  Locations.itdb  {}", verdict(report.locations));
    println!("  iTunesCDB       {}", verdict(report.itunes_cdb));
    if report.all_valid() {
        Ok(())
    } else {
        Err("서명이 맞지 않는 DB가 있습니다".into())
    }
}

fn list() -> Result<()> {
    let listing = list_songs(&connected_device()?)?;
    println!(
        "{} {} {} {:>6} 사진 파일",
        fit("제목", 40),
        fit("아티스트", 24),
        fit("앨범", 28),
        "시간"
    );
    for song in &listing.songs {
        let seconds = song.duration_ms / 1000;
        println!(
            "{} {} {} {:>6} {} {}{}",
            fit(&song.title, 40),
            fit(song.artist.as_deref().unwrap_or("-"), 24),
            fit(song.album.as_deref().unwrap_or("-"), 28),
            format!("{}:{:02}", seconds / 60, seconds % 60),
            fit(if song.has_artwork { "있음" } else { "-" }, 4),
            song.location,
            if song.file_exists {
                ""
            } else {
                " (파일 없음)"
            },
        );
    }

    let songs = &listing.songs;
    let size: u64 = songs.iter().map(|song| song.file_size).sum();
    let with_artwork = songs.iter().filter(|song| song.has_artwork).count();
    let missing = songs.iter().filter(|song| !song.file_exists).count();
    println!(
        "\n모두 {}곡, {:.1}MB. 앨범 사진이 있는 곡 {with_artwork}곡",
        songs.len(),
        size as f64 / 1e6
    );
    if missing > 0 {
        println!("음악 파일이 없는 곡 {missing}곡");
    }
    if !listing.unlisted_files.is_empty() {
        println!("곡 목록에 없어 아이팟에 보이지 않는 파일:");
        for file in &listing.unlisted_files {
            println!("  {file}");
        }
    }
    Ok(())
}

/// 화면 너비 `width`칸에 맞게 자르거나 공백으로 채운다. 한글은 두 칸을 차지한다.
fn fit(text: &str, width: usize) -> String {
    let mut fitted = String::new();
    let mut used = 0;
    let too_long = text.width() > width;
    let limit = if too_long { width - 1 } else { width };
    for c in text.chars() {
        let char_width = c.width().unwrap_or(0);
        if used + char_width > limit {
            break;
        }
        fitted.push(c);
        used += char_width;
    }
    if too_long {
        fitted.push('…');
        used += 1;
    }
    fitted.push_str(&" ".repeat(width.saturating_sub(used)));
    fitted
}

fn add(path: &Path, cover: Option<&Path>) -> Result<()> {
    let mp3 = Mp3::read(path)?;
    let cover = match (cover, &mp3.embedded_cover) {
        (Some(path), _) => {
            let bytes = fs::read(path).map_err(|error| format!("{}: {error}", path.display()))?;
            Some(Cover::decode(&bytes)?)
        }
        (None, Some(bytes)) => Some(Cover::decode(bytes)?),
        (None, None) => None,
    };
    let device = connected_device()?;

    let text = |value: &Option<String>| value.clone().unwrap_or_else(|| "-".into());
    println!("제목      {}", mp3.tags.title);
    println!("아티스트  {}", text(&mp3.tags.artist));
    println!("앨범      {}", text(&mp3.tags.album));
    println!(
        "앨범 사진 {}",
        if cover.is_some() { "있음" } else { "없음" }
    );

    let backup_dir = default_backup_dir("_추가전")?;
    let added = add_song(&device, &mp3, cover.as_ref(), &backup_dir)?;
    println!("넣었습니다: {}", added.path.display());
    println!("넣기 전 백업: {}", backup_dir.display());
    println!("Windows에서 아이팟을 안전하게 제거한 뒤 분리하세요.");
    Ok(())
}

/// 사용자 폴더 아래의 `MyOldIpod\Backups\<현재 시각><suffix>`.
fn default_backup_dir(suffix: &str) -> Result<PathBuf> {
    let home = env::home_dir().ok_or("사용자 폴더를 찾지 못했습니다")?;
    let name = jiff::ZonedDateTime::now().strftime("%Y-%m-%d_%H%M%S");
    Ok(home
        .join("MyOldIpod")
        .join("Backups")
        .join(format!("{name}{suffix}")))
}

fn backup(dir: &Path) -> Result<()> {
    create_backup(&connected_device()?, dir)
}

fn create_backup(device: &Device, dir: &Path) -> Result<()> {
    let backup = Backup::create(device, dir)?;
    println!(
        "백업했습니다: {} (파일 {}개, {:.1}MB)",
        backup.dir().display(),
        backup.file_count(),
        backup.total_size() as f64 / 1e6
    );
    Ok(())
}

fn restore(dir: &Path) -> Result<()> {
    let backup = Backup::open(dir)?;
    let device = connected_device()?;
    println!(
        "{}의 DB와 앨범 사진을 백업 당시로 되돌립니다. 음악 파일은 그대로 둡니다.",
        device.root().display()
    );
    println!("되돌리기 전에 지금 상태를 먼저 백업합니다.");
    print!("계속하려면 y를 입력하세요: ");
    io::stdout().flush()?;
    let mut answer = String::new();
    io::stdin().read_line(&mut answer)?;
    if !answer.trim().eq_ignore_ascii_case("y") {
        println!("취소했습니다.");
        return Ok(());
    }

    create_backup(&device, &default_backup_dir("_복원전")?)?;
    let report = backup.restore(&device)?;
    println!(
        "복원했습니다: 쓴 파일 {}개, 지운 파일 {}개, 그대로인 파일 {}개",
        report.written, report.removed, report.unchanged
    );
    println!("Windows에서 아이팟을 안전하게 제거한 뒤 분리하세요.");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fits_text_by_screen_width() {
        assert_eq!(fit("abc", 5), "abc  ");
        assert_eq!(fit("한글", 5), "한글 ");
        assert_eq!(fit("한글 제목", 6), "한글 …");
        assert_eq!(fit("한글제목", 6), "한글… ");
    }
}
