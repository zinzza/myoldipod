//! 가짜 아이팟과 가짜 검색 서버로 앱 전체를 움직여 본다.
//!
//! `MYOLDIPOD_SCREENSHOTS=<폴더>`를 정하면 화면을 그림으로 저장한다.

use std::fs;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use eframe::egui::{self, DroppedFile, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use ipod_core::{BackupStore, Device, SongEntry, list_songs, testing};
use tempfile::TempDir;

use crate::app::App;
use crate::covers::tests::{FakeServer, TWO_ALBUMS};
use crate::queue::{Dropped, sort_dropped};
use crate::work::Services;

struct Fixture {
    temp: TempDir,
    device: Device,
    /// 지금 연결된 기기들.
    connected: Arc<Mutex<Vec<Device>>>,
    server: FakeServer,
}

impl Fixture {
    fn new() -> Self {
        let temp = TempDir::new().unwrap();
        let device = testing::empty_nano(&temp.path().join("ipod"), [7; 8]);
        let server = FakeServer::start(|path| match path {
            "/release-group/aaaa-1/front-250" => (200, image([200, 40, 40])),
            "/release-group/aaaa-1/front-500" => (200, image([200, 40, 40])),
            "/release-group/bbbb-2/front-250" => (200, image([40, 90, 200])),
            path if path.contains("/front-") => (404, vec![]),
            path if path.contains("nothing") => (200, "{}".into()),
            _ => (200, TWO_ALBUMS.into()),
        });
        Self {
            connected: Arc::new(Mutex::new(vec![device.clone()])),
            device,
            temp,
            server,
        }
    }

    fn app(&self) -> Harness<'static, App> {
        let connected = self.connected.clone();
        let services = Services {
            find_devices: Box::new(move || Ok(connected.lock().unwrap().clone())),
            backups: BackupStore::new(self.temp.path().join("backups")),
            covers: self.server.search(),
        };
        Harness::builder()
            .with_size(vec2(1080.0, 720.0))
            .build_eframe(|creation| App::new(&creation.egui_ctx, services))
    }

    fn mp3(&self, path: &str, title: &str, artist: &str, album: &str) -> PathBuf {
        let path = self.temp.path().join("music").join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        testing::write_mp3(&path, title, artist, album);
        path
    }

    fn songs(&self) -> Vec<SongEntry> {
        list_songs(&self.device).unwrap().songs
    }
}

fn image(color: [u8; 3]) -> Vec<u8> {
    let mut bytes = Cursor::new(Vec::new());
    let image = image::RgbImage::from_pixel(64, 64, image::Rgb(color));
    image.write_to(&mut bytes, image::ImageFormat::Png).unwrap();
    bytes.into_inner()
}

#[derive(Debug)]
struct TestFile(PathBuf);

impl DroppedFile for TestFile {
    fn path(&self) -> &Path {
        &self.0
    }

    fn bytes(&self) -> Result<Vec<u8>, String> {
        fs::read(&self.0).map_err(|error| error.to_string())
    }
}

fn drop_files(app: &mut Harness<App>, paths: &[&Path]) {
    for path in paths {
        let file = Arc::new(TestFile(path.to_path_buf()));
        app.input_mut().dropped_files.push(file);
    }
    app.step();
}

/// 뒤에서 하는 일이 끝나 `condition`이 참이 될 때까지 화면을 움직인다.
fn wait(app: &mut Harness<App>, what: &str, condition: impl Fn(&Harness<App>) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !condition(app) {
        assert!(Instant::now() < deadline, "기다려도 오지 않았다: {what}");
        thread::sleep(Duration::from_millis(5));
        app.step();
    }
    // 크기를 잰 뒤에야 제자리에 놓이는 것들이 있다.
    app.run_steps(3);
}

fn wait_for(app: &mut Harness<App>, label: &str) {
    wait(app, label, |app| {
        app.query_by_label_contains(label).is_some()
    });
}

fn wait_enabled(app: &mut Harness<App>, label: &str) {
    wait(app, label, |app| {
        let node = app.query_by_label(label);
        node.is_some_and(|node| !node.accesskit_node().is_disabled())
    });
}

