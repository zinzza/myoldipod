//! 곡 목록 DB(`Library`·`Locations`·`Dynamic.itdb`)에 곡을 추가한다. 기기가 아니라 PC의 사본을 고친다.

use std::fs;
use std::path::{Path, PathBuf};

use rusqlite::{Connection, OptionalExtension, Transaction, params};

use crate::device::MUSIC_DIR;
use crate::mp3::Mp3;
use crate::sort::{sort_key, sort_name};
use crate::{Device, Error, FileContext};

/// 이름이 없는 "알 수 없음" 행의 정렬 번호.
const UNKNOWN_ORDER: i64 = 0xffff_ffff;
/// 이름마다 100씩 띄어 적는다. 장르 표만 1씩이다.
const ORDER_STEP: i64 = 100;
/// 'FILE'.
const LOCATION_TYPE_FILE: u32 = u32::from_be_bytes(*b"FILE");
/// 'MP3 '.
const EXTENSION_MP3: u32 = u32::from_be_bytes(*b"MP3 ");

pub(crate) const LIBRARY: &str = "Library.itdb";
pub(crate) const LOCATIONS: &str = "Locations.itdb";
pub(crate) const DYNAMIC: &str = "Dynamic.itdb";

/// DB 사본이 있는 PC 폴더.
pub(crate) struct Staged<'a> {
    dir: &'a Path,
}

/// DB에 넣을 곡.
pub(crate) struct NewSong<'a> {
    pub id: i64,
    pub mp3: &'a Mp3,
    pub file_size: u64,
    /// `Music` 폴더 기준 경로. 예: `F07/ABCD.mp3`
    pub location: &'a str,
    pub artwork: Option<u32>,
    /// 2001년 1월 1일(UTC)부터 센 초.
    pub now: i64,
}

impl<'a> Staged<'a> {
    /// 기기의 DB를 `dir`로 복사한다.
    pub fn copy_from(device: &Device, dir: &'a Path) -> Result<Self, Error> {
        let source = device.library_dir();
        for name in [LIBRARY, LOCATIONS, DYNAMIC] {
            let from = source.join(name);
            // 쓰다 만 변경이 남아 있으면 DB 파일만 복사해서는 내용이 맞지 않는다.
            let journal = source.join(format!("{name}-journal"));
            if fs::metadata(&journal).is_ok_and(|journal| journal.len() > 0) {
                return Err(Error::Format(
                    "아이팟의 DB에 끝나지 않은 변경이 있습니다. 아이팟을 분리해 한 번 켠 뒤 다시 연결해 주세요",
                ));
            }
            fs::copy(&from, dir.join(name)).at(&from)?;
        }
        Ok(Self { dir })
    }

    pub fn path(&self, name: &str) -> PathBuf {
        self.dir.join(name)
    }

    pub fn open(&self, name: &str) -> Result<Connection, Error> {
        Ok(Connection::open(self.path(name))?)
    }

    pub fn add(&self, songs: &[NewSong]) -> Result<(), Error> {
        self.edit(LIBRARY, |db| {
            songs.iter().try_for_each(|song| add_to_library(db, song))
        })?;
        self.edit(LOCATIONS, |db| {
            songs.iter().try_for_each(|song| add_to_locations(db, song))
        })?;
        self.edit(DYNAMIC, |db| {
            for song in songs {
                db.execute(
                    "INSERT INTO item_stats (item_pid, bookmark_time_ms, bookmark_time_ms_common)
                     VALUES (?, 0.0, 0.0)",
                    [song.id],
                )?;
            }
            Ok(())
        })
    }

    fn edit(
        &self,
        name: &str,
        change: impl FnOnce(&Transaction) -> Result<(), Error>,
    ) -> Result<(), Error> {
        let mut connection = self.open(name)?;
        let transaction = connection.transaction()?;
        change(&transaction)?;
        transaction.commit()?;
        let check: String = connection.query_row("PRAGMA integrity_check", [], |row| row.get(0))?;
        if check != "ok" {
            return Err(Error::Format("고친 DB가 올바르지 않습니다"));
        }
        connection.close().map_err(|(_, error)| error)?;
        Ok(())
    }
}

