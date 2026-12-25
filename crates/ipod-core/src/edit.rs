//! 기기에 이미 있는 곡의 제목, 아티스트, 앨범을 고친다. 음악 파일의 태그는 그대로 둔다.

use std::collections::BTreeSet;
use std::path::Path;

use crate::change::{Change, MusicFiles};
use crate::library::{self, LIBRARY};
use crate::{Device, Error};

/// 곡에 적을 새 정보. `None`인 칸은 그대로 두고, 빈 글자를 적으면 그 정보를 지운다.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SongEdit {
    /// 제목은 지울 수 없어서 빈 글자면 그대로 둔다.
    pub title: Option<String>,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub album_artist: Option<String>,
}

/// 곡들의 정보를 똑같이 고친다. 먼저 새 폴더 `backup_dir`에 백업하고, 실패하면 되돌린다.
pub fn edit_songs(
    device: &Device,
    songs: &[i64],
    edit: &SongEdit,
    backup_dir: &Path,
) -> Result<(), Error> {
    let songs: BTreeSet<i64> = songs.iter().copied().collect();
    if songs.is_empty() || *edit == SongEdit::default() {
        return Ok(());
    }
    let mut change = Change::begin(device)?;
    change.edit(LIBRARY, |db| {
        library::edit(db, &songs, edit, library::device_now())
    })?;
    let free_space = device.free_space()?;
    change.write(backup_dir, &MusicFiles::default(), free_space, |_| {})
}
