//! 곡 추가와 목록을 가짜 기기에서, 그리고 실제 기기 백업의 사본에서 확인한다.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use lofty::picture::{MimeType, Picture, PictureType};
use lofty::tag::{Accessor, ItemKey, Tag};
use rusqlite::Connection;
use tempfile::TempDir;

use crate::add::add_songs_within;
use crate::artwork::tests::png;
use crate::sort::sort_key;
use crate::testing::{empty_nano, write_mp3};
use crate::{
    AddedSong, BackupStore, Cover, Device, DeviceId, Error, Mp3, Progress, SongToAdd, add_songs,
    list_songs,
};

const ID: DeviceId = [0x00, 0x0a, 0x27, 0x00, 0x12, 0x34, 0x56, 0x78];
const UNKNOWN: i64 = 0xffff_ffff;

struct Fixture {
    temp: TempDir,
    device: Device,
}

impl Fixture {
    /// 곡이 없는 나노 6세대.
    fn new() -> Self {
        let temp = TempDir::new().unwrap();
        let root = temp.path().join("device");
        let device = empty_nano(&root, ID);
        Self { device, temp }
    }

    /// 실제 기기의 백업을 복사해 만든 기기. 음악 파일은 없다.
    fn from_backup(backup: &Path) -> Self {
        let temp = TempDir::new().unwrap();
        let root = temp.path().join("device");
        copy_dir(&backup.join("iPod_Control"), &root.join("iPod_Control"));
        fs::create_dir_all(root.join("iPod_Control/Music/F00")).unwrap();
        let manifest = fs::read_to_string(backup.join("manifest.json")).unwrap();
        let manifest: serde_json::Value = serde_json::from_str(&manifest).unwrap();
        let id = u64::from_str_radix(manifest["device_id"].as_str().unwrap(), 16).unwrap();
        Self {
            device: Device::new(root, id.to_be_bytes()),
            temp,
        }
    }

    fn library(&self, name: &str) -> Connection {
        Connection::open(self.device.library_dir().join(name)).unwrap()
    }

    fn mp3(&self, name: &str, tag: impl FnOnce(&mut Tag)) -> Mp3 {
        let path = self.temp.path().join(name);
        write_mp3(&path, tag);
        Mp3::read(&path).unwrap()
    }

    fn add(&self, mp3: &Mp3, cover: Option<&Cover>) -> Result<AddedSong, Error> {
        let mut added = self.add_all(&[SongToAdd { mp3, cover }])?;
        Ok(added.remove(0))
    }

    fn add_all(&self, songs: &[SongToAdd]) -> Result<Vec<AddedSong>, Error> {
        add_songs(&self.device, songs, &self.new_backup_dir(), |_| {})
    }

    fn new_backup_dir(&self) -> PathBuf {
        let name = format!("backup-{}", rand::random::<u64>());
        self.temp.path().join(name)
    }
}

fn copy_dir(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap() {
        let path = entry.unwrap().path();
        let target = to.join(path.file_name().unwrap());
        if path.is_dir() {
            copy_dir(&path, &target);
        } else {
            fs::copy(&path, target).unwrap();
        }
    }
}

fn contents(dir: &Path, files: &mut BTreeMap<PathBuf, Vec<u8>>) {
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            contents(&path, files);
        } else {
            files.insert(path.clone(), fs::read(path).unwrap());
        }
    }
}

fn song(title: &str, artist: &str, album: &str) -> impl FnOnce(&mut Tag) {
    let (title, artist, album) = (title.to_owned(), artist.to_owned(), album.to_owned());
    move |tag| {
        tag.set_title(title);
        tag.set_artist(artist);
        tag.set_album(album);
    }
}

fn numbers(db: &Connection, sql: &str) -> Vec<i64> {
    let mut statement = db.prepare(sql).unwrap();
    let rows = statement.query_map([], |row| row.get(0)).unwrap();
    rows.map(Result::unwrap).collect()
}

