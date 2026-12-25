use std::env;
use std::error::Error;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use ipod_core::{
    AudioFile, Backup, BackupReason, BackupStore, Cover, Device, Language, SongToAdd, add_songs,
    list_songs, plural, tr, trf,
};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

type Result<T> = std::result::Result<T, Box<dyn Error>>;

const USAGE: &str = "\
Usage: myoldipod-cli <command>

Commands:
  verify              Check the iPod's database signature (read-only)
  list                Show the songs on the iPod (read-only)
  add <song> [--cover <picture>]
                      Add an MP3 or M4A and its cover. Backs up first
                      Without a picture, the one inside the file is used
  backup [folder]     Back up the database and covers to this PC (read-only)
                      Without a folder, backs up to MyOldIPod\\Backups in your user folder
  restore <backup folder>
                      Put the iPod back to the backed-up state";

const USAGE_KOREAN: &str = "\
사용법: myoldipod-cli <명령>

명령:
  verify              아이팟의 DB 서명을 확인한다(읽기 전용)
  list                아이팟에 들어 있는 곡을 보여 준다(읽기 전용)
  add <음악 파일> [--cover <그림>]
                      MP3나 M4A 한 곡과 앨범 사진을 넣는다. 먼저 백업한다
                      그림을 생략하면 파일에 들어 있는 사진을 쓴다
  backup [폴더]       DB와 앨범 사진을 PC에 백업한다(읽기 전용)
                      폴더를 생략하면 사용자 폴더의 MyOldIPod\\Backups 아래에 만든다
  restore <백업 폴더> 백업한 상태로 아이팟을 되돌린다";

fn main() -> ExitCode {
    Language::of_system().apply();
    let args: Vec<String> = env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let result = match args[..] {
        ["verify"] => verify(),
        ["list"] => list(),
        ["add", mp3] => add(Path::new(mp3), None),
        ["add", mp3, "--cover", cover] | ["add", "--cover", cover, mp3] => {
            add(Path::new(mp3), Some(Path::new(cover)))
        }
        ["backup"] => default_backup_dir(BackupReason::Manual).and_then(|dir| backup(&dir)),
        ["backup", dir] => backup(Path::new(dir)),
        ["restore", dir] => restore(Path::new(dir)),
        _ => {
            eprintln!("{}", tr!(USAGE, USAGE_KOREAN));
            return ExitCode::from(2);
        }
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{}: {error}", tr!("Error", "오류"));
            ExitCode::FAILURE
        }
    }
}

fn connected_device() -> Result<Device> {
    let mut devices = Device::find_all()?;
    match devices.len() {
        0 => Err(tr!(
            "No iPod nano (6th generation) is connected",
            "연결된 아이팟 나노 6세대를 찾지 못했습니다"
        )
        .into()),
        1 => Ok(devices.remove(0)),
        _ => Err(tr!(
            "More than one iPod is connected. Leave only one plugged in",
            "아이팟이 여러 대 연결돼 있습니다. 한 대만 남기고 분리해 주세요"
        )
        .into()),
    }
}

fn verify() -> Result<()> {
    let device = connected_device()?;
    let report = device.verify_signatures()?;
    let verdict = |valid| {
        if valid {
            tr!("signature matches", "서명 일치")
        } else {
            tr!("signature does not match", "서명 불일치")
        }
    };
    let root = device.root().display();
    println!(
        "{}",
        trf!(
            "iPod nano (6th generation) ({root})",
            "아이팟 나노 6세대 ({root})"
        )
    );
    println!("  Locations.itdb  {}", verdict(report.locations));
    println!("  iTunesCDB       {}", verdict(report.itunes_cdb));
    if report.all_valid() {
        Ok(())
    } else {
        Err(tr!(
            "A database signature does not match",
            "서명이 맞지 않는 DB가 있습니다"
        )
        .into())
    }
}