fn add_to_locations(db: &Transaction, song: &NewSong) -> Result<(), Error> {
    let base: i64 = db
        .query_row(
            "SELECT id FROM base_location WHERE path = ?",
            [MUSIC_DIR],
            |row| row.get(0),
        )
        .optional()?
        .ok_or(Error::Format("Locations.itdb에 음악 폴더가 없습니다"))?;
    let kind: Option<i64> = db
        .query_row(
            "SELECT kind_id FROM location WHERE extension = ? LIMIT 1",
            [EXTENSION_MP3],
            |row| row.get(0),
        )
        .optional()?;
    db.execute(
        "INSERT INTO location (item_pid, sub_id, base_location_id, location_type, location,
                               extension, kind_id, date_created, file_size)
         VALUES (?, 0, ?, ?, ?, ?, ?, ?, ?)",
        params![
            song.id,
            base,
            LOCATION_TYPE_FILE,
            song.location,
            EXTENSION_MP3,
            kind.unwrap_or(1),
            song.now,
            song.file_size as i64,
        ],
    )?;
    Ok(())
}

fn add_to_library(db: &Transaction, song: &NewSong) -> Result<(), Error> {
    let tags = &song.mp3.tags;
    let title_order = order_of_title(db, &tags.title)?;
    let track_artist = find_or_add_track_artist(db, tags.artist.as_deref())?;
    let album_artist_name = tags.album_artist.as_deref().or(tags.artist.as_deref());
    let artist = find_or_add_artist(db, album_artist_name)?;
    let album = find_or_add_album(db, tags.album.as_deref(), &artist)?;
    let genre = find_or_add_genre(db, tags.genre.as_deref())?;
    let composer = find_or_add_composer(db, tags.composer.as_deref())?;

    let (playlist, position): (i64, i64) = db.query_row(
        "SELECT primary_container_pid,
                (SELECT COALESCE(MAX(physical_order) + 1, 0) FROM item_to_container
                 WHERE container_pid = primary_container_pid)
         FROM db_info",
        [],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;

    db.execute(
        "INSERT INTO item (pid, media_kind, is_song, is_compilation, date_modified, year,
             artwork_status, artwork_cache_id, total_time_ms,
             track_number, track_count, disc_number, disc_count, relative_volume,
             genre_id, album_pid, artist_pid, composer_pid, track_artist_pid,
             title, artist, album, album_artist, composer,
             sort_title, sort_artist, sort_album, sort_album_artist, sort_composer,
             title_order, artist_order, album_order, genre_order, composer_order,
             album_artist_order, series_name_order, physical_order)
         VALUES (:pid, 1, 1, 0, :now, :year,
             :artwork_status, :artwork, :duration,
             :track, :track_count, :disc, :disc_count, 0,
             :genre_id, :album_pid, :artist_pid, :composer_pid, :track_artist_pid,
             :title, :artist, :album, :album_artist, :composer,
             :sort_title, :sort_artist, :sort_album, :sort_album_artist, :sort_composer,
             :title_order, :artist_order, :album_order, :genre_order, :composer_order,
             :album_artist_order, 100, :position)",
        rusqlite::named_params! {
            ":pid": song.id,
            ":now": song.now,
            ":year": tags.year,
            ":artwork_status": if song.artwork.is_some() { 1 } else { 2 },
            ":artwork": song.artwork.unwrap_or(0),
            ":duration": song.mp3.duration_ms as f64,
            ":track": tags.track,
            ":track_count": tags.track_count,
            ":disc": tags.disc,
            ":disc_count": tags.disc_count,
            ":genre_id": genre.id,
            ":album_pid": album.id,
            ":artist_pid": artist.id,
            ":composer_pid": composer.id,
            ":track_artist_pid": track_artist.id,
            ":title": tags.title,
            ":artist": tags.artist,
            ":album": tags.album,
            ":album_artist": tags.album_artist,
            ":composer": tags.composer,
            ":sort_title": sort_name(&tags.title),
            ":sort_artist": tags.artist.as_deref().map(sort_name),
            ":sort_album": tags.album.as_deref().map(sort_name),
            ":sort_album_artist": tags.album_artist.as_deref().map(sort_name),
            ":sort_composer": tags.composer.as_deref().map(sort_name),
            ":title_order": title_order,
            ":artist_order": item_order(db, "track_artist", &track_artist)?,
            ":album_order": item_order(db, "album", &album)?,
            ":genre_order": order_of_genre(db, tags.genre.as_deref())?,
            ":composer_order": item_order(db, "composer", &composer)?,
            ":album_artist_order": item_order(db, "artist", &artist)?,
            ":position": position,
        },
    )?;

    // MPEG-1은 301, 그보다 낮은 샘플레이트를 쓰는 MPEG-2는 302다.
    let audio_format = if song.mp3.sample_rate >= 32000 {
        301
    } else {
        302
    };
    db.execute(
        "INSERT INTO avformat_info (item_pid, sub_id, audio_format, bit_rate, channels, sample_rate,
             duration, gapless_heuristic_info, gapless_encoding_delay, gapless_encoding_drain,
             gapless_last_frame_resynch, analysis_inhibit_flags, audio_fingerprint,
             volume_normalization_energy)
         VALUES (?, 0, ?, ?, 0, ?, 0, 0, 0, 0, 0, 0, 0, 0)",
        params![
            song.id,
            audio_format,
            song.mp3.bit_rate,
            f64::from(song.mp3.sample_rate),
        ],
    )?;
    db.execute(
        "INSERT INTO item_to_container (item_pid, container_pid, physical_order) VALUES (?, ?, ?)",
        [song.id, playlist, position],
    )?;
    db.execute(
        "UPDATE container SET date_modified = ? WHERE pid = ?",
        [song.now, playlist],
    )?;
    db.execute(
        "UPDATE track_size_calc SET size = size + ? WHERE kind = 'audio'",
        [song.file_size as i64],
    )?;
    if song.artwork.is_some() {
        db.execute(
            "UPDATE album SET artwork_item_pid = ?
             WHERE pid = ? AND is_unknown = 0 AND COALESCE(artwork_item_pid, 0) = 0",
            [song.id, album.id],
        )?;
    }
    refresh_counts(db, &album, &track_artist, &genre)
}

