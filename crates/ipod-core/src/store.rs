//! 백업들을 모아 두는 PC 폴더.

use std::fs;
use std::path::{Path, PathBuf};

use crate::{Backup, Device, Error, FileContext};

#[derive(Debug, Clone)]
pub struct BackupStore {
    root: PathBuf,
}

impl BackupStore {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    /// 사용자 폴더 아래의 `MyOldIpod/Backups`. 사용자 폴더를 모르면 `None`.
    pub fn in_home() -> Option<Self> {
        let home = std::env::home_dir()?;
        Some(Self::new(home.join("MyOldIpod").join("Backups")))
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// 지금 시각으로 새 백업 폴더의 경로를 정한다. 폴더는 만들지 않는다.
    pub fn new_dir(&self, suffix: &str) -> PathBuf {
        let now = jiff::ZonedDateTime::now().strftime("%Y-%m-%d_%H%M%S");
        self.root.join(format!("{now}{suffix}"))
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
}
