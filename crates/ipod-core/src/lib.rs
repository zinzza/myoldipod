//! 아이팟 나노 6세대를 찾고 DB를 다룬다.

use std::fmt;
use std::io;
use std::path::{Path, PathBuf};

mod add;
mod artwork;
mod backup;
mod change;
mod covers;
mod device;
mod lang;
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
pub use lang::{Language, plural};
pub use list::{Listing, SongEntry, list_songs};
pub use mp3::{Mp3, Tags};
pub use playlist::{Playlist, PlaylistEdit, edit_playlists};
pub use remove::remove_songs;
pub use store::{BackupReason, BackupStore};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    File {
        path: PathBuf,
        source: io::Error,
    },
    Usb(#[source] io::Error),
    /// 다른 프로그램이 아이팟의 파일을 열어 두어 꺼낼 수 없다.
    InUse,
    SongNotFound,
    /// 영어와 한국어 문구.
    Format(&'static str, &'static str),
    BackupExists(PathBuf),
    BackupDamaged {
        path: PathBuf,
    },
    OtherDevice,
    NotMp3(PathBuf),
    Mp3 {
        path: PathBuf,
        source: lofty::error::FileParseError,
    },
    Cover(#[source] image::ImageError),
    Staging(#[source] io::Error),
    Database(#[from] rusqlite::Error),
    RolledBack {
        cause: Box<Error>,
    },
    RollbackFailed {
        cause: Box<Error>,
        rollback: Box<Error>,
        backup: PathBuf,
    },
    NotEnoughSpace {
        needed: u64,
        free: u64,
    },
    WriteMismatch(PathBuf),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let text = match self {
            Self::File { path, source } => format!("{}: {source}", path.display()),
            Self::Usb(error) => trf!(
                "Could not use the USB device: {error}",
                "USB 장치를 쓰지 못했습니다: {error}"
            ),
            Self::InUse => tr!(
                "Another program is using the iPod. Close File Explorer windows and other programs that show it, then try again",
                "다른 프로그램이 아이팟을 쓰고 있습니다. 아이팟을 열어 둔 탐색기 창이나 프로그램을 닫고 다시 눌러 주세요"
            )
            .to_owned(),
            Self::SongNotFound => tr!(
                "This song is not on the iPod. Please reload the list",
                "아이팟에 없는 곡입니다. 목록을 다시 읽어 주세요"
            )
            .to_owned(),
            Self::Format(english, korean) => tr!(*english, *korean).to_owned(),
            Self::BackupExists(path) => {
                let path = path.display();
                trf!(
                    "Cannot back up into an existing folder: {path}",
                    "이미 있는 폴더에는 백업할 수 없습니다: {path}"
                )
            }
            Self::BackupDamaged { path } => {
                let path = path.display();
                trf!(
                    "The backup is damaged: {path}",
                    "백업이 손상되었습니다: {path}"
                )
            }
            Self::OtherDevice => tr!(
                "This backup is from a different iPod",
                "다른 아이팟의 백업입니다"
            )
            .to_owned(),
            Self::NotMp3(path) => {
                let path = path.display();
                trf!(
                    "Not an MP3 file, or its audio could not be read: {path}",
                    "MP3 파일이 아니거나 재생 정보를 읽을 수 없습니다: {path}"
                )
            }
            Self::Mp3 { path, source } => {
                let path = path.display();
                trf!(
                    "{path}: could not read the tags: {source}",
                    "{path}: 태그를 읽지 못했습니다: {source}"
                )
            }
            Self::Cover(error) => trf!(
                "Could not read the picture: {error}",
                "앨범 사진을 읽지 못했습니다: {error}"
            ),
            Self::Staging(error) => trf!(
                "Could not create a temporary folder: {error}",
                "임시 폴더를 만들지 못했습니다: {error}"
            ),
            Self::Database(error) => trf!(
                "Could not process the database: {error}",
                "DB를 처리하지 못했습니다: {error}"
            ),
            Self::RolledBack { cause } => trf!(
                "{cause}\nThe iPod was put back the way it was",
                "{cause}\n기기는 원래 상태로 되돌렸습니다"
            ),
            Self::RollbackFailed {
                cause,
                rollback,
                backup,
            } => {
                let backup = backup.display();
                trf!(
                    "{cause}\nThe iPod could not be put back either: {rollback}\nReconnect the iPod and restore this backup: {backup}",
                    "{cause}\n기기를 되돌리지도 못했습니다: {rollback}\n아이팟을 다시 연결하고 이 백업을 복원하세요: {backup}"
                )
            }
            Self::NotEnoughSpace { needed, free } => {
                let (needed, free) = (needed.div_ceil(1_000_000), free / 1_000_000);
                trf!(
                    "Not enough space on the iPod (needs {needed} MB, {free} MB free)",
                    "아이팟에 남은 공간이 모자랍니다(필요 {needed}MB, 남음 {free}MB)"
                )
            }
            Self::WriteMismatch(path) => {
                let path = path.display();
                trf!(
                    "The written file differs from the original: {path}",
                    "쓴 내용이 원본과 다릅니다: {path}"
                )
            }
        };
        f.write_str(&text)
    }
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
