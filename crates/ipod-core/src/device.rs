use std::fs;
use std::path::{Path, PathBuf};

use crate::{DeviceId, Error, FileContext, signature};

/// 연결된 아이팟 한 대.
#[derive(Debug, Clone)]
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

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub(crate) fn id(&self) -> &DeviceId {
        &self.id
    }

    /// 기기에 있는 DB 서명을 확인한다. 아이팟에는 아무것도 쓰지 않는다.
    pub fn verify_signatures(&self) -> Result<SignatureReport, Error> {
        let itunes = self.root.join("iPod_Control").join("iTunes");
        let library = itunes.join("iTunes Library.itlp");
        Ok(SignatureReport {
            locations: signature::verify_locations(
                &read(&library.join("Locations.itdb"))?,
                &read(&library.join("Locations.itdb.cbk"))?,
                &self.id,
            )?,
            itunes_cdb: signature::verify_itunes_cdb(&read(&itunes.join("iTunesCDB"))?, &self.id)?,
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