fn click(app: &mut Harness<App>, label: &str) {
    app.get_by_label(label).click();
    app.run_steps(3);
}

fn screenshot(app: &mut Harness<App>, name: &str) {
    if let Some(folder) = std::env::var_os("MYOLDIPOD_SCREENSHOTS") {
        let path = Path::new(&folder).join(format!("{name}.png"));
        app.render().unwrap().save(path).unwrap();
    }
}

#[test]
fn waits_for_an_ipod() {
    let fixture = Fixture::new();
    fixture.connected.lock().unwrap().clear();
    let mut app = fixture.app();
    wait_for(&mut app, "아이팟 나노 6세대를 연결해 주세요");
    screenshot(&mut app, "1-연결-안-됨");

    // 연결하지 않아도 담을 수는 있지만 넣을 수는 없다.
    let song = fixture.mp3("a.mp3", "Song", "Artist", "Album");
    drop_files(&mut app, &[&song]);
    wait_for(&mut app, "아이팟에 1곡 넣기");
    click(&mut app, "아이팟에 1곡 넣기");
    assert!(app.state().busy.is_none());

    *fixture.connected.lock().unwrap() = vec![fixture.device.clone()];
    wait_for(&mut app, "남은 공간");
}

#[test]
fn drops_edits_and_adds_songs() {
    let fixture = Fixture::new();
    fixture.mp3("album/1.mp3", "하나", "가수", "앨범");
    fixture.mp3("album/inner/2.mp3", "둘", "가수", "앨범");
    let folder = fixture.temp.path().join("music/album");
    fs::write(folder.join("folder.jpg"), image([20, 160, 90])).unwrap();
    let broken = fixture.temp.path().join("broken.mp3");
    fs::write(&broken, "not an mp3").unwrap();

    let mut app = fixture.app();
    wait_for(&mut app, "남은 공간");
    drop_files(&mut app, &[&folder, &broken]);
    wait_for(&mut app, "아이팟에 2곡 넣기");
    wait_for(&mut app, "broken.mp3");
    assert_eq!(app.state().queue.songs().len(), 2);
    assert!(app.state().queue.songs()[0].art.is_some(), "폴더의 그림");
    assert!(
        app.query_by_label_contains("앨범 사진이 없는 곡 1곡")
            .is_some()
    );

    // 첫 곡의 제목을 고친다.
    app.get_by_label("제목").focus();
    app.step();
    app.key_combination_modifiers(egui::Modifiers::COMMAND, &[egui::Key::A]);
    app.step();
    app.get_by_label("제목").type_text("고친 제목");
    app.run_steps(3);
    screenshot(&mut app, "2-담은-곡");

    click(&mut app, "아이팟에 2곡 넣기");
    wait_for(&mut app, "2곡을 넣었습니다");
    assert!(app.state().queue.is_empty());
    let songs = fixture.songs();
    let titles: Vec<_> = songs.iter().map(|song| &song.title[..]).collect();
    assert_eq!(titles, ["고친 제목", "둘"]);
    assert_eq!([songs[0].has_artwork, songs[1].has_artwork], [true, false]);

    wait_for(&mut app, "아이팟 곡 목록 (2)");
    click(&mut app, "아이팟 곡 목록 (2)");
    assert!(app.query_by_label("고친 제목").is_some());
    screenshot(&mut app, "3-곡-목록");
    app.get_by_label("찾기").focus();
    app.step();
    app.get_by_label("찾기").type_text("둘");
    app.run_steps(3);
    assert!(app.query_by_label("고친 제목").is_none());
    assert!(app.query_by_label("둘").is_some());
}