fn refresh_counts(
    db: &Transaction,
    album: &Entry,
    track_artist: &Entry,
    genre: &Entry,
) -> Result<(), Error> {
    db.execute(
        "UPDATE album SET has_songs = 1,
             item_count = (SELECT COUNT(*) FROM item WHERE album_pid = album.pid)
         WHERE pid = ?",
        [album.id],
    )?;
    db.execute(
        "UPDATE track_artist SET has_songs = 1, has_non_compilation_tracks = 1,
             album_count = (SELECT COUNT(DISTINCT album_pid) FROM item
                            WHERE track_artist_pid = track_artist.pid)
         WHERE pid = ?",
        [track_artist.id],
    )?;
    db.execute(
        "UPDATE genre_map SET has_music = 1,
             artist_count_calc = (SELECT COUNT(DISTINCT track_artist_pid) FROM item
                                  WHERE genre_id = genre_map.id),
             album_count_calc = (SELECT COUNT(DISTINCT album_pid) FROM item
                                 WHERE genre_id = genre_map.id)
         WHERE id = ?",
        [genre.id],
    )?;
    Ok(())
}

/// 아티스트·앨범 같은 기준 표의 한 행.
struct Entry {
    id: i64,
    order: i64,
}

/// 정렬 번호를 적는 열 하나.
struct OrderColumn {
    table: &'static str,
    column: &'static str,
}

const fn column(table: &'static str, column: &'static str) -> OrderColumn {
    OrderColumn { table, column }
}

/// `name`이 들어갈 정렬 번호를 구한다. 처음 나오는 이름이면 그 뒤의 번호를 모두 한 칸씩 민다.
///
/// `ordered`는 (번호, 정렬용 이름)을 돌려주는 질의, `columns`는 같은 번호를 쓰는 모든 열이다.
fn insert_order(
    db: &Transaction,
    ordered: &str,
    name: &str,
    step: i64,
    columns: &[OrderColumn],
) -> Result<i64, Error> {
    let key = sort_key(sort_name(name));
    let mut last = 0;
    let mut found = None;
    let mut statement = db.prepare(ordered)?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let (order, existing): (i64, String) = (row.get(0)?, row.get(1)?);
        let existing = sort_key(sort_name(&existing));
        if existing == key {
            return Ok(order);
        }
        if existing > key && found.is_none() {
            found = Some(order);
        }
        last = order;
    }
    drop(rows);

    let order = found.unwrap_or(last + step);
    for OrderColumn { table, column } in columns {
        db.execute(
            &format!(
                "UPDATE {table} SET {column} = {column} + ?1
                 WHERE {column} >= ?2 AND {column} < {UNKNOWN_ORDER}"
            ),
            [step, order],
        )?;
    }
    Ok(order)
}

/// 곡(`item`)에 적는 정렬 번호. "알 수 없음"은 마지막 이름의 다음 번호다.
fn item_order(db: &Transaction, table: &str, entry: &Entry) -> Result<i64, Error> {
    if entry.order != UNKNOWN_ORDER {
        return Ok(entry.order);
    }
    let last: i64 = db.query_row(
        &format!(
            "SELECT COALESCE(MAX(name_order), 0) FROM {table}
             WHERE name IS NOT NULL AND name_order < {UNKNOWN_ORDER}"
        ),
        [],
        |row| row.get(0),
    )?;
    Ok(last + ORDER_STEP)
}

