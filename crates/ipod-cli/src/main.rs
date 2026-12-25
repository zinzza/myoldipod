use std::process::ExitCode;

use ipod_core::{Device, Error};

const USAGE: &str = "\
사용법: myoldipod-cli <명령>

명령:
  verify    연결된 아이팟의 DB 서명을 확인한다(읽기 전용)";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let result = match args[..] {
        ["verify"] => verify(),
        _ => {
            eprintln!("{USAGE}");
            return ExitCode::from(2);
        }
    };
    match result {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(error) => {
            eprintln!("오류: {error}");
            ExitCode::FAILURE
        }
    }
}

fn verify() -> Result<bool, Error> {
    let devices = Device::find_all()?;
    if devices.is_empty() {
        eprintln!("연결된 아이팟 나노 6세대를 찾지 못했습니다.");
        return Ok(false);
    }
    let mut all_valid = true;
    for device in devices {
        let report = device.verify_signatures()?;
        println!("아이팟 나노 6세대 ({})", device.root().display());
        println!("  Locations.itdb  {}", verdict(report.locations));
        println!("  iTunesCDB       {}", verdict(report.itunes_cdb));
        all_valid &= report.all_valid();
    }
    Ok(all_valid)
}

fn verdict(valid: bool) -> &'static str {
    if valid {
        "서명 일치"
    } else {
        "서명 불일치"
    }
}