/// 정렬 번호, 참조, 집계가 서로 맞는지 확인한다.
fn assert_consistent(device: &Device) {
    let db = Connection::open(device.library_dir().join("Library.itdb")).unwrap();
    for (what, sql) in [
        (
            "제목",
            "SELECT title_order, sort_title FROM item ORDER BY 1",
        ),
        (
            "아티스트",
            "SELECT artist_order, sort_artist FROM item WHERE artist IS NOT NULL ORDER BY 1",
        ),
        (
            "앨범",
            "SELECT album_order, sort_album FROM item WHERE album IS NOT NULL ORDER BY 1",
        ),
        (
            "앨범 아티스트",
            "SELECT name_order, sort_name FROM artist WHERE name IS NOT NULL AND NOT is_unknown ORDER BY 1",
        ),
        (
            "장르",
            "SELECT i.genre_order, genre FROM item i JOIN genre_map g ON g.id = genre_id WHERE NOT g.is_unknown ORDER BY 1",
        ),
    ] {
        let mut statement = db.prepare(sql).unwrap();
        let rows: Vec<(i64, String)> = statement
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        for pair in rows.windows(2) {
            let (a, b) = (&pair[0], &pair[1]);
            assert_eq!(
                a.0.cmp(&b.0),
                sort_key(&a.1).cmp(&sort_key(&b.1)),
                "{what} 순서: {a:?} {b:?}"
            );
        }
    }
    let mismatches = [
        format!("SELECT COUNT(*) FROM item i JOIN track_artist t ON t.pid = track_artist_pid WHERE name_order <> {UNKNOWN} AND artist_order <> name_order"),
        format!("SELECT COUNT(*) FROM item i JOIN album a ON a.pid = album_pid WHERE name_order <> {UNKNOWN} AND album_order <> name_order"),
        format!("SELECT COUNT(*) FROM item i JOIN artist a ON a.pid = artist_pid WHERE name_order <> {UNKNOWN} AND album_artist_order <> name_order"),
        "SELECT COUNT(*) FROM album a JOIN artist r ON r.pid = artist_pid WHERE a.artist_order <> r.name_order".into(),
        "SELECT COUNT(*) FROM item WHERE artist IS NULL AND artist_order <= (SELECT MAX(artist_order) FROM item WHERE artist IS NOT NULL)".into(),
        "SELECT COUNT(*) FROM item WHERE album IS NULL AND album_order <= (SELECT MAX(album_order) FROM item WHERE album IS NOT NULL)".into(),
        "SELECT COUNT(*) FROM album WHERE item_count <> (SELECT COUNT(*) FROM item WHERE album_pid = album.pid)".into(),
        "SELECT COUNT(*) FROM track_artist WHERE album_count <> (SELECT COUNT(DISTINCT album_pid) FROM item WHERE track_artist_pid = track_artist.pid)".into(),
        "SELECT COUNT(*) FROM genre_map WHERE album_count_calc <> (SELECT COUNT(DISTINCT album_pid) FROM item WHERE genre_id = genre_map.id)".into(),
        "SELECT COUNT(*) FROM item WHERE pid NOT IN (SELECT item_pid FROM avformat_info) OR pid NOT IN (SELECT item_pid FROM item_to_container)".into(),
        "SELECT COUNT(*) FROM item WHERE genre_id NOT IN (SELECT id FROM genre_map) OR composer_pid NOT IN (SELECT pid FROM composer)".into(),
        "SELECT COUNT(*) - COUNT(DISTINCT physical_order) FROM item_to_container".into(),
    ];
    for sql in &mismatches {
        assert_eq!(numbers(&db, sql), [0], "{sql}");
    }
    assert!(device.verify_signatures().unwrap().locations);
}

#[test]
fn adds_songs_in_sorted_order() {
    let fixture = Fixture::new();
    let songs = [
        ("The Middle", "Beta", "Same"),
        ("01 Number", "alpha", "Same"),
        ("가나다", "Gamma", "Other"),
        ("Apple", "The Beta", "Same"),
        ("Middle", "Beta", "Another"),
    ];
    for (i, (title, artist, album)) in songs.iter().enumerate() {
        let mp3 = fixture.mp3(&format!("{i}.mp3"), song(title, artist, album));
        fixture.add(&mp3, None).unwrap();
        assert_consistent(&fixture.device);
    }
    // 아티스트와 앨범을 모르는 곡은 맨 뒤로 간다.
    let untagged = fixture.mp3("untagged.mp3", |_| {});
    fixture.add(&untagged, None).unwrap();
    assert_consistent(&fixture.device);

    let listing = list_songs(&fixture.device).unwrap();
    let titles: Vec<_> = listing.songs.iter().map(|song| &song.title[..]).collect();
    assert_eq!(
        titles,
        [
            "Apple",
            "The Middle",
            "Middle",
            "untagged",
            "가나다",
            "01 Number"
        ]
    );
    assert!(listing.songs.iter().all(|song| song.file_exists));
    assert!(listing.unlisted_files.is_empty());

    let db = fixture.library("Library.itdb");
    // 앨범 이름이 같아도 아티스트가 다르면 다른 앨범이다.
    assert_eq!(
        numbers(&db, "SELECT COUNT(*) FROM album WHERE name = 'Same'"),
        [3]
    );
    let size: u64 = listing.songs.iter().map(|song| song.file_size).sum();
    assert_eq!(
        numbers(&db, "SELECT size FROM track_size_calc"),
        [size as i64]
    );
}

