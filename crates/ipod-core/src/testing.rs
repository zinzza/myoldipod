//! 실제 아이팟 없이 테스트할 때 쓰는 가짜 기기와 MP3.

use std::fs;
use std::path::Path;

use lofty::config::WriteOptions;
use lofty::tag::{Tag, TagExt, TagType};
use rusqlite::Connection;

use crate::artwork::empty_database;
use crate::{Device, DeviceId, signature};

/// 폴더 `root`에 곡이 없는 나노 6세대를 만든다.
pub fn empty_nano(root: &Path, id: DeviceId) -> Device {
    let library = root.join("iPod_Control/iTunes/iTunes Library.itlp");
    fs::create_dir_all(&library).unwrap();
    fs::create_dir_all(root.join("iPod_Control/Artwork")).unwrap();
    fs::create_dir_all(root.join("iPod_Control/Music/F00")).unwrap();
    let create = |name: &str, schema: &str, rows: &str| {
        let db = Connection::open(library.join(name)).unwrap();
        db.execute_batch(schema).unwrap();
        db.execute_batch(rows).unwrap();
    };
    create(
        "Library.itdb",
        include_str!("testdata/library.sql"),
        "INSERT INTO db_info (pid, primary_container_pid) VALUES (1, 50);
         INSERT INTO container (pid, name) VALUES (50, 'iPod');
         INSERT INTO track_size_calc VALUES (1, 'audio', 0);",
    );
    create(
        "Locations.itdb",
        include_str!("testdata/locations.sql"),
        "INSERT INTO base_location VALUES (1, 'iPod_Control/Music');",
    );
    create("Dynamic.itdb", include_str!("testdata/dynamic.sql"), "");
    let locations = fs::read(library.join("Locations.itdb")).unwrap();
    let cbk = signature::sign_locations(&locations, &id, &[0; 23]);
    fs::write(library.join("Locations.itdb.cbk"), cbk).unwrap();
    let mut cdb = vec![0; 300];
    cdb[..4].copy_from_slice(b"mhbd");
    fs::write(root.join("iPod_Control/iTunes/iTunesCDB"), cdb).unwrap();
    fs::write(
        root.join("iPod_Control/Artwork/ArtworkDB"),
        empty_database(),
    )
    .unwrap();
    Device::new(root, id)
}

/// 소리 없는 MP3(MPEG-1 Layer III, 128kbps, 44.1kHz) 약 2.6초를 만든다.
pub fn write_mp3(path: &Path, tag: impl FnOnce(&mut Tag)) {
    let mut frame = vec![0; 417];
    frame[..4].copy_from_slice(&[0xff, 0xfb, 0x90, 0x00]);
    fs::write(path, frame.repeat(100)).unwrap();
    let mut id3 = Tag::new(TagType::Id3v2);
    tag(&mut id3);
    id3.save_to_path(path, WriteOptions::default()).unwrap();
}
