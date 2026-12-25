use std::env;
use std::error::Error;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use ipod_core::{Backup, Device};

type Result<T> = std::result::Result<T, Box<dyn Error>>;

const USAGE: &str = "\
사용법: myoldipod-cli <명령>

명령:
  verify              아이팟의 DB 서명을 확인한다(읽기 전용)
  backup [폴더]       DB와 앨범 사진을 PC에 백업한다(읽기 전용)
                      폴더를 생략하면 사용자 폴더의 MyOldIpod\\Backups 아래에 만든다
  restore <백업 폴더> 백업한 상태로 아이팟을 되돌린다";

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let result = match args[..] {
        ["verify"] => verify(),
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
