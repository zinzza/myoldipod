//! 임시 폴더에 만든 가짜 기기로 백업과 복원을 확인한다.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use ipod_core::{Backup, Device, DeviceId, Error, RestoreReport};
use tempfile::TempDir;

const ID: DeviceId = [0x00, 0x0a, 0x27, 0x00, 0x12, 0x34, 0x56, 0x78];
const OTHER_ID: DeviceId = [0x00, 0x0a, 0x27, 0x00, 0x12, 0x34, 0x56, 0x79];

const CDB: &str = "iPod_Control/iTunes/iTunesCDB";
const LIBRARY: &str = "iPod_Control/iTunes/iTunes Library.itlp/Library.itdb";
const ARTWORK: &str = "iPod_Control/Artwork/ArtworkDB";
const SONG: &str = "iPod_Control/Music/F00/ABCD.mp3";

struct Fixture {
    temp: TempDir,
}

impl Fixture {
    fn new() -> Self {
        let fixture = Self {
            temp: TempDir::new().unwrap(),
        };
        fixture.write(CDB, b"cdb");
        // 버퍼 하나보다 큰 파일도 확인한다.
        fixture.write(LIBRARY, &vec![42; 300 * 1024]);
        fixture.write(ARTWORK, b"");
        fixture.write(SONG, b"song");
        fixture
    }

    fn root(&self) -> PathBuf {
        self.temp.path().join("device")
    }

    fn device(&self) -> Device {
        Device::new(self.root(), ID)
    }

    fn backup_dir(&self) -> PathBuf {
        self.temp.path().join("backups/first")
    }

    fn write(&self, path: &str, contents: &[u8]) {
        let path = self.root().join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, contents).unwrap();
    }

    fn contents(&self) -> BTreeMap<PathBuf, Vec<u8>> {
        let mut files = BTreeMap::new();
        collect(&self.root(), &mut files);
        files
    }
}

fn collect(dir: &Path, files: &mut BTreeMap<PathBuf, Vec<u8>>) {
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            collect(&path, files);
        } else {
            files.insert(path.clone(), fs::read(path).unwrap());
        }
    }
}

#[test]
fn restore_brings_back_the_original_state() {
    let fixture = Fixture::new();
    let original = fixture.contents();
    let backup = Backup::create(&fixture.device(), &fixture.backup_dir()).unwrap();
    assert_eq!(fixture.contents(), original, "백업은 기기를 바꾸지 않는다");
    assert_eq!(backup.file_count(), 3, "음악 파일은 백업하지 않는다");
    assert_eq!(backup.total_size(), 3 + 300 * 1024);

    fixture.write(CDB, b"broken");
    fs::remove_file(fixture.root().join(ARTWORK)).unwrap();
    fixture.write("iPod_Control/Artwork/F9999_1.ithmb", b"new");

    let report = Backup::open(&fixture.backup_dir())
        .unwrap()
        .restore(&fixture.device())
        .unwrap();
    let expected = RestoreReport {
        written: 2,
        removed: 1,
        unchanged: 1,
    };
    assert_eq!(report, expected);
    assert_eq!(fixture.contents(), original);
}

#[test]
fn restore_leaves_music_alone() {
    let fixture = Fixture::new();
    let backup = Backup::create(&fixture.device(), &fixture.backup_dir()).unwrap();
    fixture.write("iPod_Control/Music/F01/NEW.mp3", b"new song");
    let before = fixture.contents();
    backup.restore(&fixture.device()).unwrap();
    assert_eq!(fixture.contents(), before);
}

#[test]
fn rejects_damaged_backup_without_writing() {
    // 목록의 첫 파일과 마지막 파일 중 어느 쪽이 손상돼도 아무것도 쓰지 않아야 한다.
    for damaged in [CDB, ARTWORK] {
        let fixture = Fixture::new();
        let backup = Backup::create(&fixture.device(), &fixture.backup_dir()).unwrap();
        fixture.write(CDB, b"changed");
        fixture.write(ARTWORK, b"changed");
        let before = fixture.contents();

        fs::write(fixture.backup_dir().join(damaged), b"xxx").unwrap();
        let error = backup.restore(&fixture.device()).unwrap_err();
        assert!(matches!(error, Error::BackupDamaged { .. }), "{error}");
        assert_eq!(fixture.contents(), before);

        fs::remove_file(fixture.backup_dir().join(damaged)).unwrap();
        assert!(backup.restore(&fixture.device()).is_err());
        assert_eq!(fixture.contents(), before);
    }
}

#[test]
fn rejects_backup_of_another_device() {
    let fixture = Fixture::new();
    let backup = Backup::create(&fixture.device(), &fixture.backup_dir()).unwrap();
    fixture.write(CDB, b"changed");
    let before = fixture.contents();
    let error = backup
        .restore(&Device::new(fixture.root(), OTHER_ID))
        .unwrap_err();
    assert!(matches!(error, Error::OtherDevice), "{error}");
    assert_eq!(fixture.contents(), before);
}

#[test]
fn rejects_manifest_paths_outside_the_backed_up_folders() {
    for path in [
        "iPod_Control/Music/F00/../../Device/SysInfo",
        "iPod_Control/Music/Other/ABCD.mp3",
        "iPod_Control/Device/SysInfo",
        "iPod_Control/iTunes/../../outside",
        "C:/outside",
        "iPod_Control/iTunesOther/file",
    ] {
        let fixture = Fixture::new();
        Backup::create(&fixture.device(), &fixture.backup_dir()).unwrap();
        let manifest = fixture.backup_dir().join("manifest.json");
        let text = fs::read_to_string(&manifest).unwrap();
        assert!(text.contains(CDB));
        fs::write(&manifest, text.replace(CDB, path)).unwrap();
        let error = Backup::open(&fixture.backup_dir()).unwrap_err();
        assert!(matches!(error, Error::BackupDamaged { .. }), "{path}");
    }
}

#[test]
fn refuses_to_overwrite_an_existing_backup() {
    let fixture = Fixture::new();
    Backup::create(&fixture.device(), &fixture.backup_dir()).unwrap();
    let error = Backup::create(&fixture.device(), &fixture.backup_dir()).unwrap_err();
    assert!(matches!(error, Error::BackupExists(_)), "{error}");
}

#[test]
fn refuses_to_back_up_a_device_without_a_database() {
    let temp = TempDir::new().unwrap();
    let device = Device::new(temp.path(), ID);
    let dir = temp.path().join("backup");
    assert!(Backup::create(&device, &dir).is_err());
    assert!(!dir.exists());
}
