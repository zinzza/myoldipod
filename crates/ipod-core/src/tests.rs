//! 곡 추가와 목록을 가짜 기기에서, 그리고 실제 기기 백업의 사본에서 확인한다.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use lofty::picture::{MimeType, Picture, PictureType};
use lofty::tag::{Accessor, ItemKey, Tag};
use rusqlite::Connection;
use tempfile::TempDir;

use crate::add::add_songs_within;
use crate::artwork::tests::png;
use crate::loudness::Loudness;
use crate::sort::sort_key;
use crate::testing::{empty_nano, forget_volumes, nano_from_backup, write_m4a, write_tagged_mp3};
use crate::{
    AddedSong, AudioFile, Backup, BackupReason, BackupStore, Cover, Device, DeviceId, Error,
    Exported, Listing, Playlist, PlaylistEdit, Progress, SongEdit, SongEntry, SongToAdd,
    Unplayable, add_songs, edit_playlists, edit_songs, embedded_cover, export_songs, level_volumes,
    list_songs, remove_songs, set_covers,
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
        let device = nano_from_backup(backup, &root);
        Self { device, temp }
    }

    fn library(&self, name: &str) -> Connection {
        Connection::open(self.device.library_dir().join(name)).unwrap()
    }

    fn mp3(&self, name: &str, tag: impl FnOnce(&mut Tag)) -> AudioFile {
        let path = self.temp.path().join(name);
        write_tagged_mp3(&path, tag);
        AudioFile::read(&path).unwrap()
    }

    fn add(&self, mp3: &AudioFile, cover: Option<&Cover>) -> Result<AddedSong, Error> {
        let mut added = self.add_all(&[SongToAdd { audio: mp3, cover }])?;
        Ok(added.remove(0))
    }

    fn add_all(&self, songs: &[SongToAdd]) -> Result<Vec<AddedSong>, Error> {
        add_songs(&self.device, songs, &self.new_backup_dir(), |_| {})
    }

    /// 제목으로 곡을 찾는다.
    fn song(&self, title: &str) -> SongEntry {
        let songs = list_songs(&self.device).unwrap().songs;
        songs.into_iter().find(|song| song.title == title).unwrap()
    }

    fn ids(&self, titles: &[&str]) -> Vec<i64> {
        titles.iter().map(|title| self.song(title).id).collect()
    }

    /// `Library.itdb`에서 읽는다. 열어 두면 기기에 쓸 수 없으므로 바로 닫는다.
    fn library_numbers(&self, sql: &str) -> Vec<i64> {
        numbers(&self.library("Library.itdb"), sql)
    }

    fn dynamic_numbers(&self, sql: &str) -> Vec<i64> {
        numbers(&self.library("Dynamic.itdb"), sql)
    }

    fn playlists(&self) -> Vec<Playlist> {
        list_songs(&self.device).unwrap().playlists
    }

    fn device_contents(&self) -> BTreeMap<PathBuf, Vec<u8>> {
        let mut files = BTreeMap::new();
        contents(self.device.root(), &mut files);
        files
    }

    /// (`ArtworkDB`의 사진 번호, 쓰는 곡 수)들.
    fn images(&self) -> Vec<(u8, u8)> {
        let database = fs::read(self.device.artwork_dir().join("ArtworkDB")).unwrap();
        let starts = database.windows(4).enumerate();
        starts
            .filter(|(_, magic)| magic == b"mhii")
            .map(|(at, _)| (database[at + 0x10], database[at + 0x38]))
            .collect()
    }

    fn new_backup_dir(&self) -> PathBuf {
        let name = format!("backup-{}", rand::random::<u64>());
        self.temp.path().join(name)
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
        "SELECT COUNT(*) FROM (SELECT physical_order AS a, ROW_NUMBER() OVER (PARTITION BY container_pid ORDER BY physical_order) - 1 AS b FROM item_to_container) WHERE a <> b".into(),
        "SELECT COUNT(*) FROM item i JOIN item_to_container c ON c.item_pid = i.pid AND container_pid = (SELECT primary_container_pid FROM db_info) WHERE i.physical_order <> c.physical_order".into(),
        "SELECT COUNT(*) FROM item_to_container WHERE item_pid NOT IN (SELECT pid FROM item) OR container_pid NOT IN (SELECT pid FROM container)".into(),
        "SELECT COUNT(*) FROM avformat_info WHERE item_pid NOT IN (SELECT pid FROM item)".into(),
        "SELECT COUNT(*) FROM album WHERE artwork_item_pid <> 0 AND artwork_item_pid NOT IN (SELECT pid FROM item)".into(),
    ];
    for sql in &mismatches {
        assert_eq!(numbers(&db, sql), [0], "{sql}");
    }
    // 번호는 실제 기기처럼 빈틈없이 이어진다.
    for (step, columns) in [
        (100, "title_order AS o FROM item"),
        (
            100,
            "artist_order AS o FROM item UNION SELECT name_order FROM track_artist",
        ),
        (
            100,
            "album_artist_order AS o FROM item UNION SELECT name_order FROM artist UNION SELECT artist_order FROM album",
        ),
        (
            100,
            "album_order AS o FROM item UNION SELECT name_order FROM album UNION SELECT sort_order FROM album",
        ),
        (
            100,
            "composer_order AS o FROM item UNION SELECT name_order FROM composer",
        ),
        (100, "genre_order AS o FROM item"),
        (1, "genre_order AS o FROM genre_map"),
    ] {
        let sql =
            format!("SELECT o FROM (SELECT {columns}) WHERE o IS NOT NULL GROUP BY o ORDER BY o");
        let mut orders = numbers(&db, &sql);
        orders.retain(|&order| order != UNKNOWN);
        let expected: Vec<i64> = (1..).map(|i| i * step).take(orders.len()).collect();
        assert_eq!(orders, expected, "{columns}");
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
        .map(|(mp3, cover)| SongToAdd { audio: mp3, cover })
        .collect();
    let mut steps = Vec::new();
    let added = add_songs(
        &fixture.device,
        &songs,
        &fixture.new_backup_dir(),
        |progress| {
            steps.push(match progress {
                Progress::Measuring { done, count } => format!("재기 {done}/{count}"),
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
        [
            "재기 0/4",
            "재기 1/4",
            "재기 2/4",
            "재기 3/4",
            "재기 4/4",
            "준비",
            "0/4 C",
            "1/4 A",
            "2/4 D",
            "3/4 B",
            "마무리"
        ]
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
        audio: &mp3,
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

    // 1초 안에 여러 번 백업해도 이름이 겹치지 않는다.
    for _ in 0..5 {
        crate::Backup::create(&fixture.device, &store.new_dir(BackupReason::Manual)).unwrap();
    }
    assert_eq!(store.list(&fixture.device).unwrap().len(), 7);

    // 맨 처음 백업과 직접 만든 백업, 최근 백업은 정리하지 않는다.
    let backups = store.list(&fixture.device).unwrap();
    assert!(!BackupStore::outdated(&backups).contains(&true));

    let before_adding = store.new_dir(BackupReason::Adding);
    let name = before_adding.file_name().unwrap().to_str().unwrap();
    assert!(name.ends_with("_before-adding"), "{name}");
    for (name, reason) in [
        (name, BackupReason::Adding),
        ("2026-12-25_172120_추가전", BackupReason::Adding),
        ("2026-12-25_172120_재생목록전-2", BackupReason::Playlists),
        ("2026-12-25_170030", BackupReason::Manual),
    ] {
        assert_eq!(BackupReason::of(name), reason, "{name}");
    }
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
        audio: mp3,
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
        audio: &mp3,
        cover: None,
    }];
    assert!(add_songs(&other, &songs, &backup, |_| {}).is_err());
    assert!(!backup.exists());
}

#[test]
fn explains_files_the_ipod_cannot_play() {
    let temp = TempDir::new().unwrap();
    let path = temp.path().join("fake.mp3");
    let reason = |contents: &[u8]| {
        fs::write(&path, contents).unwrap();
        match AudioFile::read(&path) {
            Err(Error::Unplayable { reason, .. }) => reason,
            other => panic!("{other:?}"),
        }
    };
    let tone = include_bytes!("testdata/tone.m4a").to_vec();
    let mut protected = tone.clone();
    let codec = tone.windows(4).position(|name| name == b"mp4a").unwrap();
    protected[codec..codec + 4].copy_from_slice(b"drms");
    for (contents, expected) in [
        (&b"not an mp3 file at all"[..], Unplayable::NotAudio),
        (&tone[..200], Unplayable::NotAudio),
        (include_bytes!("testdata/lossless.m4a"), Unplayable::Codec),
        (&protected, Unplayable::Protected),
    ] {
        assert_eq!(reason(contents), expected);
    }
    let missing = AudioFile::read(&temp.path().join("missing.mp3"));
    assert!(matches!(missing, Err(Error::File { .. })));
    assert!(Cover::decode(b"not an image").is_err());
}

#[test]
fn adds_m4a_files() {
    let fixture = Fixture::new();
    let path = fixture.temp.path().join("tone.m4a");
    write_m4a(&path, "Tone", "Artist", "Album");
    let m4a = AudioFile::read(&path).unwrap();
    assert_eq!(m4a.tags.title, "Tone");
    assert!((1900..2200).contains(&m4a.duration_ms()));
    let mp3 = fixture.mp3("a.mp3", song("A", "Artist", "Album"));
    let songs = [&m4a, &mp3, &m4a].map(|audio| SongToAdd { audio, cover: None });
    let added = fixture.add_all(&songs).unwrap();
    assert_consistent(&fixture.device);
    let extensions = added.iter().map(|song| song.path.extension().unwrap());
    assert_eq!(extensions.collect::<Vec<_>>(), ["m4a", "mp3", "m4a"]);
    assert_eq!(fs::read(&added[0].path).unwrap(), fs::read(&path).unwrap());

    let formats = "SELECT audio_format FROM avformat_info ORDER BY rowid";
    assert_eq!(fixture.library_numbers(formats), [502, 301, 502]);
    let kinds = "SELECT COUNT(*) FROM location_kind_map";
    assert_eq!(fixture.library_numbers(kinds), [2]);
    let locations = fixture.library("Locations.itdb");
    let codes = numbers(
        &locations,
        "SELECT DISTINCT extension FROM location ORDER BY 1",
    );
    assert_eq!(codes, [0x4d34_4120, 0x4d50_3320]);
    let used = numbers(
        &locations,
        "SELECT DISTINCT kind_id FROM location ORDER BY 1",
    );
    assert_eq!(used, [1, 2]);
}

#[test]
fn levels_volumes() {
    let fixture = Fixture::new();
    let path = fixture.temp.path().join("tone.m4a");
    write_m4a(&path, "Tone", "Artist", "Album");
    let mut tone = AudioFile::read(&path).unwrap();
    fixture.add(&tone, None).unwrap();
    let energies = |fixture: &Fixture| {
        let sql = "SELECT volume_normalization_energy FROM avformat_info ORDER BY rowid";
        fixture.library_numbers(sql)
    };
    // ffmpeg로 잰 크기는 -21.9 LUFS다. 3.9dB 키우는 값은 407이다.
    let tone_energy = energies(&fixture)[0];
    assert!((400..415).contains(&tone_energy), "{tone_energy}");
    // 미리 잰 값이 있으면 다시 재지 않는다.
    tone.loudness = Some(Loudness(1234));
    fixture.add(&tone, None).unwrap();
    assert_eq!(energies(&fixture), [tone_energy, 1234]);

    // 예전에 넣은 곡에도 적는다. 읽을 수 없는 곡은 그대로 둔다.
    let broken = fixture.mp3("broken.mp3", song("Broken", "Artist", "Album"));
    let broken = fixture.add(&broken, None).unwrap();
    fs::write(&broken.path, "not a song").unwrap();
    forget_volumes(&fixture.device);
    let listing = list_songs(&fixture.device).unwrap();
    assert!(listing.songs.iter().all(|song| !song.has_volume));
    let songs: Vec<&SongEntry> = listing.songs.iter().collect();
    let mut steps = Vec::new();
    let backup = fixture.new_backup_dir();
    let leveled = level_volumes(&fixture.device, &songs, &backup, |done| steps.push(done));
    assert_eq!((leveled.unwrap(), steps), (2, vec![1, 2, 3]));
    assert_eq!(energies(&fixture), [tone_energy, tone_energy, 0]);
    assert_consistent(&fixture.device);
    let listing = list_songs(&fixture.device).unwrap();
    let missing = listing.songs.iter().filter(|song| !song.has_volume);
    assert_eq!(
        missing.map(|song| &song.title[..]).collect::<Vec<_>>(),
        ["Broken"]
    );
    assert!(backup.exists());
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

#[test]
fn fills_and_replaces_covers() {
    let fixture = Fixture::new();
    let red_png = png(10, 10, [255, 0, 0]);
    let red = Cover::decode(&red_png).unwrap();
    let blue = Cover::decode(&png(10, 10, [0, 0, 255])).unwrap();
    for title in ["A", "B", "C"] {
        let mp3 = fixture.mp3(&format!("{title}.mp3"), song(title, "Artist", "Album"));
        let cover = (title != "C").then_some(&red);
        fixture
            .add_all(&[SongToAdd { audio: &mp3, cover }])
            .unwrap();
    }
    assert_eq!(fixture.images(), [(100, 1), (101, 1)]);
    let music = fixture.song("C");
    let before = rows_without_order(&fixture.library("Library.itdb"));

    // 사진이 없던 곡에 넣고, 있던 곡의 사진은 바꾼다.
    let ids = fixture.ids(&["A", "C"]);
    let covers = [(ids[0], &blue), (ids[1], &blue)];
    set_covers(&fixture.device, &covers, &fixture.new_backup_dir()).unwrap();
    assert_consistent(&fixture.device);
    // A만 쓰던 사진은 사라지고 새 사진을 두 곡이 함께 쓴다.
    assert_eq!(fixture.images(), [(101, 1), (102, 2)]);
    assert_eq!(
        fixture.library_numbers("SELECT artwork_cache_id FROM item ORDER BY title"),
        [102, 101, 102]
    );
    assert_eq!(
        fixture.library_numbers("SELECT artwork_status FROM item"),
        [1, 1, 1]
    );
    let pixels = fs::read(fixture.device.artwork_dir().join("F1074_1.ithmb")).unwrap();
    assert_eq!(pixels.len(), 5000 * 2, "빈 칸을 다시 쓴다");
    assert_eq!([pixels[0], pixels[5000]], [0x1f, 0]);
    let after = fixture.song("C");
    assert!(after.has_artwork);
    assert_eq!((after.location, after.id), (music.location, music.id));
    let after = rows_without_order(&fixture.library("Library.itdb"));
    assert!(before.keys().eq(after.keys()));
    assert_eq!(before[&fixture.song("B").id], after[&fixture.song("B").id]);

    // 목록에는 지금 사진이 보인다.
    let listing = list_songs(&fixture.device).unwrap();
    let colors = ["A", "B", "C"].map(|title| {
        let song = listing.songs.iter().find(|song| song.title == title);
        listing.thumbnails[&song.unwrap().id].rgb[..3].to_vec()
    });
    assert_eq!(colors, [[0, 0, 255], [255, 0, 0], [0, 0, 255]]);

    let missing = [(1, &red)];
    let error = set_covers(&fixture.device, &missing, &fixture.new_backup_dir()).unwrap_err();
    assert!(matches!(error, Error::SongNotFound), "{error}");

    // 기기에 있는 MP3 안의 사진.
    assert!(embedded_cover(&fixture.device, &fixture.song("B").location).is_none());
    let mp3 = fixture.mp3("d.mp3", |tag| {
        song("D", "Artist", "Album")(tag);
        tag.push_picture(Picture::unchecked(red_png).mime_type(MimeType::Png).build());
    });
    fixture.add(&mp3, None).unwrap();
    let found = embedded_cover(&fixture.device, &fixture.song("D").location);
    assert_eq!(found, Some(red));
}

#[test]
fn lists_songs_by_artist_and_album() {
    let fixture = Fixture::new();
    let songs = [
        ("A", "Beta", "Two", 2),
        ("B", "Beta", "Two", 1),
        ("C", "Beta", "One", 1),
        ("D", "alpha", "Zoo", 1),
        ("E", "alpha", "", 1),
    ];
    for (title, artist, album, track) in songs {
        let mp3 = fixture.mp3(&format!("{title}.mp3"), |tag| {
            tag.set_title(title.to_owned());
            tag.set_artist(artist.to_owned());
            if !album.is_empty() {
                tag.set_album(album.to_owned());
            }
            tag.set_track(track);
        });
        fixture.add(&mp3, None).unwrap();
    }
    let listing = list_songs(&fixture.device).unwrap();
    let titles = |ids: &[i64]| -> String {
        let song = |id: &i64| listing.songs.iter().find(|song| song.id == *id).unwrap();
        ids.iter().map(|id| &song(id).title[..]).collect()
    };
    assert_eq!(titles(&listing.by_artist), "DECBA");
    assert_eq!(titles(&listing.by_album), "CBADE", "앨범이 없는 곡은 맨 뒤");
    assert!(listing.thumbnails.is_empty());
}

#[test]
fn treats_an_album_by_several_artists_as_one() {
    let fixture = Fixture::new();
    // (제목, 아티스트, 앨범, 앨범 아티스트, 트랙)
    let songs = [
        ("A", "Zed", "Movie OST", "", 1),
        ("B", "Alpha", "movie ost", "", 2),
        ("C", "Mid", "Movie OST", "", 3),
        // 트랙 번호가 겹치면 이름만 같은 다른 앨범이다.
        ("D", "Alpha", "Greatest Hits", "", 1),
        ("E", "Beta", "Greatest Hits", "", 1),
        ("F", "Beta", "Greatest Hits", "", 2),
        // 앨범 아티스트가 있으면 그것을 따른다.
        ("G", "Alpha", "Live", "Alpha", 1),
        ("H", "Beta", "Live", "Beta", 2),
    ];
    for (title, artist, album, album_artist, track) in songs {
        let mp3 = fixture.mp3(&format!("{title}.mp3"), |tag| {
            tag.set_title(title.to_owned());
            tag.set_artist(artist.to_owned());
            tag.set_album(album.to_owned());
            if !album_artist.is_empty() {
                tag.insert_text(ItemKey::AlbumArtist, album_artist.to_owned());
            }
            tag.set_track(track);
        });
        fixture.add(&mp3, None).unwrap();
    }
    let listing = list_songs(&fixture.device).unwrap();
    let album = |title: &str| {
        let song = listing.songs.iter().find(|song| song.title == title);
        song.unwrap().album_id
    };
    assert_eq!([album("B"), album("C")], [album("A"); 2]);
    assert_ne!(album("D"), album("E"));
    assert_eq!(album("E"), album("F"));
    assert_ne!(album("G"), album("H"));

    let titles = listing.by_album.iter().map(|id| {
        let song = listing.songs.iter().find(|song| song.id == *id);
        &song.unwrap().title[..]
    });
    assert_eq!(titles.collect::<String>(), "DEFGHABC");
}

#[test]
fn cleans_up_old_backups() {
    let fixture = Fixture::new();
    let store = BackupStore::new(fixture.temp.path().join("backups"));
    let create = |name: &str, music: &[String]| {
        Backup::create_with_music(&fixture.device, &store.root().join(name), music).unwrap();
    };
    let song = fixture.device.music_dir().join("F00/AAAA.mp3");
    fs::create_dir_all(song.parent().unwrap()).unwrap();
    fs::write(&song, "music").unwrap();
    create("2026-01-01_000000_추가전", &[]);
    create("2026-01-02_000000_before-adding", &[]);
    create("2026-01-03_000000", &[]);
    create(
        "2026-01-04_000000_before-deleting",
        &["F00/AAAA.mp3".into()],
    );
    create("2026-01-05_000000_사진전", &[]);
    for day in 6..11 {
        create(&format!("2026-01-{day:02}_000000_before-covers"), &[]);
    }
    let other = Device::new(fixture.device.root(), [9; 8]);
    Backup::create(
        &other,
        &store.root().join("2026-01-02_000001_before-adding"),
    )
    .unwrap();

    let days = || -> Vec<String> {
        let backups = store.list(&fixture.device).unwrap();
        let name =
            |backup: &Backup| backup.dir().file_name().unwrap().to_string_lossy()[8..10].into();
        backups.iter().map(name).collect()
    };
    let backups = store.list(&fixture.device).unwrap();
    let outdated = BackupStore::outdated(&backups);
    for (backup, _) in backups.into_iter().zip(outdated).filter(|(_, old)| *old) {
        store.delete(backup).unwrap();
    }
    assert_eq!(days(), ["10", "09", "08", "07", "06", "04", "03", "01"]);
    assert_eq!(store.list(&other).unwrap().len(), 1, "다른 아이팟의 백업");
    assert_eq!(
        fs::read_dir(store.root()).unwrap().count(),
        9,
        "남은 폴더가 없다"
    );
}

#[test]
fn removes_songs_and_restores_their_files() {
    let fixture = Fixture::new();
    let store = BackupStore::new(fixture.temp.path().join("backups"));
    let red = Cover::decode(&png(10, 10, [255, 0, 0])).unwrap();
    let songs = [
        ("A", "Alpha", "One", true),
        ("B", "Beta", "Two", true),
        ("C", "Beta", "Two", true),
        ("D", "Gamma", "Three", false),
    ];
    let mp3s = songs.map(|(title, artist, album, _)| {
        fixture.mp3(&format!("{title}.mp3"), |tag| {
            song(title, artist, album)(tag);
            tag.set_genre(format!("Genre {artist}"));
        })
    });
    let requests: Vec<_> = mp3s
        .iter()
        .zip(songs)
        .map(|(mp3, (.., has_cover))| SongToAdd {
            audio: mp3,
            cover: has_cover.then_some(&red),
        })
        .collect();
    fixture.add_all(&requests).unwrap();
    let ids = fixture.ids(&["D", "B", "A"]);
    let create = PlaylistEdit::Create {
        name: "목록".into(),
        songs: ids.clone(),
    };
    edit_playlists(&fixture.device, &[create], &fixture.new_backup_dir()).unwrap();
    let full = fixture.device_contents();
    let first = Backup::create(&fixture.device, &store.root().join("1")).unwrap();
    assert_eq!(first.song_count(), 0);

    let removed = fixture.ids(&["B"]);
    remove_songs(&fixture.device, &removed, &store.root().join("2")).unwrap();
    assert_consistent(&fixture.device);
    let listing = list_songs(&fixture.device).unwrap();
    let titles: Vec<_> = listing.songs.iter().map(|song| &song.title[..]).collect();
    assert_eq!(titles, ["A", "C", "D"]);
    assert!(listing.unlisted_files.is_empty(), "음악 파일도 지운다");
    assert!(listing.songs.iter().all(|song| song.file_exists));
    assert_eq!(listing.playlists[0].songs, [ids[0], ids[2]]);
    assert_eq!(fixture.images(), [(100, 2)]);
    assert_eq!(
        fixture.library_numbers("SELECT COUNT(*) FROM track_artist"),
        [3]
    );
    // 지운 곡 대신 같은 앨범의 다른 곡이 앨범을 대표한다.
    let album_song = "SELECT artwork_item_pid FROM album WHERE name = 'Two'";
    assert_eq!(fixture.library_numbers(album_song), fixture.ids(&["C"]));
    let size: u64 = listing.songs.iter().map(|song| song.file_size).sum();
    let recorded = fixture.library_numbers("SELECT size FROM track_size_calc");
    assert_eq!(recorded, [size as i64]);

    // 마지막 곡이 없어진 아티스트, 앨범, 장르도 사라진다.
    let removed = fixture.ids(&["A", "C"]);
    remove_songs(&fixture.device, &removed, &store.root().join("3")).unwrap();
    assert_consistent(&fixture.device);
    for table in ["item", "album", "artist", "track_artist", "genre_map"] {
        let count = fixture.library_numbers(&format!("SELECT COUNT(*) FROM {table}"));
        assert_eq!(count, [1], "{table}");
    }
    assert!(fixture.images().is_empty());
    assert_eq!(
        fixture.dynamic_numbers("SELECT COUNT(*) FROM item_stats"),
        [1]
    );

    // 지우기 전의 백업에는 음악 파일이 없지만, 지울 때 만든 백업에서 찾아 되돌린다.
    let backups = store.list(&fixture.device).unwrap();
    let counts: Vec<_> = backups.iter().map(Backup::song_count).collect();
    assert_eq!(counts, [2, 1, 0]);
    store.restore(&first, &fixture.device).unwrap();
    assert!(fixture.device_contents() == full, "지우기 전과 다르다");

    // 다 지운 뒤에도 다시 넣을 수 있다.
    let all = fixture.ids(&["A", "B", "C", "D"]);
    remove_songs(&fixture.device, &all, &store.root().join("4")).unwrap();
    assert_consistent(&fixture.device);
    assert!(list_songs(&fixture.device).unwrap().songs.is_empty());
    fixture.add_all(&requests).unwrap();
    assert_consistent(&fixture.device);
}

#[cfg(windows)]
#[test]
fn failed_removal_brings_the_files_back() {
    use std::os::windows::fs::OpenOptionsExt;

    let fixture = Fixture::new();
    for title in ["A", "B"] {
        let mp3 = fixture.mp3(&format!("{title}.mp3"), song(title, "Artist", "Album"));
        fixture.add(&mp3, None).unwrap();
    }
    let ids = fixture.ids(&["A", "B"]);
    // 지울 수 없게 열어 두어, DB를 다 쓴 뒤 음악 파일을 지울 때 실패하게 한다.
    let path = fixture.device.music_dir().join(fixture.song("B").location);
    const FILE_SHARE_READ: u32 = 1;
    let held = fs::OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ)
        .open(path)
        .unwrap();
    let before = fixture.device_contents();
    let result = remove_songs(&fixture.device, &ids, &fixture.new_backup_dir());
    let after = fixture.device_contents();
    drop(held);
    let error = result.unwrap_err();
    assert!(matches!(error, Error::RolledBack { .. }), "{error}");
    assert!(after == before, "기기가 처음 상태와 다르다");
}

#[test]
fn removes_a_song_whose_file_is_missing() {
    let fixture = Fixture::new();
    let mp3 = fixture.mp3("song.mp3", song("Title", "Artist", "Album"));
    let added = fixture.add(&mp3, None).unwrap();
    fs::remove_file(added.path).unwrap();
    let ids = fixture.ids(&["Title"]);
    remove_songs(&fixture.device, &ids, &fixture.new_backup_dir()).unwrap();
    assert!(list_songs(&fixture.device).unwrap().songs.is_empty());
    let error = remove_songs(&fixture.device, &ids, &fixture.new_backup_dir()).unwrap_err();
    assert!(matches!(error, Error::SongNotFound), "{error}");
}

#[test]
fn refuses_to_remove_files_outside_the_music_folder() {
    let fixture = Fixture::new();
    let mp3 = fixture.mp3("song.mp3", song("Title", "Artist", "Album"));
    fixture.add(&mp3, None).unwrap();
    let ids = fixture.ids(&["Title"]);
    let db = fixture.library("Locations.itdb");
    db.execute("UPDATE location SET location = '../iTunes/iTunesCDB'", [])
        .unwrap();
    drop(db);
    let path = fixture.device.library_dir().join("Locations.itdb");
    let cbk = crate::signature::sign_locations(&fs::read(&path).unwrap(), &ID, &[0; 23]);
    fs::write(path.with_extension("itdb.cbk"), cbk).unwrap();

    let before = fixture.device_contents();
    assert!(remove_songs(&fixture.device, &ids, &fixture.new_backup_dir()).is_err());
    assert!(fixture.device_contents() == before);
}

#[test]
fn creates_edits_and_deletes_playlists() {
    let fixture = Fixture::new();
    for title in ["A", "B", "C"] {
        let mp3 = fixture.mp3(&format!("{title}.mp3"), song(title, "Artist", "Album"));
        fixture.add(&mp3, None).unwrap();
    }
    assert!(
        fixture.playlists().is_empty(),
        "전체 곡 목록은 빼고 보여 준다"
    );
    let edit =
        |edits: &[PlaylistEdit]| edit_playlists(&fixture.device, edits, &fixture.new_backup_dir());
    let ids = fixture.ids(&["C", "A", "B"]);
    edit(&[
        PlaylistEdit::Create {
            name: " 운동할 때 ".into(),
            songs: ids.clone(),
        },
        PlaylistEdit::Create {
            name: "Morning".into(),
            songs: vec![],
        },
    ])
    .unwrap();
    assert_consistent(&fixture.device);
    let playlists = fixture.playlists();
    let names: Vec<_> = playlists.iter().map(|list| &list.name[..]).collect();
    assert_eq!(names, ["Morning", "운동할 때"]);
    assert_eq!(playlists[1].songs, ids);
    assert!(playlists.iter().all(|list| list.editable));
    let shown = "SELECT play_order FROM container_ui";
    assert_eq!(fixture.dynamic_numbers(shown), [1, 1]);
    let orders = "SELECT name_order FROM container ORDER BY pid = 50 DESC, name";
    assert_eq!(fixture.library_numbers(orders), [100, 200, 300]);

    edit(&[
        PlaylistEdit::Update {
            id: playlists[1].id,
            name: "Exercise".into(),
            songs: vec![ids[2], ids[0]],
        },
        PlaylistEdit::Delete {
            id: playlists[0].id,
        },
    ])
    .unwrap();
    assert_consistent(&fixture.device);
    let changed = fixture.playlists();
    assert_eq!(changed.len(), 1);
    assert_eq!(changed[0].id, playlists[1].id);
    assert_eq!(changed[0].name, "Exercise");
    assert_eq!(changed[0].songs, [ids[2], ids[0]]);
    assert_eq!(fixture.dynamic_numbers(shown), [1]);
    assert_eq!(list_songs(&fixture.device).unwrap().songs.len(), 3);

    // 전체 곡 목록과 스마트 재생목록, 없는 곡, 빈 이름은 거절한다.
    let db = fixture.library("Library.itdb");
    db.execute(
        "INSERT INTO container (pid, name, name_order, smart_criteria)
         VALUES (60, 'Smart', 900, x'00')",
        [],
    )
    .unwrap();
    drop(db);
    assert!(!fixture.playlists()[1].editable);
    let id = changed[0].id;
    for (id, name, songs) in [
        (50, "x", vec![]),
        (60, "x", vec![]),
        (id, " ", vec![]),
        (id, "x", vec![1]),
    ] {
        let name = name.to_owned();
        assert!(edit(&[PlaylistEdit::Update { id, name, songs }]).is_err());
    }
    assert_eq!(fixture.playlists()[0], changed[0]);
}

/// 실제 기기의 백업에서 곡을 지우고, 사진을 채우고, 재생목록을 만든다. 사본에만 쓴다.
#[test]
#[ignore = "실제 아이팟의 백업이 필요하다"]
fn edits_songs_of_a_real_backup() {
    let backup = std::env::var("MYOLDIPOD_BACKUP").expect("MYOLDIPOD_BACKUP에 백업 폴더를 적는다");
    let fixture = Fixture::from_backup(Path::new(&backup));
    let listing = list_songs(&fixture.device).unwrap();
    let before = rows_without_order(&fixture.library("Library.itdb"));
    let cover = Cover::decode(&png(300, 200, [0, 0, 255])).unwrap();

    let without: Vec<_> = listing
        .songs
        .iter()
        .filter(|song| !song.has_artwork)
        .collect();
    let covers: Vec<_> = without.iter().map(|song| (song.id, &cover)).collect();
    set_covers(&fixture.device, &covers, &fixture.new_backup_dir()).unwrap();
    assert_consistent(&fixture.device);
    let mut expected = listing.songs.clone();
    for song in &mut expected {
        song.has_artwork = true;
    }
    assert_eq!(list_songs(&fixture.device).unwrap().songs, expected);
    let images = fixture.images();
    assert_eq!(images.last().unwrap().1 as usize, covers.len());

    let songs: Vec<i64> = listing
        .songs
        .iter()
        .step_by(7)
        .map(|song| song.id)
        .collect();
    let create = PlaylistEdit::Create {
        name: "새 목록".into(),
        songs: songs.clone(),
    };
    edit_playlists(&fixture.device, &[create], &fixture.new_backup_dir()).unwrap();
    assert_consistent(&fixture.device);
    let playlists = fixture.playlists();
    assert_eq!(playlists.len(), listing.playlists.len() + 1);
    assert!(playlists.iter().any(|list| list.songs == songs));

    // 세 곡마다 하나씩 지운다. 나머지는 순서도 내용도 그대로다.
    let is_removed = |index: usize| index.is_multiple_of(3);
    let removed: Vec<i64> = (0..listing.songs.len())
        .filter(|&index| is_removed(index))
        .map(|index| listing.songs[index].id)
        .collect();
    remove_songs(&fixture.device, &removed, &fixture.new_backup_dir()).unwrap();
    assert_consistent(&fixture.device);
    let kept: Vec<_> = expected
        .into_iter()
        .filter(|song| !removed.contains(&song.id))
        .collect();
    assert_eq!(list_songs(&fixture.device).unwrap().songs, kept);
    let db = fixture.library("Library.itdb");
    assert_eq!(rows_without_order(&db).len(), before.len() - removed.len());
    drop(db);

    let all: Vec<i64> = kept.iter().map(|song| song.id).collect();
    remove_songs(&fixture.device, &all, &fixture.new_backup_dir()).unwrap();
    assert_consistent(&fixture.device);
    let size = numbers(
        &fixture.library("Library.itdb"),
        "SELECT size FROM track_size_calc WHERE kind = 'audio'",
    );
    assert_eq!(size, [0]);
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
            audio: mp3,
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

fn album_edit(artist: &str, album: &str) -> SongEdit {
    SongEdit {
        artist: Some(artist.into()),
        album: Some(album.into()),
        ..SongEdit::default()
    }
}

#[test]
fn edits_songs() {
    let fixture = Fixture::new();
    let cover = Cover::decode(&png(64, 64, [9, 9, 9])).unwrap();
    let songs = [
        ("Apple", "beta", "Same"),
        ("Banana", "beta", "Same"),
        ("Cherry", "Alpha", "Other"),
        ("Date", "Zed", "Last"),
    ];
    for (title, artist, album) in songs {
        let mp3 = fixture.mp3(&format!("{title}.mp3"), song(title, artist, album));
        let cover = (title == "Apple").then_some(&cover);
        fixture.add(&mp3, cover).unwrap();
    }
    let edit = |titles: &[&str], edit: &SongEdit| {
        let songs = fixture.ids(titles);
        edit_songs(&fixture.device, &songs, edit, &fixture.new_backup_dir()).unwrap();
        assert_consistent(&fixture.device);
    };

    // 제목만 고치면 자리만 바뀐다.
    let before = fixture.song("Apple");
    let title = SongEdit {
        title: Some("  The Zebra ".into()),
        ..SongEdit::default()
    };
    edit(&["Apple"], &title);
    let after = fixture.song("The Zebra");
    assert_eq!((after.id, after.album_id), (before.id, before.album_id));
    assert!(after.has_artwork);
    let titles: Vec<String> = list_songs(&fixture.device)
        .unwrap()
        .songs
        .into_iter()
        .map(|song| song.title)
        .collect();
    assert_eq!(titles, ["Banana", "Cherry", "Date", "The Zebra"]);

    // 대소문자만 고쳐도 기준 표에 적힌다. 옛 표기를 쓰는 곡이 있으면 그 표기를 남긴다.
    let names = "SELECT COUNT(*) FROM track_artist WHERE name = 'BETA'";
    edit(&["Banana"], &album_edit("BETA", "Same"));
    assert_eq!(fixture.library_numbers(names), [0]);
    edit(&["The Zebra"], &album_edit("BETA", "Same"));
    assert_eq!(fixture.library_numbers(names), [1]);

    // 사진을 가진 곡이 다른 앨범으로 옮겨 가면 두 앨범의 대표 사진이 바뀐다.
    edit(&["The Zebra", "Cherry"], &album_edit("Mixed", "New"));
    let artwork = fixture.library_numbers("SELECT artwork_item_pid FROM album ORDER BY name");
    assert_eq!(artwork, [0, before.id, 0]);
    let moved = [fixture.song("The Zebra"), fixture.song("Cherry")];
    assert_eq!(moved[0].album_id, moved[1].album_id);
    let artists = "SELECT COUNT(*) FROM track_artist WHERE name = 'Alpha'";
    assert_eq!(fixture.library_numbers(artists), [0], "곡이 없는 이름");

    // 빈 글자는 지운다는 뜻이다. 제목은 지우지 않는다.
    let clear = SongEdit {
        title: Some(" ".into()),
        ..album_edit("", "")
    };
    edit(&["The Zebra", "Date"], &clear);
    let cleared = fixture.song("The Zebra");
    assert_eq!((cleared.artist, cleared.album), (None, None));

    // 앨범 아티스트를 적으면 아티스트가 달라도 한 앨범이 된다.
    let compilation = SongEdit {
        album: Some("Best".into()),
        album_artist: Some("Various".into()),
        ..SongEdit::default()
    };
    edit(&["Banana", "Cherry", "Date"], &compilation);
    let best = "SELECT item_count FROM album WHERE name = 'Best'";
    assert_eq!(fixture.library_numbers(best), [3]);
    assert_eq!(fixture.song("Banana").artist.as_deref(), Some("BETA"));
    assert_eq!(
        fixture.song("Cherry").album_artist.as_deref(),
        Some("Various")
    );
}

#[test]
fn editing_leaves_other_files_alone() {
    let fixture = Fixture::new();
    let mp3 = fixture.mp3("a.mp3", song("A", "Artist", "Album"));
    fixture.add(&mp3, None).unwrap();
    let before = fixture.device_contents();
    let songs = fixture.ids(&["A"]);
    let edit = album_edit("Someone", "Else");
    let backup = fixture.new_backup_dir();
    edit_songs(&fixture.device, &songs, &edit, &backup).unwrap();
    let after = fixture.device_contents();
    let changed: Vec<_> = before
        .iter()
        .filter(|(path, contents)| after.get(*path) != Some(contents))
        .map(|(path, _)| path.file_name().unwrap().to_str().unwrap())
        .collect();
    assert_eq!(changed, ["Library.itdb"]);
    Backup::open(&backup)
        .unwrap()
        .restore(&fixture.device)
        .unwrap();
    assert_eq!(fixture.device_contents(), before);
    let missing = edit_songs(&fixture.device, &[1], &edit, &fixture.new_backup_dir());
    assert!(matches!(missing, Err(Error::SongNotFound)));
}

#[test]
#[ignore = "실제 아이팟의 백업이 필요하다"]
fn edits_song_info_of_a_real_backup() {
    let backup = std::env::var("MYOLDIPOD_BACKUP").expect("MYOLDIPOD_BACKUP에 백업 폴더를 적는다");
    let fixture = Fixture::from_backup(Path::new(&backup));
    let before = list_songs(&fixture.device).unwrap();
    let songs: Vec<&SongEntry> = before.songs.iter().step_by(30).collect();
    let ids: Vec<i64> = songs.iter().map(|song| song.id).collect();
    let edit = |ids: &[i64], edit: &SongEdit| {
        edit_songs(&fixture.device, ids, edit, &fixture.new_backup_dir()).unwrap();
        assert_consistent(&fixture.device);
    };
    let temporary = SongEdit {
        title: Some("Middle Title".into()),
        album_artist: Some("Middle Band".into()),
        ..album_edit("한글 가수", "Middle Album")
    };
    edit(&ids, &temporary);
    let edited = list_songs(&fixture.device).unwrap();
    let albums = edited.songs.iter().filter(|song| ids.contains(&song.id));
    let albums: BTreeSet<i64> = albums.map(|song| song.album_id).collect();
    assert_eq!(albums.len(), 1);

    // 하나씩 되돌리면 순서까지 처음과 같아진다.
    for song in songs {
        let text = |text: &Option<String>| Some(text.clone().unwrap_or_default());
        let original = SongEdit {
            title: Some(song.title.clone()),
            artist: text(&song.artist),
            album: text(&song.album),
            album_artist: text(&song.album_artist),
        };
        edit(&[song.id], &original);
    }
    let after = list_songs(&fixture.device).unwrap();
    let names = |listing: &Listing| -> BTreeMap<i64, [Option<String>; 4]> {
        let songs = listing.songs.iter();
        songs
            .map(|song| {
                let names = [
                    Some(song.title.clone()),
                    song.artist.clone(),
                    song.album.clone(),
                    song.album_artist.clone(),
                ];
                (song.id, names)
            })
            .collect()
    };
    assert_eq!(names(&after), names(&before));
    let order = |listing: &Listing| listing.songs.iter().map(|song| song.id).collect::<Vec<_>>();
    assert_eq!(order(&after), order(&before));
    assert_eq!(after.by_artist, before.by_artist);
    assert_eq!(after.by_album, before.by_album);
}

#[test]
fn exports_songs_without_overwriting() {
    let fixture = Fixture::new();
    let songs = [
        ("AC/DC: \"Live?\"", "The <Band>", "Album"),
        ("AC/DC* \"Live?\"", "The <Band>", "Album"),
        ("Dots...", "", "Album"),
        ("con", "", "Album"),
        ("Gone", "Artist", "Album"),
    ];
    for (i, (title, artist, album)) in songs.iter().enumerate() {
        let name = format!("{i}.mp3");
        fixture
            .add(&fixture.mp3(&name, song(title, artist, album)), None)
            .unwrap();
    }
    let gone = fixture
        .device
        .music_dir()
        .join(fixture.song("Gone").location);
    fs::remove_file(gone).unwrap();
    let before = fixture.device_contents();
    let folder = fixture.temp.path().join("exported");
    fs::create_dir(&folder).unwrap();
    let theirs = folder.join("Dots.mp3");
    fs::write(&theirs, "사용자의 다른 파일").unwrap();

    let listing = list_songs(&fixture.device).unwrap();
    let all: Vec<&SongEntry> = listing.songs.iter().collect();
    let export = || export_songs(&fixture.device, &all, &folder, |_, _| {}).unwrap();
    let expected = Exported {
        saved: 4,
        existing: 0,
        missing: 1,
    };
    assert_eq!(export(), expected);
    let mut names: Vec<_> = fs::read_dir(&folder)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    assert_eq!(
        names,
        [
            "Dots (2).mp3",
            "Dots.mp3",
            "The _Band_ - AC_DC_ _Live__ (2).mp3",
            "The _Band_ - AC_DC_ _Live__.mp3",
            "_con.mp3"
        ]
    );
    let saved = fs::read(folder.join("Dots (2).mp3")).unwrap();
    let location = &fixture.song("Dots...").location;
    assert_eq!(
        saved,
        fs::read(fixture.device.music_dir().join(location)).unwrap()
    );
    assert_eq!(fs::read_to_string(&theirs).unwrap(), "사용자의 다른 파일");

    // 다시 저장하면 같은 파일은 늘지 않는다.
    let expected = Exported {
        saved: 0,
        existing: 4,
        missing: 1,
    };
    assert_eq!(export(), expected);
    assert_eq!(fixture.device_contents(), before);
}
