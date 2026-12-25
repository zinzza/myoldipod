//! 기기에 있는 곡을 PC에 저장한다. 기기의 파일은 읽기만 한다.

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use crate::list::SongEntry;
use crate::remove::is_song_location;
use crate::{Device, Error, FileContext};

/// 파일 이름의 최대 글자 수. 폴더까지 합친 Windows의 경로는 260자를 넘지 않아야 한다.
const MAX_NAME: usize = 120;

/// PC에 저장한 결과.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Exported {
    /// 새로 저장한 곡 수.
    pub saved: usize,
    /// 똑같은 파일이 이미 있던 곡 수.
    pub existing: usize,
    /// 아이팟에 음악 파일이 없는 곡 수.
    pub missing: usize,
}

/// 곡들을 PC의 폴더 `folder`에 "아티스트 - 제목" 이름으로 저장한다. 이미 있는 파일은 덮어쓰지 않는다.
///
/// 곡마다 저장하기 전에 `progress`를 부른다.
pub fn export_songs(
    device: &Device,
    songs: &[&SongEntry],
    folder: &Path,
    mut progress: impl FnMut(usize, &SongEntry),
) -> Result<Exported, Error> {
    let mut exported = Exported::default();
    for (index, song) in songs.iter().enumerate() {
        progress(index, song);
        let source = device.music_dir().join(&song.location);
        if !is_song_location(&song.location) || !source.is_file() {
            exported.missing += 1;
            continue;
        }
        let contents = fs::read(&source).at(&source)?;
        let extension = source.extension().unwrap_or_default().to_string_lossy();
        match save(folder, &file_stem(song), &extension, &contents)? {
            true => exported.saved += 1,
            false => exported.existing += 1,
        }
    }
    Ok(exported)
}

/// 겹치지 않는 이름으로 저장한다. 똑같은 파일이 이미 있으면 저장하지 않고 `false`를 돌려준다.
fn save(folder: &Path, stem: &str, extension: &str, contents: &[u8]) -> Result<bool, Error> {
    for number in 1.. {
        let name = match number {
            1 => format!("{stem}.{extension}"),
            _ => format!("{stem} ({number}).{extension}"),
        };
        let path: PathBuf = folder.join(name);
        let mut file = match fs::File::create_new(&path) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                let length = fs::metadata(&path).at(&path)?.len();
                if length == contents.len() as u64 && fs::read(&path).at(&path)? == contents {
                    return Ok(false);
                }
                continue;
            }
            Err(error) => return Err(error).at(&path),
        };
        if let Err(error) = file.write_all(contents).and_then(|()| file.sync_all()) {
            // 쓰다 만 파일을 온전한 곡으로 알지 않게 지운다.
            drop(file);
            let _ = fs::remove_file(&path);
            return Err(error).at(&path);
        }
        return Ok(true);
    }
    unreachable!("번호는 끝나지 않는다")
}

/// Windows에서 쓸 수 있는 파일 이름. 확장자는 뺀다.
fn file_stem(song: &SongEntry) -> String {
    let name = match song.artist.as_deref().map(str::trim) {
        Some(artist) if !artist.is_empty() => format!("{artist} - {}", song.title),
        _ => song.title.clone(),
    };
    let allowed = name.chars().map(|c| match c {
        '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => '_',
        c if c.is_control() => '_',
        c => c,
    });
    let name: String = allowed.take(MAX_NAME).collect();
    let name = name.trim().trim_end_matches(['.', ' ']);
    let device_name = name.split('.').next().unwrap_or_default().trim_end();
    let is_reserved = ["CON", "PRN", "AUX", "NUL"]
        .iter()
        .any(|reserved| device_name.eq_ignore_ascii_case(reserved))
        || (device_name.len() == 4
            && device_name.is_char_boundary(3)
            && ["COM", "LPT"].contains(&&device_name[..3].to_uppercase()[..])
            && device_name.ends_with(|c: char| c.is_ascii_digit()));
    match name {
        "" => "_".to_owned(),
        name if is_reserved => format!("_{name}"),
        name => name.to_owned(),
    }
}