#[test]
fn copies_file_and_artwork() {
    let fixture = Fixture::new();
    let cover = png(300, 300, [0, 255, 0]);
    let mp3 = fixture.mp3("song.mp3", |tag| {
        song("Title", "Artist", "Album")(tag);
        tag.set_track(3);
        tag.insert_text(ItemKey::AlbumArtist, "Various".into());
        let picture = Picture::unchecked(cover.clone())
            .pic_type(PictureType::CoverFront)
            .mime_type(MimeType::Png)
            .build();
        tag.push_picture(picture);
    });
    assert_eq!(mp3.embedded_cover.as_deref(), Some(&cover[..]));
    assert_eq!(mp3.tags.track, 3);

    let cover = Cover::decode(mp3.embedded_cover.as_ref().unwrap()).unwrap();
    for _ in 0..2 {
        let added = fixture.add(&mp3, Some(&cover)).unwrap();
        assert!(added.has_artwork);
        assert_eq!(fs::read(added.path).unwrap(), fs::read(&mp3.path).unwrap());
    }
    assert_consistent(&fixture.device);

    let pixels = fs::read(fixture.device.artwork_dir().join("F1073_1.ithmb")).unwrap();
    assert_eq!(pixels, [0xe0, 0x07].repeat(240 * 240 * 2), "초록 두 장");
    let db = fixture.library("Library.itdb");
    assert_eq!(
        numbers(&db, "SELECT artwork_cache_id FROM item ORDER BY 1"),
        [100, 101]
    );
    assert_eq!(numbers(&db, "SELECT artwork_status FROM item"), [1, 1]);
    assert_eq!(numbers(&db, "SELECT item_count FROM album"), [2]);
    let duration = numbers(&db, "SELECT CAST(total_time_ms AS INTEGER) FROM item")[0];
    assert!((2500..2700).contains(&duration), "{duration}ms");
    let stats = fixture.library("Dynamic.itdb");
    assert_eq!(numbers(&stats, "SELECT COUNT(*) FROM item_stats"), [2]);
}

#[test]
fn adds_many_songs_at_once_sharing_covers() {
    let fixture = Fixture::new();
    let red = Cover::decode(&png(10, 10, [255, 0, 0])).unwrap();
    // 따로 읽었어도 그림이 같으면 같은 표지다.
    let red_again = Cover::decode(&png(10, 10, [255, 0, 0])).unwrap();
    let blue = Cover::decode(&png(10, 10, [0, 0, 255])).unwrap();
    let mp3s = ["C", "A", "D", "B"].map(|title| {
        let album = if title == "D" { "Blue" } else { "Red" };
        fixture.mp3(&format!("{title}.mp3"), song(title, "Artist", album))
    });
    let covers = [Some(&red), Some(&red_again), Some(&blue), None];
    let songs: Vec<_> = mp3s
        .iter()
        .zip(covers)
        .map(|(mp3, cover)| SongToAdd { mp3, cover })
        .collect();
    let mut steps = Vec::new();
    let added = add_songs(
        &fixture.device,
        &songs,
        &fixture.new_backup_dir(),
        |progress| {
            steps.push(match progress {
                Progress::Preparing => "준비".to_owned(),
                Progress::Copying {
                    index,
                    count,
                    title,
                } => format!("{index}/{count} {title}"),
                Progress::Finishing => "마무리".to_owned(),
            })
        },
    )
    .unwrap();
    assert_eq!(
        steps,
        ["준비", "0/4 C", "1/4 A", "2/4 D", "3/4 B", "마무리"]
    );
    let with_artwork: Vec<_> = added.iter().map(|song| song.has_artwork).collect();
    assert_eq!(with_artwork, [true, true, true, false]);
    for (song, mp3) in added.iter().zip(&mp3s) {
        assert_eq!(fs::read(&song.path).unwrap(), fs::read(&mp3.path).unwrap());
    }

    assert_consistent(&fixture.device);
    let listing = list_songs(&fixture.device).unwrap();
    let titles: Vec<_> = listing.songs.iter().map(|song| &song.title[..]).collect();
    assert_eq!(titles, ["A", "B", "C", "D"]);
    let db = fixture.library("Library.itdb");
    assert_eq!(
        numbers(&db, "SELECT artwork_cache_id FROM item ORDER BY title"),
        [100, 0, 100, 101]
    );
    let pixels = fs::read(fixture.device.artwork_dir().join("F1074_1.ithmb")).unwrap();
    assert_eq!(pixels.len(), 50 * 50 * 2 * 2, "사진 두 장");
    // 첫 사진을 쓰는 곡 수.
    let artwork = fs::read(fixture.device.artwork_dir().join("ArtworkDB")).unwrap();
    let image = artwork.windows(4).position(|w| w == b"mhii").unwrap();
    assert_eq!(artwork[image + 0x38], 2);
}

