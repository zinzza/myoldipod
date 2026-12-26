//! 기기의 DB와 앨범 사진을 PC에 백업하고 되돌린다. 음악 파일은 지울 때만 함께 담는다.

use std::collections::HashSet;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Component, Path, PathBuf};

use serde::{Deserialize, Serialize};
use sha1::{Digest, Sha1};

use crate::device::MUSIC_DIR;
use crate::disk::{self, StoredFile};
use crate::remove::is_song_location;
use crate::{Device, Error, FileContext};

const MANIFEST_NAME: &str = "manifest.json";
const FORMAT_VERSION: u32 = 1;
/// 기기 최상위 폴더 기준. 복원하면 이 폴더들은 백업 당시와 똑같아진다.
const BACKED_UP_DIRS: [&str; 2] = ["iPod_Control/iTunes", "iPod_Control/Artwork"];

/// PC에 저장된 백업 하나.
#[derive(Debug)]
pub struct Backup {
    dir: PathBuf,
    manifest: Manifest,
}

#[derive(Debug, Serialize, Deserialize)]
struct Manifest {
    version: u32,
    device_id: String,
    files: Vec<FileEntry>,
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct FileEntry {
    /// 기기 최상위 폴더 기준 경로. 구분자는 `/`다.
    path: String,
    size: u64,
    sha1: String,
}

/// 복원하면서 바뀐 파일 수.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RestoreReport {
    pub written: usize,
    pub removed: usize,
    pub unchanged: usize,
}

impl Backup {
    /// 기기를 새 폴더 `dir`에 백업한다. 기기에는 쓰지 않는다.
    ///
    /// 곁에 있는 앞 백업과 내용이 같은 파일은 디스크에 한 번만 저장하고 함께 쓴다.
    ///
    /// 도중에 실패하면 `dir`은 만들어지지 않고 `dir.partial`만 남는다.
    pub fn create(device: &Device, dir: &Path) -> Result<Self, Error> {
        Self::create_with_music(device, dir, &[])
    }

    /// 곧 지울 음악 파일도 함께 백업한다. `music`은 `Music` 폴더 기준 경로다.
    pub(crate) fn create_with_music(
        device: &Device,
        dir: &Path,
        music: &[String],
    ) -> Result<Self, Error> {
        if dir.exists() {
            return Err(Error::BackupExists(dir.to_owned()));
        }
        let mut partial = dir.as_os_str().to_owned();
        partial.push(".partial");
        let partial = PathBuf::from(partial);
        fs::create_dir_all(&partial).at(&partial)?;

        let databases = list_files(device.root())?;
        if databases.is_empty() {
            return Err(Error::Format(
                "No database to back up was found on the iPod",
                "기기에서 백업할 DB를 찾지 못했습니다",
            ));
        }
        // 되돌릴 때 DB가 없는 파일을 가리키지 않도록 음악을 앞에 둔다.
        let music = music
            .iter()
            .map(|location| format!("{MUSIC_DIR}/{location}"));
        let mut files = Vec::new();
        for path in music.chain(databases) {
            let (size, sha1) = copy(&device.root().join(&path), &partial.join(&path))?;
            files.push(FileEntry { path, size, sha1 });
        }

        let manifest = Manifest {
            version: FORMAT_VERSION,
            device_id: device_id_text(device),
            files,
        };
        let manifest_path = partial.join(MANIFEST_NAME);
        let json = serde_json::to_vec_pretty(&manifest).map_err(io::Error::from);
        json.and_then(|json| fs::write(&manifest_path, json))
            .at(&manifest_path)?;

        let backup = Self {
            dir: partial.clone(),
            manifest,
        };
        backup.verify()?;
        backup.share_files(dir);
        fs::rename(&partial, dir).at(dir)?;
        Ok(Self {
            dir: dir.to_owned(),
            ..backup
        })
    }

    /// `dir`과 같은 폴더에 있는 앞 백업과 내용이 같은 파일을 합친다.
    ///
    /// 합칠 수 없는 디스크이거나 앞 백업이 손상됐으면 복사한 파일을 그대로 둔다.
    fn share_files(&self, dir: &Path) {
        let previous = dir.parent().and_then(|root| list(root).ok());
        let mut previous = previous.into_iter().flatten();
        let Some(previous) =
            previous.find(|backup| backup.manifest.device_id == self.manifest.device_id)
        else {
            return;
        };
        for file in &self.manifest.files {
            let has_same = previous.manifest.files.contains(file);
            let original = previous.dir.join(&file.path);
            let is_same = |(size, sha1)| size == file.size && sha1 == file.sha1;
            if has_same && hash_file(&original).is_ok_and(is_same) {
                let _ = disk::share(&original, &self.dir.join(&file.path));
            }
        }
    }

