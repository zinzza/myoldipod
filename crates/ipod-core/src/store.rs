//! 백업들을 모아 두는 PC 폴더.

use std::fs;
use std::path::{Path, PathBuf};

use crate::library::{self, Staged};
use crate::remove::is_song_location;
use crate::{Backup, Device, Error, FileContext, RestoreReport};

/// 백업한 까닭. 폴더 이름 끝에 적는다.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BackupReason {
    /// 사용자가 직접 백업했다.
    Manual,
    Adding,
    Covers,
    Deleting,
    Playlists,
    Restoring,
}

impl BackupReason {
    /// (까닭, 폴더 이름의 끝, v0.2.1까지 쓰던 끝)
    const SUFFIXES: [(Self, &str, &str); 5] = [
        (Self::Adding, "_before-adding", "_추가전"),
        (Self::Covers, "_before-covers", "_사진전"),
        (Self::Deleting, "_before-deleting", "_삭제전"),
        (Self::Playlists, "_before-playlists", "_재생목록전"),
        (Self::Restoring, "_before-restoring", "_복원전"),
    ];

    fn suffix(self) -> &'static str {
        let found = Self::SUFFIXES.iter().find(|(reason, ..)| *reason == self);
        found.map_or("", |(_, suffix, _)| suffix)
    }

    /// 백업 폴더의 이름에서 까닭을 읽는다.
    pub fn of(folder: &str) -> Self {
        let found = Self::SUFFIXES
            .iter()
            .find(|(_, suffix, old)| folder.contains(suffix) || folder.contains(old));
        found.map_or(Self::Manual, |(reason, ..)| *reason)
    }
}

#[derive(Debug, Clone)]
pub struct BackupStore {
    root: PathBuf,
}

impl BackupStore {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    /// 사용자 폴더 아래의 `MyOldIPod/Backups`. 사용자 폴더를 모르면 `None`.
    pub fn in_home() -> Option<Self> {
        let home = std::env::home_dir()?;
        Some(Self::new(home.join("MyOldIPod").join("Backups")))
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// 지금 시각으로 새 백업 폴더의 경로를 정한다. 폴더는 만들지 않는다.
    pub fn new_dir(&self, reason: BackupReason) -> PathBuf {
        let suffix = reason.suffix();
        let now = jiff::ZonedDateTime::now().strftime("%Y-%m-%d_%H%M%S");
        // 1초 안에 두 번 백업해도 겹치지 않게 한다.
        let mut dir = self.root.join(format!("{now}{suffix}"));
        let mut number = 2;
        while dir.exists() {
            dir = self.root.join(format!("{now}{suffix}-{number}"));
            number += 1;
        }
        dir
    }

    /// 이 기기의 백업을 새것부터 나열한다. 읽을 수 없는 폴더는 건너뛴다.
    pub fn list(&self, device: &Device) -> Result<Vec<Backup>, Error> {
        if !self.root.exists() {
            return Ok(Vec::new());
        }
        let mut backups = Vec::new();
        for entry in fs::read_dir(&self.root).at(&self.root)? {
            let path = entry.at(&self.root)?.path();
            // 만들다 만 백업은 복원할 수 없다.
            if path.extension().is_some_and(|ending| ending == "partial") {
                continue;
            }
            if let Ok(backup) = Backup::open(&path)
                && backup.is_for(device)
            {
                backups.push(backup);
            }
        }
        backups.sort_by(|a, b| b.dir().cmp(a.dir()));
        Ok(backups)
    }

    /// 백업을 기기에 되돌린다.
    ///
    /// 백업 뒤에 지운 곡의 음악 파일은 그 곡을 지울 때 만든 백업에서 찾아 함께 되돌린다.
    pub fn restore(&self, backup: &Backup, device: &Device) -> Result<RestoreReport, Error> {
        if !backup.is_for(device) {
            return Err(Error::OtherDevice);
        }
        backup.verify()?;
        let staging = tempfile::tempdir().map_err(Error::Staging)?;
        let backed_up = Device::new(backup.dir(), *device.id());
        let db = Staged::copy_from(&backed_up, staging.path())?.open(library::LOCATIONS)?;
        let mut statement =
            db.prepare("SELECT location, file_size FROM location WHERE location IS NOT NULL")?;
        let songs: Vec<(String, i64)> = statement
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<Result<_, _>>()?;
        let missing: Vec<_> = songs
            .into_iter()
            .filter(|(location, _)| {
                is_song_location(location) && !device.music_dir().join(location).exists()
            })
            .collect();

        let mut restored = 0;
        if !missing.is_empty() {
            let others = self.list(device)?;
            for (location, size) in missing {
                let saved = (location.as_str(), size as u64);
                let source = others
                    .iter()
                    .find(|other| other.music().any(|song| song == saved));
                if let Some(source) = source {
                    source.restore_music(device, &location)?;
                    restored += 1;
                }
            }
        }
        let mut report = backup.restore(device)?;
        report.written += restored;
        Ok(report)
    }
}