fn list() -> Result<()> {
    let listing = list_songs(&connected_device()?)?;
    println!(
        "{} {} {} {} {} {}",
        fit(tr!("Title", "제목"), 40),
        fit(tr!("Artist", "아티스트"), 24),
        fit(tr!("Album", "앨범"), 28),
        fit(tr!("  Time", "  시간"), 6),
        fit(tr!("Art", "사진"), 4),
        tr!("File", "파일"),
    );
    for song in &listing.songs {
        let seconds = song.duration_ms / 1000;
        println!(
            "{} {} {} {:>6} {} {}{}",
            fit(&song.title, 40),
            fit(song.artist.as_deref().unwrap_or("-"), 24),
            fit(song.album.as_deref().unwrap_or("-"), 28),
            format!("{}:{:02}", seconds / 60, seconds % 60),
            fit(
                if song.has_artwork {
                    tr!("yes", "있음")
                } else {
                    "-"
                },
                4
            ),
            song.location,
            if song.file_exists {
                ""
            } else {
                tr!(" (file missing)", " (파일 없음)")
            },
        );
    }

    let songs = &listing.songs;
    let size: u64 = songs.iter().map(|song| song.file_size).sum();
    let with_artwork = songs.iter().filter(|song| song.has_artwork).count();
    let missing = songs.iter().filter(|song| !song.file_exists).count();
    let (count, size) = (songs.len(), size as f64 / 1e6);
    let total = plural(count, "song");
    println!(
        "\n{}",
        trf!(
            "{total}, {size:.1} MB. {with_artwork} with a cover",
            "모두 {count}곡, {size:.1}MB. 앨범 사진이 있는 곡 {with_artwork}곡"
        )
    );
    if missing > 0 {
        let songs = plural(missing, "song");
        println!(
            "{}",
            trf!(
                "{songs} with no music file",
                "음악 파일이 없는 곡 {missing}곡"
            )
        );
    }
    if !listing.unlisted_files.is_empty() {
        println!(
            "{}",
            tr!(
                "Files that are not in the song list and don't show up on the iPod:",
                "곡 목록에 없어 아이팟에 보이지 않는 파일:"
            )
        );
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
    let mp3 = AudioFile::read(path)?;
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
    let has_cover = match cover.is_some() {
        true => tr!("yes", "있음"),
        false => tr!("none", "없음"),
    };
    for (name, value) in [
        (tr!("Title", "제목"), mp3.tags.title.clone()),
        (tr!("Artist", "아티스트"), text(&mp3.tags.artist)),
        (tr!("Album", "앨범"), text(&mp3.tags.album)),
        (tr!("Cover", "앨범 사진"), has_cover.to_owned()),
    ] {
        println!("{} {value}", fit(name, 9));
    }

    let backup_dir = default_backup_dir(BackupReason::Adding)?;
    let song = SongToAdd {
        audio: &mp3,
        cover: cover.as_ref(),
    };
    for added in add_songs(&device, &[song], &backup_dir, |_| {})? {
        println!("{}: {}", tr!("Added", "넣었습니다"), added.path.display());
    }
    println!(
        "{}: {}",
        tr!("Backup made before adding", "넣기 전 백업"),
        backup_dir.display()
    );
    println!("{}", eject_hint());
    Ok(())
}

fn eject_hint() -> &'static str {
    tr!(
        "Safely remove the iPod in Windows before you unplug it.",
        "Windows에서 아이팟을 안전하게 제거한 뒤 분리하세요."
    )
}

fn default_backup_dir(reason: BackupReason) -> Result<PathBuf> {
    Ok(backup_store()?.new_dir(reason))
}

fn backup_store() -> Result<BackupStore> {
    Ok(BackupStore::in_home().ok_or(tr!(
        "Your user folder was not found",
        "사용자 폴더를 찾지 못했습니다"
    ))?)
}

fn backup(dir: &Path) -> Result<()> {
    create_backup(&connected_device()?, dir)
}

fn create_backup(device: &Device, dir: &Path) -> Result<()> {
    let backup = Backup::create(device, dir)?;
    let (dir, count) = (backup.dir().display(), backup.file_count());
    let (files, size) = (plural(count, "file"), backup.total_size() as f64 / 1e6);
    println!(
        "{}",
        trf!(
            "Backed up: {dir} ({files}, {size:.1} MB)",
            "백업했습니다: {dir} (파일 {count}개, {size:.1}MB)"
        )
    );
    Ok(())
}

fn restore(dir: &Path) -> Result<()> {
    let backup = Backup::open(dir)?;
    let device = connected_device()?;
    let root = device.root().display();
    println!(
        "{}",
        trf!(
            "This puts the database and covers on {root} back to the backed-up state. Music files are left alone.",
            "{root}의 DB와 앨범 사진을 백업 당시로 되돌립니다. 음악 파일은 그대로 둡니다."
        )
    );
    println!(
        "{}",
        tr!(
            "The current state is backed up first.",
            "되돌리기 전에 지금 상태를 먼저 백업합니다."
        )
    );
    print!(
        "{}",
        tr!("Type y to continue: ", "계속하려면 y를 입력하세요: ")
    );
    io::stdout().flush()?;
    let mut answer = String::new();
    io::stdin().read_line(&mut answer)?;
    if !answer.trim().eq_ignore_ascii_case("y") {
        println!("{}", tr!("Cancelled.", "취소했습니다."));
        return Ok(());
    }

    create_backup(&device, &default_backup_dir(BackupReason::Restoring)?)?;
    let report = backup_store()?.restore(&backup, &device)?;
    let (written, removed, unchanged) = (report.written, report.removed, report.unchanged);
    println!(
        "{}",
        trf!(
            "Restored: {written} files written, {removed} removed, {unchanged} unchanged",
            "복원했습니다: 쓴 파일 {written}개, 지운 파일 {removed}개, 그대로인 파일 {unchanged}개"
        )
    );
    println!("{}", eject_hint());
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
