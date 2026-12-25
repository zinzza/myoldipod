//! 아이팟 나노 6세대를 찾고 DB를 다룬다.

mod device;
mod signature;
#[cfg(windows)]
mod usb;

pub use device::{Device, SignatureReport};
pub use hashab::DeviceId;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{path}: {source}")]
    File {
        path: std::path::PathBuf,
        source: std::io::Error,
    },
    #[error("USB 장치를 조회하지 못했습니다: {0}")]
    Usb(#[source] std::io::Error),
    #[error("{0}")]
    Format(&'static str),
}