#[test]
fn skips_songs_already_on_the_ipod() {
    let fixture = Fixture::new();
    let old = fixture.mp3("old.mp3", "Old", "Artist", "Album");
    let new = fixture.mp3("new.mp3", "New", "Artist", "Album");
    let mut app = fixture.app();
    wait_for(&mut app, "남은 공간");
    drop_files(&mut app, &[&old]);
    wait_for(&mut app, "아이팟에 1곡 넣기");
    click(&mut app, "아이팟에 1곡 넣기");
    wait_for(&mut app, "아이팟 곡 목록 (1)");

    drop_files(&mut app, &[&old, &new]);
    wait(&mut app, "두 곡", |app| {
        app.state().queue.songs().len() == 2
    });
    assert!(app.query_by_label("아이팟에 1곡 넣기").is_some());
    screenshot(&mut app, "4-이미-있는-곡");
    // 원하면 한 번 더 넣을 수 있다.
    click(&mut app, "Old 넣기");
    assert!(app.query_by_label("아이팟에 2곡 넣기").is_some());
    click(&mut app, "New 빼기");
    assert_eq!(app.state().queue.songs().len(), 1);
}

#[test]
fn searches_and_chooses_a_cover() {
    let fixture = Fixture::new();
    let songs = ["1.mp3", "2.mp3"].map(|name| fixture.mp3(name, name, "가수", "앨범 [Disc 1]"));
    let other = fixture.mp3("other/3.mp3", "Other", "Someone", "Else");
    let mut app = fixture.app();
    wait_for(&mut app, "남은 공간");
    drop_files(&mut app, &[&songs[0], &songs[1], &other]);
    wait_for(&mut app, "앨범 사진이 없는 곡 3곡");

    click(&mut app, "표지 검색");
    wait_for(&mut app, "DJ & DOC - First");
    wait_enabled(&mut app, "DJ & DOC - First");
    click(&mut app, "DJ & DOC - First");
    wait_enabled(&mut app, "이 표지 쓰기");
    screenshot(&mut app, "5-표지-고르기");
    let window = egui::Rect::from_min_size(egui::Pos2::ZERO, vec2(1080.0, 720.0));
    for label in ["표지 고르기", "이 표지 쓰기"] {
        assert!(
            window.contains_rect(app.get_by_label(label).rect()),
            "{label}"
        );
    }
    click(&mut app, "이 표지 쓰기");
    // 같은 앨범의 두 곡에만 쓴다.
    assert!(app.query_by_label("앨범 사진이 없는 곡 1곡").is_some());
    screenshot(&mut app, "6-표지를-고른-뒤");

    click(&mut app, "아이팟에 3곡 넣기");
    wait_for(&mut app, "3곡을 넣었습니다");
    let artwork: Vec<_> = fixture
        .songs()
        .iter()
        .map(|song| song.has_artwork)
        .collect();
    assert_eq!(artwork.iter().filter(|has| **has).count(), 2);
}

#[test]
fn explains_when_no_cover_is_found() {
    let fixture = Fixture::new();
    let song = fixture.mp3("1.mp3", "Song", "nothing", "nothing");
    let mut app = fixture.app();
    drop_files(&mut app, &[&song]);
    wait_for(&mut app, "표지 검색");
    click(&mut app, "표지 검색");
    wait_for(&mut app, "표지를 찾지 못했습니다");

    // 그림 파일을 창에 놓으면 그 표지를 쓰고 창을 닫는다.
    let cover = fixture.temp.path().join("my cover.PNG");
    fs::write(&cover, image([1, 2, 3])).unwrap();
    drop_files(&mut app, &[&cover]);
    wait(&mut app, "표지", |app| {
        app.state().queue.songs()[0].art.is_some()
    });
    assert!(app.query_by_label("이 표지 쓰기").is_none());
    click(&mut app, "빼기");
    assert!(app.state().queue.songs()[0].art.is_none());
}

