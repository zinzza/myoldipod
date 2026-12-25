//! 실제 아이팟 없이 테스트할 때 쓰는 가짜 기기와 MP3.

use std::fs;
use std::path::Path;

use lofty::config::WriteOptions;
use lofty::picture::{MimeType, Picture};
use lofty::tag::{Accessor, Tag, TagExt, TagType};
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

/// 음량을 맞춘 적이 없는 것처럼 되돌린다.
pub fn forget_volumes(device: &Device) {
    let db = Connection::open(device.library_dir().join("Library.itdb")).unwrap();
    let sql = "UPDATE avformat_info SET volume_normalization_energy = 0";
    db.execute(sql, []).unwrap();
}

/// 실제 기기의 백업을 폴더 `root`로 복사해 기기를 만든다. 백업에는 음악 파일이 없다.
pub fn nano_from_backup(backup: &Path, root: &Path) -> Device {
    copy_dir(&backup.join("iPod_Control"), &root.join("iPod_Control"));
    fs::create_dir_all(root.join("iPod_Control/Music/F00")).unwrap();
    let manifest = fs::read_to_string(backup.join("manifest.json")).unwrap();
    let manifest: serde_json::Value = serde_json::from_str(&manifest).unwrap();
    let id = u64::from_str_radix(manifest["device_id"].as_str().unwrap(), 16).unwrap();
    Device::new(root, id.to_be_bytes())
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

/// 제목, 아티스트, 앨범이 적힌 소리 없는 MP3를 만든다.
pub fn write_mp3(path: &Path, title: &str, artist: &str, album: &str) {
    write_tagged_mp3(path, |tag| {
        tag.set_title(title.to_owned());
        tag.set_artist(artist.to_owned());
        tag.set_album(album.to_owned());
    });
}

/// 앨범 사진(PNG)이 안에 들어 있는 소리 없는 MP3를 만든다.
pub fn write_mp3_with_cover(path: &Path, title: &str, png: &[u8]) {
    write_tagged_mp3(path, |tag| {
        tag.set_title(title.to_owned());
        let picture = Picture::unchecked(png.to_vec()).mime_type(MimeType::Png);
        tag.push_picture(picture.build());
    });
}

/// 제목, 아티스트, 앨범이 적힌 M4A(AAC)를 만든다. 2초 동안 440Hz 소리가 난다.
pub fn write_m4a(path: &Path, title: &str, artist: &str, album: &str) {
    fs::write(path, include_bytes!("testdata/tone.m4a")).unwrap();
    let mut tag = Tag::new(TagType::Mp4Ilst);
    tag.set_title(title.to_owned());
    tag.set_artist(artist.to_owned());
    tag.set_album(album.to_owned());
    tag.save_to_path(path, WriteOptions::default()).unwrap();
}

/// 소리 없는 MP3(MPEG-1 Layer III, 128kbps, 44.1kHz) 약 2.6초를 만든다.
pub(crate) fn write_tagged_mp3(path: &Path, tag: impl FnOnce(&mut Tag)) {
    let mut frame = vec![0; 417];
    frame[..4].copy_from_slice(&[0xff, 0xfb, 0x90, 0x00]);
    fs::write(path, frame.repeat(100)).unwrap();
    let mut id3 = Tag::new(TagType::Id3v2);
    tag(&mut id3);
    id3.save_to_path(path, WriteOptions::default()).unwrap();
}