#[test]
fn writes_nothing_when_space_is_short() {
    let fixture = Fixture::new();
    let mp3 = fixture.mp3("song.mp3", song("Title", "Artist", "Album"));
    let songs = [SongToAdd {
        mp3: &mp3,
        cover: None,
    }];
    let mut before = BTreeMap::new();
    contents(fixture.device.root(), &mut before);
    let backup = fixture.new_backup_dir();

    let error = add_songs_within(&fixture.device, &songs, &backup, 100_000, |_| {}).unwrap_err();
    assert!(matches!(error, Error::NotEnoughSpace { .. }), "{error}");
    let mut after = BTreeMap::new();
    contents(fixture.device.root(), &mut after);
    assert!(after == before);
    assert!(!backup.exists());
    assert!(fixture.device.free_space().unwrap() <= fixture.device.total_space().unwrap());
}

#[test]
fn lists_backups_of_this_device_newest_first() {
    let fixture = Fixture::new();
    let store = BackupStore::new(fixture.temp.path().join("backups"));
    assert!(store.list(&fixture.device).unwrap().is_empty());
    let other = Device::new(fixture.device.root(), [1; 8]);
    for (name, device) in [
        ("2026-01-02", &fixture.device),
        ("2026-01-03_수동", &fixture.device),
        ("2026-01-04", &other),
        ("2026-01-05.partial", &fixture.device),
    ] {
        crate::Backup::create(device, &store.root().join(name)).unwrap();
    }
    fs::create_dir(store.root().join("다른 폴더")).unwrap();
    let names: Vec<_> = store
        .list(&fixture.device)
        .unwrap()
        .iter()
        .map(|backup| backup.dir().file_name().unwrap().to_owned())
        .collect();
    assert_eq!(names, ["2026-01-03_수동", "2026-01-02"]);
}

#[test]
fn rolls_back_when_writing_fails() {
    let fixture = Fixture::new();
    let mp3 = fixture.mp3("song.mp3", song("Title", "Artist", "Album"));
    let cover = Cover::decode(&png(10, 10, [9, 9, 9])).unwrap();
    // 임시 파일 자리에 폴더를 두어, 음악과 사진을 쓴 뒤 DB를 쓸 때 실패하게 한다.
    let obstacle = fixture.device.library_dir().join("Dynamic.itdb.new");
    fs::create_dir(&obstacle).unwrap();
    let mut before = BTreeMap::new();
    contents(fixture.device.root(), &mut before);

    let other = fixture.mp3("other.mp3", song("Other", "Artist", "Album"));
    let songs = [&mp3, &other].map(|mp3| SongToAdd {
        mp3,
        cover: Some(&cover),
    });
    let error = fixture.add_all(&songs).unwrap_err();
    assert!(matches!(error, Error::RolledBack { .. }), "{error}");
    let mut after = BTreeMap::new();
    contents(fixture.device.root(), &mut after);
    assert!(after == before, "기기가 처음 상태와 다르다");

    fs::remove_dir(obstacle).unwrap();
    fixture.add(&mp3, Some(&cover)).unwrap();
}

#[test]
fn refuses_a_device_with_a_wrong_signature() {
    let fixture = Fixture::new();
    let mp3 = fixture.mp3("song.mp3", song("Title", "Artist", "Album"));
    let other = Device::new(fixture.device.root(), [1; 8]);
    let backup = fixture.temp.path().join("backup");
    let songs = [SongToAdd {
        mp3: &mp3,
        cover: None,
    }];
    assert!(add_songs(&other, &songs, &backup, |_| {}).is_err());
    assert!(!backup.exists());
}