#[test]
fn backs_up_and_restores() {
    let fixture = Fixture::new();
    let song = fixture.mp3("a.mp3", "Song", "Artist", "Album");
    let mut app = fixture.app();
    wait_for(&mut app, "남은 공간");
    click(&mut app, "백업");
    wait_for(&mut app, "아직 백업이 없습니다");
    click(&mut app, "지금 백업하기");
    wait_for(&mut app, "백업했습니다");
    wait(&mut app, "백업 목록", |app| {
        app.query_all_by_label_contains(" 복원").count() == 1
    });

    drop_files(&mut app, &[&song]);
    wait_for(&mut app, "아이팟에 1곡 넣기");
    click(&mut app, "아이팟에 1곡 넣기");
    wait_for(&mut app, "아이팟 곡 목록 (1)");
    assert_eq!(fixture.songs().len(), 1);

    click(&mut app, "백업");
    wait(&mut app, "백업 두 개", |app| {
        app.query_all_by_label_contains(" 복원").count() == 2
    });
    // 새것부터 나오므로 마지막이 곡을 넣기 전의 백업이다.
    app.query_all_by_label_contains(" 복원")
        .last()
        .unwrap()
        .click();
    app.run_steps(3);
    screenshot(&mut app, "7-복원-확인");
    click(&mut app, "취소");
    assert_eq!(fixture.songs().len(), 1);
    app.query_all_by_label_contains(" 복원")
        .last()
        .unwrap()
        .click();
    app.run_steps(3);
    click(&mut app, "되돌리기");
    wait_for(&mut app, "복원했습니다");
    assert!(fixture.songs().is_empty());
    wait(&mut app, "복원 전 백업", |app| {
        app.query_all_by_label_contains("_복원전 복원").count() == 1
    });
}

/// 실제 기기 백업의 사본과 실제 음악 폴더로 움직여 본다. 사본에만 쓴다.
///
/// `MYOLDIPOD_BACKUP`에 백업 폴더, `MYOLDIPOD_MUSIC`에 음악 폴더를 적는다.
#[test]
#[ignore = "실제 아이팟의 백업과 음악 폴더가 필요하다"]
fn handles_a_real_library() {
    let folder = |name: &str| PathBuf::from(std::env::var_os(name).expect(name));
    let mut fixture = Fixture::new();
    let root = fixture.temp.path().join("real");
    fixture.device = testing::nano_from_backup(&folder("MYOLDIPOD_BACKUP"), &root);
    *fixture.connected.lock().unwrap() = vec![fixture.device.clone()];
    let before = fixture.songs().len();

    let mut app = fixture.app();
    wait_for(&mut app, "남은 공간");
    click(&mut app, &format!("아이팟 곡 목록 ({before})"));
    screenshot(&mut app, "8-실제-곡-목록");
    let started = Instant::now();
    drop_files(&mut app, &[&folder("MYOLDIPOD_MUSIC")]);
    wait(&mut app, "모두 읽기", |app| app.state().unread == 0);
    let count = app.state().queue.songs().len();
    println!("{count}곡을 읽는 데 {:?}", started.elapsed());
    screenshot(&mut app, "9-실제-음악-폴더");

    // 앞의 열 곡만 넣는다.
    let ids: Vec<_> = app
        .state()
        .queue
        .songs()
        .iter()
        .map(|song| song.id)
        .collect();
    app.state_mut().queue.remove(&ids[10.min(count)..]);
    app.run_steps(3);
    let started = Instant::now();
    app.query_all_by_label_contains("아이팟에 ")
        .find(|node| {
            node.accesskit_node()
                .label()
                .is_some_and(|text| text.ends_with("곡 넣기"))
        })
        .unwrap()
        .click();
    wait_for(&mut app, "곡을 넣었습니다");
    println!("넣는 데 {:?}", started.elapsed());
    assert!(fixture.songs().len() > before);
}

#[test]
fn sorts_dropped_files() {
    let fixture = Fixture::new();
    let root = fixture.temp.path().join("drop");
    fs::create_dir_all(root.join("b/deep")).unwrap();
    for name in [
        "b/deep/2.MP3",
        "b/1.mp3",
        "b/note.txt",
        "a.mp3",
        "x.jpeg",
        "y.flac",
    ] {
        fs::write(root.join(name), "").unwrap();
    }
    let paths = ["b", "a.mp3", "x.jpeg", "y.flac"].map(|name| root.join(name));
    let expected = Dropped {
        mp3s: vec![
            root.join("a.mp3"),
            root.join("b").join("1.mp3"),
            root.join("b").join("deep").join("2.MP3"),
        ],
        images: vec![root.join("x.jpeg")],
        others: 1,
    };
    assert_eq!(sort_dropped(&paths), expected);
}