/// 곡에 적는 장르 번호. 장르 표와 달리 대소문자만 다른 장르는 같은 번호를 쓴다.
fn order_of_genre(db: &Transaction, name: Option<&str>) -> Result<i64, Error> {
    if let Some(name) = name {
        return insert_order(
            db,
            "SELECT DISTINCT genre_order, genre FROM
                 (SELECT item.genre_order, genre_map.genre FROM item
                  JOIN genre_map ON genre_map.id = item.genre_id WHERE genre_map.is_unknown = 0)
             ORDER BY genre_order",
            name,
            ORDER_STEP,
            &[column("item", "genre_order")],
        );
    }
    let last: i64 = db.query_row(
        "SELECT COALESCE(MAX(item.genre_order), 0) FROM item
         JOIN genre_map ON genre_map.id = item.genre_id WHERE genre_map.is_unknown = 0",
        [],
        |row| row.get(0),
    )?;
    Ok(last + ORDER_STEP)
}

fn order_of_title(db: &Transaction, title: &str) -> Result<i64, Error> {
    insert_order(
        db,
        "SELECT DISTINCT title_order, sort_title FROM item
         WHERE sort_title IS NOT NULL ORDER BY title_order",
        title,
        ORDER_STEP,
        &[column("item", "title_order")],
    )
}

fn named_rows(table: &str) -> String {
    format!(
        "SELECT DISTINCT name_order, COALESCE(sort_name, name) FROM {table}
         WHERE name IS NOT NULL AND name_order < {UNKNOWN_ORDER} ORDER BY name_order"
    )
}

fn find(
    db: &Transaction,
    sql: &str,
    params: impl rusqlite::Params,
) -> Result<Option<Entry>, Error> {
    let entry = db.query_row(sql, params, |row| {
        Ok(Entry {
            id: row.get(0)?,
            order: row.get(1)?,
        })
    });
    Ok(entry.optional()?)
}

/// 이름을 대소문자 구분 없이 찾는다. SQLite의 `NOCASE`는 영문만 다루지만 한글에는 대소문자가 없다.
fn find_named(db: &Transaction, table: &str, name: &str) -> Result<Option<Entry>, Error> {
    find(
        db,
        &format!(
            "SELECT pid, name_order FROM {table} WHERE name = ? COLLATE NOCASE AND is_unknown = 0"
        ),
        [name],
    )
}

fn find_unknown(db: &Transaction, table: &str) -> Result<Option<Entry>, Error> {
    find(
        db,
        &format!("SELECT pid, name_order FROM {table} WHERE is_unknown = 1"),
        [],
    )
}

fn next_id(db: &Transaction, table: &str, column: &str) -> Result<i64, Error> {
    Ok(db.query_row(
        &format!("SELECT COALESCE(MAX({column}), 0) + 1 FROM {table}"),
        [],
        |row| row.get(0),
    )?)
}

/// 곡의 아티스트. `item.artist_order`와 번호를 함께 쓴다.
fn find_or_add_track_artist(db: &Transaction, name: Option<&str>) -> Result<Entry, Error> {
    let existing = match name {
        Some(name) => find_named(db, "track_artist", name)?,
        None => find_unknown(db, "track_artist")?,
    };
    if let Some(entry) = existing {
        return Ok(entry);
    }
    let order = match name {
        None => UNKNOWN_ORDER,
        Some(name) => insert_order(
            db,
            &named_rows("track_artist"),
            name,
            ORDER_STEP,
            &[
                column("track_artist", "name_order"),
                column("item", "artist_order"),
            ],
        )?,
    };
    let id = next_id(db, "track_artist", "pid")?;
    let label = name.unwrap_or("Unknown Artist");
    db.execute(
        "INSERT INTO track_artist (pid, name, name_order, sort_name, has_songs,
             has_non_compilation_tracks, is_unknown)
         VALUES (?, ?, ?, ?, 1, 1, ?)",
        params![id, label, order, sort_name(label), name.is_none()],
    )?;
    Ok(Entry { id, order })
}