    pub fn open(dir: &Path) -> Result<Self, Error> {
        let path = dir.join(MANIFEST_NAME);
        let manifest: Manifest = serde_json::from_slice(&fs::read(&path).at(&path)?)
            .map_err(|_| Error::BackupDamaged { path: path.clone() })?;
        if manifest.version != FORMAT_VERSION {
            return Err(Error::Format(
                "This backup format is not supported",
                "지원하지 않는 백업 형식입니다",
            ));
        }
        // 손상되거나 조작된 목록이 백업 대상 밖의 파일을 건드리지 못하게 한다.
        if manifest.files.is_empty() || !manifest.files.iter().all(|file| is_backed_up(&file.path))
        {
            return Err(Error::BackupDamaged { path });
        }
        Ok(Self {
            dir: dir.to_owned(),
            manifest,
        })
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// 이 기기에서 만든 백업인지.
    pub fn is_for(&self, device: &Device) -> bool {
        self.manifest.device_id == device_id_text(device)
    }

    pub fn file_count(&self) -> usize {
        self.manifest.files.len()
    }

    pub fn total_size(&self) -> u64 {
        self.manifest.files.iter().map(|file| file.size).sum()
    }

    /// 디스크에 저장된 파일들. 읽을 수 없는 파일은 뺀다.
    pub fn stored_files(&self) -> Vec<StoredFile> {
        let files = self.manifest.files.iter();
        files
            .filter_map(|file| StoredFile::read(&self.dir.join(&file.path)).ok())
            .collect()
    }

    /// 백업 파일이 모두 있고 백업 당시와 같은지 확인한다.
    pub fn verify(&self) -> Result<(), Error> {
        for file in &self.manifest.files {
            let path = self.dir.join(&file.path);
            if hash_file(&path)? != (file.size, file.sha1.clone()) {
                return Err(Error::BackupDamaged { path });
            }
        }
        Ok(())
    }

    /// 백업에 담긴 음악 파일의 (`Music` 폴더 기준 경로, 크기).
    pub(crate) fn music(&self) -> impl Iterator<Item = (&str, u64)> {
        self.manifest.files.iter().filter_map(|file| {
            let location = file.path.strip_prefix(MUSIC_DIR)?.strip_prefix('/')?;
            Some((location, file.size))
        })
    }

    /// 백업에 담긴 음악 파일의 수.
    pub fn song_count(&self) -> usize {
        self.music().count()
    }

    /// 백업에 담긴 음악 파일 하나를 기기에 되돌린다.
    pub(crate) fn restore_music(&self, device: &Device, location: &str) -> Result<(), Error> {
        let path = format!("{MUSIC_DIR}/{location}");
        install(&self.dir.join(&path), &device.root().join(&path))
    }

    /// 백업을 기기에 되돌린다. DB와 앨범 사진 폴더에 새로 생긴 파일은 지운다.
    ///
    /// 백업 전체를 먼저 검사하므로, 다른 기기의 백업이거나 손상됐으면 아무것도 쓰지 않는다.
    pub fn restore(&self, device: &Device) -> Result<RestoreReport, Error> {
        if !self.is_for(device) {
            return Err(Error::OtherDevice);
        }
        self.verify()?;

        let mut report = RestoreReport {
            written: 0,
            removed: 0,
            unchanged: 0,
        };
        for file in &self.manifest.files {
            let target = device.root().join(&file.path);
            if target.is_file() && hash_file(&target)? == (file.size, file.sha1.clone()) {
                report.unchanged += 1;
                continue;
            }
            install(&self.dir.join(&file.path), &target)?;
            report.written += 1;
        }

        // FAT32는 대소문자를 구분하지 않으므로 이름만 다르게 적힌 같은 파일을 지우지 않게 한다.
        let kept: HashSet<String> = self
            .manifest
            .files
            .iter()
            .map(|file| file.path.to_lowercase())
            .collect();
        for path in list_files(device.root())? {
            if !kept.contains(&path.to_lowercase()) {
                let path = device.root().join(path);
                fs::remove_file(&path).at(&path)?;
                report.removed += 1;
            }
        }
        Ok(report)
    }
}

/// 폴더 `root`에 있는 모든 기기의 백업을 새것부터 나열한다. 읽을 수 없는 폴더는 건너뛴다.
pub(crate) fn list(root: &Path) -> Result<Vec<Backup>, Error> {
    let mut backups = Vec::new();
    for entry in fs::read_dir(root).at(root)? {
        let path = entry.at(root)?.path();
        // 만들다 만 백업은 복원할 수 없다.
        if path.extension().is_some_and(|ending| ending == "partial") {
            continue;
        }
        backups.extend(Backup::open(&path));
    }
    backups.sort_by(|a, b| b.dir.cmp(&a.dir));
    Ok(backups)
}

fn device_id_text(device: &Device) -> String {
    hex(device.id())
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn is_backed_up(path: &str) -> bool {
    if let Some(location) = path.strip_prefix(MUSIC_DIR) {
        return location.strip_prefix('/').is_some_and(is_song_location);
    }
    let normal = |component| matches!(component, Component::Normal(_));
    Path::new(path).components().all(normal)
        && BACKED_UP_DIRS.iter().any(|dir| {
            path.strip_prefix(dir)
                .is_some_and(|rest| rest.len() > 1 && rest.starts_with('/'))
        })
}

/// 백업 대상 폴더 안의 모든 파일을 최상위 폴더 기준 경로로 나열한다.
fn list_files(root: &Path) -> Result<Vec<String>, Error> {
    let mut files = Vec::new();
    let mut pending: Vec<String> = BACKED_UP_DIRS
        .iter()
        .filter(|dir| root.join(dir).is_dir())
        .map(|dir| dir.to_string())
        .collect();
    while let Some(dir) = pending.pop() {
        let full = root.join(&dir);
        for entry in fs::read_dir(&full).at(&full)? {
            let entry = entry.at(&full)?;
            let name = entry.file_name();
            let name = name.to_str().ok_or(Error::Format(
                "A file name could not be read",
                "파일 이름을 읽을 수 없습니다",
            ))?;
            let path = format!("{dir}/{name}");
            if entry.file_type().at(&full)?.is_dir() {
                pending.push(path);
            } else {
                files.push(path);
            }
        }
    }
    files.sort();
    Ok(files)
}

/// 파일을 기기에 쓰고 제대로 써졌는지 확인한다.
///
/// 쓰는 도중 연결이 끊겨도 원래 파일이 반쯤 덮이지 않도록 옆에 쓴 뒤 바꿔 넣는다.
pub(crate) fn install(from: &Path, target: &Path) -> Result<(), Error> {
    let mut temporary = target.as_os_str().to_owned();
    temporary.push(".new");
    let temporary = PathBuf::from(temporary);
    let result = copy(from, &temporary).and_then(|written| {
        if hash_file(&temporary)? != written {
            return Err(Error::WriteMismatch(target.to_owned()));
        }
        fs::rename(&temporary, target).at(target)
    });
    if result.is_err() {
        // 남은 임시 파일은 없어도 되므로 지우지 못해도 원래 오류를 알린다.
        let _ = fs::remove_file(&temporary);
    }
    result
}

/// 파일을 복사해 디스크에 내려쓰고, 읽은 내용의 크기와 SHA1을 돌려준다.
fn copy(from: &Path, to: &Path) -> Result<(u64, String), Error> {
    if let Some(parent) = to.parent() {
        fs::create_dir_all(parent).at(parent)?;
    }
    let mut output = File::create(to).at(to)?;
    let result = read_hashed(from, |chunk| output.write_all(chunk).at(to))?;
    output.sync_all().at(to)?;
    Ok(result)
}

fn hash_file(path: &Path) -> Result<(u64, String), Error> {
    read_hashed(path, |_| Ok(()))
}

fn read_hashed(
    path: &Path,
    mut each: impl FnMut(&[u8]) -> Result<(), Error>,
) -> Result<(u64, String), Error> {
    let mut input = File::open(path).at(path)?;
    let mut buffer = vec![0; 256 * 1024];
    let mut hasher = Sha1::new();
    let mut size = 0;
    loop {
        let read = input.read(&mut buffer).at(path)?;
        if read == 0 {
            return Ok((size, hex(&hasher.finalize())));
        }
        hasher.update(&buffer[..read]);
        each(&buffer[..read])?;
        size += read as u64;
    }
}
