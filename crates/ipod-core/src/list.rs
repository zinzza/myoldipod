//! 기기에 들어 있는 곡을 나열한다. 기기에는 쓰지 않는다.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::Path;
use std::sync::Arc;

use rusqlite::Connection;

use crate::artwork::{self, Thumbnail};
use crate::library::{self, Staged};
use crate::playlist::{self, Playlist};
use crate::{Device, Error, FileContext};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SongEntry {
    /// 기기 안에서 곡을 가리키는 번호.
    pub id: i64,
    pub title: String,
    pub artist: Option<String>,
    pub album: Option<String>,
    /// 이름과 앨범 아티스트가 모두 같은 곡끼리 같다.
    pub album_id: i64,
    pub duration_ms: u64,
    pub has_artwork: bool,
    pub file_size: u64,
    /// `Music` 폴더 기준 경로.
    pub location: String,
    /// DB에는 있지만 음악 파일이 없으면 `false`.
    pub file_exists: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listing {
    /// 기기가 보여 주는 제목 순서.
    pub songs: Vec<SongEntry>,
    /// 기기가 보여 주는 아티스트 순서로 놓은 곡 번호. 앨범 안에서는 트랙 순서다.
    pub by_artist: Vec<i64>,
    /// 기기가 보여 주는 앨범 순서로 놓은 곡 번호. 앨범 안에서는 트랙 순서다.
    pub by_album: Vec<i64>,
    /// 사진이 있는 곡의 작은 앨범 사진. 열쇠는 곡 번호다.
    pub thumbnails: HashMap<i64, Arc<Thumbnail>>,
    /// 기기가 보여 주는 재생목록. 이름 순서다.
    pub playlists: Vec<Playlist>,
    /// 음악 폴더에 있지만 DB에 없어서 기기에 보이지 않는 파일.
    pub unlisted_files: Vec<String>,
}

pub fn list_songs(device: &Device) -> Result<Listing, Error> {
    let files = music_files(&device.music_dir())?;
    // FAT32는 대소문자를 구분하지 않는다.
    let existing: HashSet<String> = files.iter().map(|file| file.to_lowercase()).collect();

    let staging = tempfile::tempdir().map_err(Error::Staging)?;
    let staged = Staged::copy_from(device, staging.path())?;
    let db = staged.open(library::LIBRARY)?;
    let locations = staged.path(library::LOCATIONS);
    db.execute(
        "ATTACH ? AS locations",
        [locations.to_string_lossy().as_ref()],
    )?;
    let mut statement = db.prepare(
        "SELECT item.title, item.artist, item.album, item.total_time_ms, item.artwork_status,
                location.file_size, location.location, item.pid,
                item.album_pid
         FROM item LEFT JOIN locations.location ON location.item_pid = item.pid
         ORDER BY item.title_order, item.physical_order",
    )?;
    let songs = statement
        .query_map([], |row| {
            let location: String = row.get::<_, Option<String>>(6)?.unwrap_or_default();
            Ok(SongEntry {
                id: row.get(7)?,
                album_id: row.get(8)?,
                title: row.get::<_, Option<String>>(0)?.unwrap_or_default(),
                artist: row.get(1)?,
                album: row.get(2)?,
                duration_ms: row.get::<_, f64>(3)? as u64,
                has_artwork: row.get::<_, Option<i64>>(4)? == Some(1),
                file_size: row.get::<_, Option<i64>>(5)?.unwrap_or(0) as u64,
                file_exists: existing.contains(&location.to_lowercase()),
                location,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;

    let listed: HashSet<String> = songs
        .iter()
        .map(|song| song.location.to_lowercase())
        .collect();
    let unlisted_files = files
        .into_iter()
        .filter(|file| !listed.contains(&file.to_lowercase()))
        .collect();
    // 이름이 같은 다른 앨범은 아티스트 순서로 놓고 곡이 섞이지 않게 한다.
    let in_order = |first: &str| -> Result<Vec<i64>, Error> {
        let mut statement = db.prepare(&format!(
            "SELECT pid FROM item ORDER BY {first}, album_order,
                 MIN(artist_order) OVER (PARTITION BY album_pid), album_pid,
                 disc_number, track_number, title_order, physical_order"
        ))?;
        let songs = statement.query_map([], |row| row.get(0))?;
        Ok(songs.collect::<Result<_, _>>()?)
    };
    Ok(Listing {
        songs,
        by_artist: in_order("artist_order")?,
        by_album: in_order("album_order")?,
        // 사진을 읽지 못해도 곡 목록은 보여 준다.
        thumbnails: thumbnails(device, &db).unwrap_or_default(),
        playlists: playlist::read(&db)?,
        unlisted_files,
    })
}

fn thumbnails(device: &Device, db: &Connection) -> Result<HashMap<i64, Arc<Thumbnail>>, Error> {
    let read = |name: &str| {
        let path = device.artwork_dir().join(name);
        fs::read(&path).at(&path)
    };
    let images = artwork::thumbnails(&read("ArtworkDB")?, read)?;
    let mut statement = db.prepare(
        "SELECT pid, artwork_cache_id FROM item WHERE artwork_status = 1 AND artwork_cache_id > 0",
    )?;
    let songs = statement
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<Result<Vec<(i64, u32)>, _>>()?;
    let songs = songs.into_iter();
    Ok(songs
        .filter_map(|(song, image)| Some((song, images.get(&image)?.clone())))
        .collect())
}

/// `Music/F00/ABCD.mp3`처럼 한 단계 아래에 있는 파일들을 `F00/ABCD.mp3` 꼴로 나열한다.
fn music_files(music: &Path) -> Result<Vec<String>, Error> {
    let mut files = Vec::new();
    for folder in fs::read_dir(music).at(music)? {
        let folder = folder.at(music)?.path();
        if !folder.is_dir() {
            continue;
        }
        let folder_name = folder.file_name().unwrap_or_default().to_string_lossy();
        for file in fs::read_dir(&folder).at(&folder)? {
            let file = file.at(&folder)?;
            if file.file_type().at(&folder)?.is_file() {
                files.push(format!(
                    "{folder_name}/{}",
                    file.file_name().to_string_lossy()
                ));
            }
        }
    }
    files.sort();
    Ok(files)
}
