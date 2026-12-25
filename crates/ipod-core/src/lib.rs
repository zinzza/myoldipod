//! 아이팟 나노 6세대를 찾고 DB를 다룬다.

use std::io;
use std::path::{Path, PathBuf};

mod add;
mod artwork;
mod backup;
mod change;
mod covers;
mod device;
mod library;
mod list;
mod mp3;
mod playlist;
mod remove;
mod signature;
mod sort;
mod store;
#[cfg(any(test, feature = "testing"))]
pub mod testing;
#[cfg(windows)]
mod usb;

pub use add::{AddedSong, Progress, SongToAdd, add_songs};
pub use artwork::{Cover, Thumbnail};
pub use backup::{Backup, RestoreReport};
pub use covers::{embedded_cover, set_covers};
pub use device::{Device, SignatureReport};
pub use hashab::DeviceId;
pub use list::{Listing, SongEntry, list_songs};
pub use mp3::{Mp3, Tags};
pub use playlist::{Playlist, PlaylistEdit, edit_playlists};
pub use remove::remove_songs;
pub use store::BackupStore;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{path}: {source}")]
    File { path: PathBuf, source: io::Error },
    #[error("USB 장치를 조회하지 못했습니다: {0}")]
    Usb(#[source] io::Error),
    #[error("아이팟에 없는 곡입니다. 목록을 다시 읽어 주세요")]
    SongNotFound,
    #[error("{0}")]
    Format(&'static str),
    #[error("이미 있는 폴더에는 백업할 수 없습니다: {0}")]
    BackupExists(PathBuf),
    #[error("백업이 손상되었습니다: {path}")]
    BackupDamaged { path: PathBuf },
    #[error("다른 아이팟의 백업입니다")]
    OtherDevice,
    #[error("MP3 파일이 아니거나 재생 정보를 읽을 수 없습니다: {0}")]
    NotMp3(PathBuf),
    #[error("{path}: 태그를 읽지 못했습니다: {source}")]
    Mp3 {
        path: PathBuf,
        source: lofty::error::FileParseError,
    },
    #[error("앨범 사진을 읽지 못했습니다: {0}")]
    Cover(#[source] image::ImageError),
    #[error("임시 폴더를 만들지 못했습니다: {0}")]
    Staging(#[source] io::Error),
    #[error("DB를 처리하지 못했습니다: {0}")]
    Database(#[from] rusqlite::Error),
    #[error("{cause}\n기기는 원래 상태로 되돌렸습니다")]
    RolledBack { cause: Box<Error> },
    #[error(
        "{cause}\n기기를 되돌리지도 못했습니다: {rollback}\n아이팟을 다시 연결하고 이 백업을 복원하세요: {backup}"
    )]
    RollbackFailed {
        cause: Box<Error>,
        rollback: Box<Error>,
        backup: PathBuf,
    },
    #[error(
        "아이팟에 남은 공간이 모자랍니다(필요 {}MB, 남음 {}MB)",
        needed.div_ceil(1_000_000),
        free / 1_000_000
    )]
    NotEnoughSpace { needed: u64, free: u64 },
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

#[cfg(test)]
mod tests;
