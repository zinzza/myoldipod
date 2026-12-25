//! 아이팟 나노 6세대를 찾고 DB를 다룬다.

use std::io;
use std::path::{Path, PathBuf};

mod backup;
mod device;
mod signature;
#[cfg(windows)]
mod usb;

pub use backup::{Backup, RestoreReport};
pub use device::{Device, SignatureReport};
pub use hashab::DeviceId;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{path}: {source}")]
    File { path: PathBuf, source: io::Error },
    #[error("USB 장치를 조회하지 못했습니다: {0}")]
    Usb(#[source] io::Error),
    #[error("{0}")]
    Format(&'static str),
    #[error("이미 있는 폴더에는 백업할 수 없습니다: {0}")]
    BackupExists(PathBuf),
    #[error("백업이 손상되었습니다: {path}")]
    BackupDamaged { path: PathBuf },
    #[error("다른 아이팟의 백업입니다")]
    OtherDevice,
    #[error("쓴 내용이 원본과 다릅니다: {0}")]
    WriteMismatch(PathBuf),
}

/// 입출력 오류에 파일 경로를 붙인다.
trait FileContext<T> {
    fn at(self, path: &Path) -> Result<T, Error>;
}

impl<T> FileContext<T> for io::Result<T> {
    fn at(self, path: &Path) -> Result<T, Error> {
        self.map_err(|source| Error::File {
            path: path.to_owned(),
            source,
        })
    }
}