/// 앨범 아티스트. 앨범은 이 아티스트별로 나뉜다.
fn find_or_add_artist(db: &Transaction, name: Option<&str>) -> Result<Entry, Error> {
    let existing = match name {
        Some(name) => find_named(db, "artist", name)?,
        None => find_unknown(db, "artist")?,
    };
    if let Some(entry) = existing {
        db.execute("UPDATE artist SET has_songs = 1 WHERE pid = ?", [entry.id])?;
        return Ok(entry);
    }
    let order = match name {
        None => UNKNOWN_ORDER,
        Some(name) => insert_order(
            db,
            &named_rows("artist"),
            name,
            ORDER_STEP,
            &[
                column("artist", "name_order"),
                column("album", "artist_order"),
                column("item", "album_artist_order"),
            ],
        )?,
    };
    let id = random_id();
    let label = name.unwrap_or("Unknown Artist");
    db.execute(
        "INSERT INTO artist (pid, kind, artwork_status, artwork_album_pid, name, name_order,
             sort_name, is_unknown, has_songs)
         VALUES (?, 2, 0, 0, ?, ?, ?, ?, 1)",
        params![id, label, order, sort_name(label), name.is_none()],
    )?;
    Ok(Entry { id, order })
}

fn find_or_add_album(db: &Transaction, name: Option<&str>, artist: &Entry) -> Result<Entry, Error> {
    let existing = match name {
        Some(name) => find(
            db,
            "SELECT pid, name_order FROM album
             WHERE name = ? COLLATE NOCASE AND artist_pid = ? AND is_unknown = 0",
            params![name, artist.id],
        )?,
        None => find_unknown(db, "album")?,
    };
    if let Some(entry) = existing {
        return Ok(entry);
    }
    let order = match name {
        None => UNKNOWN_ORDER,
        Some(name) => insert_order(
            db,
            &named_rows("album"),
            name,
            ORDER_STEP,
            &[
                column("album", "name_order"),
                column("album", "sort_order"),
                column("item", "album_order"),
            ],
        )?,
    };
    let entry = Entry {
        id: random_id(),
        order,
    };
    db.execute(
        "INSERT INTO album (pid, kind, artwork_status, artwork_item_pid, artist_pid, user_rating,
             name, name_order, all_compilations, season_number, is_unknown, has_songs,
             sort_order, artist_order, sort_name, artist_count_calc)
         VALUES (?, 2, 0, 0, ?, 0, ?, ?, 0, 0, ?, 1, ?, ?, ?, 1)",
        params![
            entry.id,
            artist.id,
            name.unwrap_or("Unknown Album"),
            order,
            name.is_none(),
            item_order(db, "album", &entry)?,
            artist.order,
            name.map(sort_name),
        ],
    )?;
    Ok(entry)
}

fn find_or_add_composer(db: &Transaction, name: Option<&str>) -> Result<Entry, Error> {
    let existing = match name {
        Some(name) => find_named(db, "composer", name)?,
        None => find_unknown(db, "composer")?,
    };
    if let Some(entry) = existing {
        return Ok(entry);
    }
    let order = match name {
        None => UNKNOWN_ORDER,
        Some(name) => insert_order(
            db,
            &named_rows("composer"),
            name,
            ORDER_STEP,
            &[
                column("composer", "name_order"),
                column("item", "composer_order"),
            ],
        )?,
    };
    let id = next_id(db, "composer", "pid")?;
    let label = name.unwrap_or("Unknown Composer");
    db.execute(
        "INSERT INTO composer (pid, name, name_order, sort_name, is_unknown, has_music)
         VALUES (?, ?, ?, ?, ?, 1)",
        params![id, label, order, sort_name(label), name.is_none()],
    )?;
    Ok(Entry { id, order })
}

/// 장르. 다른 표와 달리 대소문자가 다르면 따로 두고, 번호도 이름마다 하나씩 준다.
fn find_or_add_genre(db: &Transaction, name: Option<&str>) -> Result<Entry, Error> {
    let existing = match name {
        Some(name) => find(
            db,
            "SELECT id, genre_order FROM genre_map WHERE genre = ?",
            [name],
        )?,
        None => find(
            db,
            "SELECT id, genre_order FROM genre_map WHERE is_unknown = 1",
            [],
        )?,
    };
    if let Some(entry) = existing {
        return Ok(entry);
    }
    let order = match name {
        None => UNKNOWN_ORDER,
        Some(name) => insert_order(
            db,
            &format!(
                "SELECT genre_order, genre FROM genre_map
                 WHERE genre_order < {UNKNOWN_ORDER} ORDER BY genre_order"
            ),
            name,
            1,
            &[column("genre_map", "genre_order")],
        )?,
    };
    let id = next_id(db, "genre_map", "id")?;
    db.execute(
        "INSERT INTO genre_map (id, genre, genre_order, is_unknown, has_music) VALUES (?, ?, ?, ?, 1)",
        params![id, name.unwrap_or("Unknown Genre"), order, name.is_none()],
    )?;
    Ok(Entry { id, order })
}

pub(crate) fn random_id() -> i64 {
    loop {
        let id = rand::random();
        if id != 0 {
            return id;
        }
    }
}