#[test]
fn rejects_files_that_are_not_mp3() {
    let temp = TempDir::new().unwrap();
    let path = temp.path().join("fake.mp3");
    fs::write(&path, b"not an mp3 file at all").unwrap();
    assert!(Mp3::read(&path).is_err());
    assert!(Cover::decode(b"not an image").is_err());
}

#[test]
fn lists_missing_and_unlisted_files() {
    let fixture = Fixture::new();
    let mp3 = fixture.mp3("song.mp3", song("Title", "Artist", "Album"));
    let added = fixture.add(&mp3, None).unwrap();
    fs::remove_file(added.path).unwrap();
    let stray = fixture.device.music_dir().join("F00/STRAY.mp3");
    fs::write(stray, b"").unwrap();

    let listing = list_songs(&fixture.device).unwrap();
    assert_eq!(listing.songs.len(), 1);
    assert!(!listing.songs[0].file_exists);
    assert_eq!(listing.unlisted_files, ["F00/STRAY.mp3"]);
}

/// 실제 기기의 백업에 곡을 넣어 본다. 사본에만 쓴다.
///
/// `MYOLDIPOD_BACKUP=<백업 폴더> cargo test -- --ignored`
#[test]
#[ignore = "실제 아이팟의 백업이 필요하다"]
fn keeps_existing_songs_of_a_real_backup() {
    let backup = std::env::var("MYOLDIPOD_BACKUP").expect("MYOLDIPOD_BACKUP에 백업 폴더를 적는다");
    let fixture = Fixture::from_backup(Path::new(&backup));
    assert_consistent(&fixture.device);
    let before = rows_without_order(&fixture.library("Library.itdb"));
    let listing = list_songs(&fixture.device).unwrap();
    let mut artwork_before = BTreeMap::new();
    contents(&fixture.device.artwork_dir(), &mut artwork_before);

    let cover = Cover::decode(&png(300, 200, [0, 0, 255])).unwrap();
    let mp3s: Vec<_> = [
        ("Ünïcode – 한글 제목", "가수", "앨범"),
        ("Middle Of The List", "Middle Artist", "Middle Album"),
        ("99. Last", "zz last", "00 last"),
    ]
    .into_iter()
    .enumerate()
    .map(|(i, (title, artist, album))| fixture.mp3(&format!("{i}.mp3"), song(title, artist, album)))
    .collect();
    // 한 곡을 먼저 넣고, 나머지는 한 번에 넣는다.
    fixture.add(&mp3s[0], Some(&cover)).unwrap();
    assert_consistent(&fixture.device);
    let rest: Vec<_> = mp3s[1..]
        .iter()
        .map(|mp3| SongToAdd {
            mp3,
            cover: Some(&cover),
        })
        .collect();
    fixture.add_all(&rest).unwrap();
    assert_consistent(&fixture.device);

    let after = rows_without_order(&fixture.library("Library.itdb"));
    assert_eq!(after.len(), before.len() + 3);
    for (id, row) in &before {
        assert_eq!(after.get(id), Some(row));
    }
    let mut remaining = list_songs(&fixture.device).unwrap().songs;
    remaining.retain(|song| listing.songs.contains(song));
    assert_eq!(remaining, listing.songs, "기존 곡의 순서");
    for (path, old) in &artwork_before {
        if path.extension().is_some() {
            let new = fs::read(path).unwrap();
            assert!(new.starts_with(old) && new.len() > old.len(), "{path:?}");
        }
    }
}

/// 정렬 번호를 뺀 `item`의 모든 열.
fn rows_without_order(db: &Connection) -> BTreeMap<i64, Vec<rusqlite::types::Value>> {
    let mut statement = db.prepare("SELECT * FROM item").unwrap();
    let kept: Vec<usize> = (0..statement.column_count())
        .filter(|&i| {
            let name = statement.column_name(i).unwrap();
            !name.ends_with("_order") || name == "physical_order"
        })
        .collect();
    let rows = statement.query_map([], |row| {
        let values = kept.iter().map(|&i| row.get(i)).collect::<Result<_, _>>()?;
        Ok((row.get("pid")?, values))
    });
    rows.unwrap().map(Result::unwrap).collect()
}
