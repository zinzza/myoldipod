//! 여러 백업이 함께 쓰는 파일과 그 파일이 디스크에서 차지하는 크기.

use std::collections::HashMap;
use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};

/// 디스크에 있는 파일. 폴더 여러 곳에 나와도 `id`가 같으면 하나다.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StoredFile {
    /// (디스크, 디스크 안의 번호).
    id: (u64, u64),
    /// 이 파일이 나오는 곳의 수.
    links: u64,
    size: u64,
}

impl StoredFile {
    #[cfg(windows)]
    pub(crate) fn read(path: &Path) -> io::Result<Self> {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::Storage::FileSystem::{
            BY_HANDLE_FILE_INFORMATION, GetFileInformationByHandle,
        };

        let file = File::open(path)?;
        let mut info = BY_HANDLE_FILE_INFORMATION::default();
        // SAFETY: 핸들은 `file`이 살아 있는 동안 올바르고, `info`는 쓸 수 있는 자리다.
        if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } == 0 {
            return Err(io::Error::last_os_error());
        }
        let join = |high: u32, low: u32| u64::from(high) << 32 | u64::from(low);
        Ok(Self {
            id: (
                info.dwVolumeSerialNumber.into(),
                join(info.nFileIndexHigh, info.nFileIndexLow),
            ),
            links: info.nNumberOfLinks.into(),
            size: join(info.nFileSizeHigh, info.nFileSizeLow),
        })
    }

    #[cfg(not(windows))]
    pub(crate) fn read(path: &Path) -> io::Result<Self> {
        use std::os::unix::fs::MetadataExt;

        let file = File::open(path)?.metadata()?;
        Ok(Self {
            id: (file.dev(), file.ino()),
            links: file.nlink(),
            size: file.size(),
        })
    }
}

/// `files`를 모두 지우면 비는 크기. 다른 곳에도 나오는 파일은 지워도 비지 않는다.
pub fn freed_size<'a>(files: impl IntoIterator<Item = &'a StoredFile>) -> u64 {
    let mut found: HashMap<(u64, u64), (u64, StoredFile)> = HashMap::new();
    for file in files {
        found.entry(file.id).or_insert((0, *file)).0 += 1;
    }
    let freed = found.values().filter(|(count, file)| *count >= file.links);
    freed.map(|(_, file)| file.size).sum()
}

/// `path`를 내용이 같은 `original`과 한 파일로 합친다. 실패하면 `path`는 그대로다.
pub(crate) fn share(original: &Path, path: &Path) -> io::Result<()> {
    let mut link = path.as_os_str().to_owned();
    link.push(".link");
    let link = PathBuf::from(link);
    fs::hard_link(original, &link)?;
    fs::rename(&link, path).inspect_err(|_| {
        let _ = fs::remove_file(&link);
    })
}
