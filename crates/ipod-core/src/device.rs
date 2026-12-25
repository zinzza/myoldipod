use std::fs;
use std::path::{Path, PathBuf};

use crate::{DeviceId, Error, FileContext, signature};

/// 음악 폴더. `Locations.itdb`의 `base_location`에도 이렇게 적혀 있다.
pub(crate) const MUSIC_DIR: &str = "iPod_Control/Music";

/// 연결된 아이팟 한 대.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Device {
    root: PathBuf,
    id: DeviceId,
}

impl Device {
    pub fn new(root: impl Into<PathBuf>, id: DeviceId) -> Self {
        Self {
            root: root.into(),
            id,
        }
    }

    /// 연결된 아이팟 나노 6세대를 모두 찾는다.
    #[cfg(windows)]
    pub fn find_all() -> Result<Vec<Self>, Error> {
        let found = crate::usb::find_nano_6g().map_err(Error::Usb)?;
        Ok(found
            .into_iter()
            .map(|device| Self::new(format!(r"{}:\", device.drive), device.id))
            .collect())
    }

    /// 케이블을 뽑아도 되게 아이팟을 Windows에서 떼어 낸다.
    #[cfg(windows)]
    pub fn eject(&self) -> Result<(), Error> {
        let drive = self.root.to_str().and_then(|root| root.chars().next());
        let drive = drive.ok_or_else(|| Error::Usb(std::io::ErrorKind::NotFound.into()))?;
        crate::usb::eject(drive).map_err(|error| match error.kind() {
            std::io::ErrorKind::ResourceBusy => Error::InUse,
            _ => Error::Usb(error),
        })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub(crate) fn id(&self) -> &DeviceId {
        &self.id
    }

    /// 곡 목록 SQLite DB들이 있는 폴더.
    pub(crate) fn library_dir(&self) -> PathBuf {
        self.root.join("iPod_Control/iTunes/iTunes Library.itlp")
    }

    pub(crate) fn artwork_dir(&self) -> PathBuf {
        self.root.join("iPod_Control/Artwork")
    }

    /// 음악 파일이 있는 폴더.
    pub fn music_dir(&self) -> PathBuf {
        self.root.join("iPod_Control").join("Music")
    }

    /// 남은 용량(바이트).
    pub fn free_space(&self) -> Result<u64, Error> {
        fs4::available_space(&self.root).at(&self.root)
    }

    /// 전체 용량(바이트).
    pub fn total_space(&self) -> Result<u64, Error> {
        fs4::total_space(&self.root).at(&self.root)
    }

    /// 기기에 있는 DB 서명을 확인한다. 아이팟에는 아무것도 쓰지 않는다.
    pub fn verify_signatures(&self) -> Result<SignatureReport, Error> {
        let library = self.library_dir();
        let cdb = self.root.join("iPod_Control/iTunes/iTunesCDB");
        Ok(SignatureReport {
            locations: signature::verify_locations(
                &read(&library.join("Locations.itdb"))?,
                &read(&library.join("Locations.itdb.cbk"))?,
                &self.id,
            )?,
            itunes_cdb: signature::verify_itunes_cdb(&read(&cdb)?, &self.id)?,
        })
    }
}

/// 각 DB의 서명이 이 기기에 맞는지.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SignatureReport {
    pub locations: bool,
    pub itunes_cdb: bool,
}

impl SignatureReport {
    pub fn all_valid(&self) -> bool {
        self.locations && self.itunes_cdb
    }
}

fn read(path: &Path) -> Result<Vec<u8>, Error> {
    fs::read(path).at(path)
}
