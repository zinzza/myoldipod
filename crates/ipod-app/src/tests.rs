//! 가짜 아이팟과 가짜 검색 서버로 앱 전체를 움직여 본다.
//!
//! `MYOLDIPOD_SCREENSHOTS=<폴더>`를 정하면 화면을 그림으로 저장한다. `MYOLDIPOD_LIGHT`도 정하면 밝은 테마로 본다.

use std::fs;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use eframe::egui::{self, DroppedFile, Vec2, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use ipod_core::{
    AudioFile, BackupStore, Cover, Device, Language, Playlist, SongEntry, SongToAdd, add_songs,
    list_songs, testing,
};
use tempfile::TempDir;

use crate::app::App;
use crate::covers::tests::{FakeServer, TWO_ALBUMS, apple_album};
use crate::playback::Sound;
use crate::queue::{Dropped, sort_dropped};
use crate::settings::SettingsFile;
use crate::work::Services;

/// 소리를 내는 대신 시킨 일을 적어 둔다.
#[derive(Clone, Default)]
struct FakeSpeaker(Arc<Mutex<Heard>>);

#[derive(Default)]
struct Heard {
    songs: Vec<Vec<u8>>,
    is_paused: bool,
    is_finished: bool,
    position: Duration,
    volume: f32,
}

impl FakeSpeaker {
    fn heard(&self) -> std::sync::MutexGuard<'_, Heard> {
        self.0.lock().unwrap()
    }
}

impl FakeSpeaker {
    fn play(&self, mp3: Vec<u8>) -> Box<dyn Sound> {
        let mut heard = self.heard();
        let mut songs = std::mem::take(&mut heard.songs);
        songs.push(mp3);
        *heard = Heard {
            songs,
            ..Default::default()
        };
        drop(heard);
        Box::new(self.clone())
    }
}

impl Sound for FakeSpeaker {
    fn set_paused(&self, paused: bool) {
        self.heard().is_paused = paused;
    }

    fn set_volume(&self, volume: f32) {
        self.heard().volume = volume;
    }

    fn seek(&self, position: Duration) {
        self.heard().position = position;
    }

    fn position(&self) -> Duration {
        self.heard().position
    }

    fn is_finished(&self) -> bool {
        self.heard().is_finished
    }
}

struct Fixture {
    temp: TempDir,
    device: Device,
    /// 지금 연결된 기기들.
    connected: Arc<Mutex<Vec<Device>>>,
    server: FakeServer,
    /// 다른 프로그램에서 복사한 그림(PNG).
    clipboard: Arc<Mutex<Option<Vec<u8>>>>,
    speaker: FakeSpeaker,
    /// 다른 프로그램이 아이팟을 쓰고 있어 꺼낼 수 없는지.
    in_use: Arc<Mutex<bool>>,
    window: Vec2,
}

/// 영어 화면을 따로 돌아보는 프로세스인지.
fn is_english() -> bool {
    std::env::var("MYOLDIPOD_LANG").is_ok_and(|language| language == "en")
}

impl Fixture {
    fn new() -> Self {
        // 언어는 프로세스 전체에 하나라서 테스트마다 다르게 정할 수 없다.
        match is_english() {
            true => Language::English.apply(),
            false => Language::Korean.apply(),
        }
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
            clipboard: Arc::default(),
            speaker: FakeSpeaker::default(),
            in_use: Arc::default(),
            window: vec2(1180.0, 760.0),
        }
    }

    fn app(&self) -> Harness<'static, App> {
        let connected = self.connected.clone();
        let clipboard = self.clipboard.clone();
        let speaker = self.speaker.clone();
        let (ejected, in_use) = (self.connected.clone(), self.in_use.clone());
        let services = Services {
            eject: Box::new(move |device| {
                if *in_use.lock().unwrap() {
                    return Err(ipod_core::Error::InUse);
                }
                ejected.lock().unwrap().retain(|other| other != device);
                Ok(())
            }),
            settings: SettingsFile::new(self.temp.path().join("settings.json")),
            find_devices: Box::new(move || Ok(connected.lock().unwrap().clone())),
            backups: BackupStore::new(self.temp.path().join("backups")),
            covers: self.server.search(),
            clipboard: Box::new(move || Cover::decode(clipboard.lock().unwrap().as_ref()?).ok()),
            speaker: Box::new(move |mp3| Ok(speaker.play(mp3))),
        };
        Harness::builder()
            .with_size(self.window)
            .with_theme(match std::env::var_os("MYOLDIPOD_LIGHT") {
                Some(_) => egui::Theme::Light,
                None => egui::Theme::Dark,
            })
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
        if Instant::now() > deadline {
            screenshot(app, "기다리다-멈춘-화면");
            panic!("기다려도 오지 않았다: {what}");
        }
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
fn adds_and_plays_m4a_files() {
    let fixture = Fixture::new();
    let path = fixture.temp.path().join("tone.m4a");
    testing::write_m4a(&path, "Tone", "가수", "앨범");
    let mut app = fixture.app();
    wait_for(&mut app, "남은 공간");
    drop_files(&mut app, &[&path]);
    wait_for(&mut app, "아이팟에 1곡 넣기");
    click(&mut app, "아이팟에 1곡 넣기");
    wait_for(&mut app, "아이팟 곡 목록 (1)");
    assert!(fixture.songs()[0].location.ends_with(".m4a"));
    click(&mut app, "아이팟 곡 목록 (1)");
    click(&mut app, "재생 Tone");
    wait_for(&mut app, "일시 정지 Tone");
    let heard = fixture.speaker.heard().songs.clone();
    assert_eq!(heard, [fs::read(&path).unwrap()]);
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
    let top = |app: &Harness<App>, label| app.get_by_label(label).rect().top();
    let before = top(&app, "이 표지 쓰기");
    let tile = app.get_by_label("DJ & DOC - First").rect();
    assert!(before > tile.bottom(), "단추가 표지를 가리지 않는다");
    click(&mut app, "DJ & DOC - First");
    wait_enabled(&mut app, "이 표지 쓰기");
    assert_eq!(top(&app, "이 표지 쓰기"), before);
    screenshot(&mut app, "5-표지-고르기");
    let window = egui::Rect::from_min_size(egui::Pos2::ZERO, vec2(1180.0, 760.0));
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
fn shows_fast_results_before_slow_ones() {
    let mut fixture = Fixture::new();
    let (release, wait_for_release) = std::sync::mpsc::channel::<()>();
    let wait_for_release = Mutex::new(wait_for_release);
    // 그림은 다른 가짜 서버에서 받는다. 느린 서버가 답하지 않는 동안에도 받을 수 있어야 한다.
    let images = FakeServer::start(|_| (200, image([240, 180, 30])));
    let url = images.url.clone();
    fixture.server = FakeServer::start(move |path| match path {
        path if path.starts_with("/apple") => (200, apple_album(&url, "가수", "빠른 앨범").into()),
        path if path.starts_with("/deezer") => (503, vec![]),
        path if path.contains("/front-") => (200, image([200, 40, 40])),
        _ => {
            let _ = wait_for_release.lock().unwrap().recv();
            (200, TWO_ALBUMS.into())
        }
    });
    let song = fixture.mp3("1.mp3", "Song", "가수", "앨범");
    let mut app = fixture.app();
    drop_files(&mut app, &[&song]);
    wait_for(&mut app, "표지 검색");
    click(&mut app, "표지 검색");
    wait_enabled(&mut app, "가수 - 빠른 앨범");
    assert!(app.query_by_label("더 찾는 중…").is_some());
    // 느린 결과가 뒤에 붙어도 고른 표지는 그대로다.
    click(&mut app, "가수 - 빠른 앨범");
    wait_enabled(&mut app, "이 표지 쓰기");
    screenshot(&mut app, "18-빠른-결과-먼저");
    release.send(()).unwrap();
    wait_enabled(&mut app, "DJ & DOC - First");
    assert!(app.query_by_label("더 찾는 중…").is_none());
    screenshot(&mut app, "19-모든-결과");
    click(&mut app, "이 표지 쓰기");
    let queue = &app.state().queue;
    let cover = &queue.songs()[0].art.as_ref().unwrap().cover;
    assert_eq!(cover.rgb().2[..3], [240, 180, 30]);
}

#[test]
fn uses_a_copied_picture() {
    let fixture = Fixture::new();
    let song = fixture.mp3("1.mp3", "Song", "nothing", "nothing");
    let mut app = fixture.app();
    drop_files(&mut app, &[&song]);
    wait_for(&mut app, "표지 검색");
    click(&mut app, "표지 검색");
    app.get_by_label("구글에서 찾기").click();
    app.step();
    let opened = app.output().platform_output.commands.iter().any(|command| {
        matches!(command, egui::OutputCommand::OpenUrl(open)
            if open.url.starts_with("https://www.google.com/search?udm=2&q=nothing+nothing"))
    });
    assert!(opened);

    click(&mut app, "복사한 그림 붙여넣기");
    wait_for(&mut app, "복사한 그림이 없습니다");
    screenshot(&mut app, "20-복사한-그림-없음");
    *fixture.clipboard.lock().unwrap() = Some(image([5, 6, 7]));
    click(&mut app, "복사한 그림 붙여넣기");
    wait(&mut app, "표지", |app| {
        app.state().queue.songs()[0].art.is_some()
    });
    assert!(app.query_by_label("이 표지 쓰기").is_none(), "창을 닫는다");
}

#[test]
fn sorts_the_song_list() {
    let fixture = Fixture::new();
    let songs = [
        ("A", "나 가수", "하 앨범"),
        ("B", "가 가수", "하 앨범"),
        ("C", "다 가수", "가 앨범"),
    ];
    let mut app = library_app(&fixture, &songs);
    let order = |app: &Harness<App>| {
        let mut rows = ["A", "B", "C"].map(|title| (app.get_by_label(title).rect().top(), title));
        rows.sort_by(|a, b| a.0.total_cmp(&b.0));
        rows.map(|(_, title)| title).concat()
    };
    assert_eq!(order(&app), "ABC");
    click(&mut app, "제목 ▲");
    assert_eq!(order(&app), "CBA");
    click(&mut app, "아티스트");
    assert_eq!(order(&app), "BAC");
    click(&mut app, "앨범");
    assert_eq!(order(&app), "CBA");
    click(&mut app, "앨범 ▲");
    assert_eq!(order(&app), "ABC");
    click(&mut app, "앨범 ▼");

    // 이어서 고르기와 재생목록에 담기도 보이는 순서를 따른다.
    click(&mut app, "C");
    app.get_by_label("B")
        .click_modifiers(egui::Modifiers::SHIFT);
    app.run_steps(3);
    assert!(app.query_by_label("2곡 고름").is_some());
    click(&mut app, "재생목록에 넣기");
    click(&mut app, "새 재생목록에 넣기");
    let draft = &app.state().playlists.drafts()[0];
    let titles: Vec<_> = draft
        .songs
        .iter()
        .map(|id| {
            let songs = fixture.songs();
            songs.into_iter().find(|song| song.id == *id).unwrap().title
        })
        .collect();
    assert_eq!(titles, ["C", "B"]);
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
        app.query_all_by_label_contains(" 복원").count() == 3
    });
}

/// 곡들이 이미 들어 있는 아이팟으로 곡 목록 화면을 연다. 사진은 없다.
fn library_app(fixture: &Fixture, songs: &[(&str, &str, &str)]) -> Harness<'static, App> {
    let mp3s: Vec<AudioFile> = songs
        .iter()
        .enumerate()
        .map(|(i, (title, artist, album))| {
            let path = fixture.mp3(&format!("ipod/{i}.mp3"), title, artist, album);
            AudioFile::read(&path).unwrap()
        })
        .collect();
    let songs: Vec<_> = mp3s
        .iter()
        .map(|mp3| SongToAdd {
            audio: mp3,
            cover: None,
        })
        .collect();
    let backup = fixture.temp.path().join("setup");
    add_songs(&fixture.device, &songs, &backup, |_| {}).unwrap();

    let mut app = fixture.app();
    let tab = format!("아이팟 곡 목록 ({})", songs.len());
    wait_for(&mut app, &tab);
    click(&mut app, &tab);
    app
}

const SONGS: [(&str, &str, &str); 4] = [
    ("A", "가수", "앨범"),
    ("B", "가수", "앨범"),
    ("C", "다른 가수", "다른 앨범"),
    ("D", "다른 가수", "앨범"),
];

#[test]
fn fills_covers_of_songs_on_the_ipod() {
    let fixture = Fixture::new();
    let mut app = library_app(&fixture, &SONGS);
    assert!(
        app.query_by_label("모두 4곡, 0.0GB. 사진 없는 곡 4곡")
            .is_some()
    );

    click(&mut app, "A 고르기");
    click(&mut app, "같은 앨범 고르기");
    assert!(
        app.query_by_label("2곡 고름").is_some(),
        "아티스트가 다르면 뺀다"
    );
    click(&mut app, "표지 검색");
    wait_enabled(&mut app, "DJ & DOC - First");
    click(&mut app, "DJ & DOC - First");
    wait_enabled(&mut app, "이 표지 쓰기");
    click(&mut app, "이 표지 쓰기");
    assert!(app.query_by_label("A 새 사진").is_some());
    assert!(!fixture.songs()[0].has_artwork, "아직 쓰지 않았다");

    // 그림을 창에 놓으면 고른 곡의 표지가 된다.
    click(&mut app, "모두 고르기");
    click(&mut app, "모두 고르기");
    click(&mut app, "C 고르기");
    let cover = fixture.temp.path().join("cover.png");
    fs::write(&cover, image([1, 2, 3])).unwrap();
    drop_files(&mut app, &[&cover]);
    wait_for(&mut app, "3곡의 사진을 아이팟에 쓰기");
    screenshot(&mut app, "10-사진-채우기");
    click(&mut app, "사진 없는 곡만");
    assert!(app.query_by_label("D").is_some());
    assert!(app.query_by_label("C").is_none());

    click(&mut app, "3곡의 사진을 아이팟에 쓰기");
    wait_for(&mut app, "3곡에 앨범 사진을 넣었습니다");
    let artwork: Vec<_> = fixture
        .songs()
        .iter()
        .map(|song| song.has_artwork)
        .collect();
    assert_eq!(artwork, [true, true, true, false]);
    wait_for(&mut app, "사진 없는 곡 1곡");
    assert!(app.query_by_label_contains("아이팟에 쓰기").is_none());
    click(&mut app, "사진 없는 곡만");
    for (title, has_picture) in [("A", true), ("B", true), ("C", true), ("D", false)] {
        let label = format!("{title} 사진");
        assert_eq!(app.query_by_label(&label).is_some(), has_picture, "{title}");
    }
    screenshot(&mut app, "21-썸네일");
}

#[test]
fn finds_covers_inside_music_files() {
    let fixture = Fixture::new();
    let plain = fixture.mp3("plain.mp3", "Plain", "가수", "앨범");
    let with_cover = fixture.temp.path().join("cover.mp3");
    testing::write_mp3_with_cover(&with_cover, "Covered", &image([9, 200, 9]));
    let mp3s = [plain, with_cover].map(|path| AudioFile::read(&path).unwrap());
    let songs = [0, 1].map(|i| SongToAdd {
        audio: &mp3s[i],
        cover: None,
    });
    let backup = fixture.temp.path().join("setup");
    add_songs(&fixture.device, &songs, &backup, |_| {}).unwrap();
    let mut app = fixture.app();
    wait_for(&mut app, "아이팟 곡 목록 (2)");
    click(&mut app, "아이팟 곡 목록 (2)");
    click(&mut app, "파일 안의 사진 찾기");
    wait_for(&mut app, "1곡의 사진을 찾았습니다");
    assert!(app.query_by_label("Covered 새 사진").is_some());
    click(&mut app, "1곡의 사진을 아이팟에 쓰기");
    wait_for(&mut app, "1곡에 앨범 사진을 넣었습니다");
    let artwork: Vec<_> = fixture
        .songs()
        .iter()
        .map(|song| song.has_artwork)
        .collect();
    assert_eq!(artwork, [true, false]);
}

#[test]
fn removes_songs_and_brings_them_back() {
    let fixture = Fixture::new();
    let mut app = library_app(&fixture, &SONGS);
    let original = fixture.songs();
    // 줄을 누르고, Shift를 눌러 이어서 고른다.
    click(&mut app, "B");
    app.get_by_label("D")
        .click_modifiers(egui::Modifiers::SHIFT);
    app.run_steps(3);
    assert!(app.query_by_label("3곡 고름").is_some());
    app.get_by_label("C")
        .click_modifiers(egui::Modifiers::COMMAND);
    app.run_steps(3);
    assert!(app.query_by_label("2곡 고름").is_some());

    click(&mut app, "삭제…");
    assert!(app.query_by_label("아이팟에서 2곡을 지울까요?").is_some());
    screenshot(&mut app, "11-삭제-확인");
    click(&mut app, "취소");
    assert_eq!(fixture.songs(), original);
    app.key_press(egui::Key::Delete);
    app.run_steps(3);
    click(&mut app, "지우기");
    wait_for(&mut app, "2곡을 지웠습니다");
    wait_for(&mut app, "아이팟 곡 목록 (2)");
    let titles: Vec<_> = fixture.songs().into_iter().map(|song| song.title).collect();
    assert_eq!(titles, ["A", "C"]);
    assert!(app.query_by_label_contains("곡 고름").is_none());

    click(&mut app, "백업");
    wait_for(&mut app, "지운 2곡의 음악 파일 포함");
    screenshot(&mut app, "12-삭제한-뒤의-백업");
    let restore = app.query_all_by_label_contains("곡 지우기 전 20");
    let is_restore = |node: &egui_kittest::Node| {
        let label = node.accesskit_node().label();
        label.is_some_and(|label| label.ends_with("복원"))
    };
    restore.into_iter().find(is_restore).unwrap().click();
    app.run_steps(3);
    click(&mut app, "되돌리기");
    wait_for(&mut app, "복원했습니다");
    assert_eq!(fixture.songs(), original, "음악 파일도 돌아온다");
}

#[test]
fn makes_and_edits_a_playlist() {
    let fixture = Fixture::new();
    let mut app = library_app(&fixture, &SONGS);
    let playlists = || {
        let listing = list_songs(&fixture.device).unwrap();
        let title = |id: &i64| {
            let song = listing.songs.iter().find(|song| song.id == *id);
            song.unwrap().title.clone()
        };
        let read = |list: &Playlist| (list.name.clone(), list.songs.iter().map(title).collect());
        listing
            .playlists
            .iter()
            .map(read)
            .collect::<Vec<(_, Vec<_>)>>()
    };
    for title in ["C 고르기", "A 고르기", "B 고르기"] {
        click(&mut app, title);
    }
    click(&mut app, "재생목록에 넣기");
    click(&mut app, "새 재생목록에 넣기");
    wait_for(&mut app, "‘새 재생목록’에 3곡을 담았습니다");
    assert!(playlists().is_empty(), "저장하기 전에는 쓰지 않는다");

    click(&mut app, "재생목록");
    app.get_by_label("이름").focus();
    app.step();
    app.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    app.step();
    app.get_by_label("이름").type_text("산책");
    app.run_steps(3);
    click(&mut app, "C 위로");
    click(&mut app, "A 빼기");
    screenshot(&mut app, "13-재생목록");
    click(&mut app, "아이팟에 저장");
    wait_for(&mut app, "재생목록을 아이팟에 저장했습니다");
    assert_eq!(playlists(), [("산책".into(), vec!["C".into(), "B".into()])]);
    wait(&mut app, "다시 읽기", |app| {
        !app.state().playlists.is_outdated()
    });
    assert!(app.query_by_label("아이팟에 저장").is_none());

    // 끌어서 순서를 바꾼다.
    let from = app.get_by_label("B 위로").rect().center() - vec2(300.0, 0.0);
    let to = app.get_by_label("C 위로").rect().center_top() - vec2(300.0, 0.0);
    app.drag_at(from);
    app.run_steps(2);
    app.hover_at(to);
    app.run_steps(2);
    app.drop_at(to);
    app.run_steps(3);
    click(&mut app, "아이팟에 저장");
    wait(&mut app, "순서 저장", |app| {
        app.state().busy.is_none() && !app.state().playlists.has_changes()
    });
    assert_eq!(playlists(), [("산책".into(), vec!["B".into(), "C".into()])]);

    wait(&mut app, "다시 읽기", |app| {
        !app.state().playlists.is_outdated()
    });
    click(&mut app, "재생목록 삭제");
    assert_eq!(playlists().len(), 1);
    click(&mut app, "변경 취소");
    assert!(app.query_by_label("산책 (2)").is_some());
    click(&mut app, "재생목록 삭제");
    click(&mut app, "아이팟에 저장");
    wait(&mut app, "삭제 저장", |app| app.state().busy.is_none());
    assert!(playlists().is_empty());
}

/// 진짜 마우스처럼 가리키고 누른다.
#[test]
fn edits_song_info() {
    let fixture = Fixture::new();
    let mut app = library_app(&fixture, &SONGS);
    let retype = |app: &mut Harness<App>, label: &str, text: &str| {
        // 표의 머리글에도 같은 글이 있다.
        let field = egui::accesskit::Role::TextInput;
        app.get_by_role_and_label(field, label).focus();
        app.step();
        app.key_combination_modifiers(egui::Modifiers::COMMAND, &[egui::Key::A]);
        app.step();
        app.get_by_role_and_label(field, label).type_text(text);
        app.run_steps(3);
    };
    let is_disabled = |app: &Harness<App>, label: &str| {
        let node = app.get_by_label(label);
        node.accesskit_node().is_disabled()
    };

    // 한 곡은 제목까지 고친다.
    click(&mut app, "A");
    click(&mut app, "정보 고치기…");
    assert!(app.query_by_label("곡 정보 고치기").is_some());
    assert!(is_disabled(&app, "아이팟에 저장"), "바꾼 것이 없다");
    retype(&mut app, "제목", " ");
    assert!(is_disabled(&app, "아이팟에 저장"), "제목이 비었다");
    retype(&mut app, "제목", "Z 고친 제목");
    screenshot(&mut app, "27-정보-고치기");
    app.key_press(egui::Key::Enter);
    app.run_steps(3);
    wait_for(&mut app, "1곡의 정보를 고쳤습니다");
    wait(&mut app, "새 목록", |app| {
        app.query_by_label("Z 고친 제목").is_some()
    });
    assert!(
        fixture
            .temp
            .path()
            .join("backups")
            .read_dir()
            .unwrap()
            .any(|entry| entry
                .unwrap()
                .path()
                .to_string_lossy()
                .ends_with("_before-editing"))
    );

    // 여러 곡은 고친 칸만 바꾼다.
    app.get_by_label("C")
        .click_modifiers(egui::Modifiers::COMMAND);
    app.run_steps(3);
    click(&mut app, "정보 고치기…");
    assert!(app.query_by_label("2곡의 정보 고치기").is_some());
    assert!(app.query_by_label("앨범 아티스트").is_some());
    retype(&mut app, "앨범", "모음");
    screenshot(&mut app, "28-여러-곡-고치기");
    click(&mut app, "아이팟에 저장");
    wait_for(&mut app, "2곡의 정보를 고쳤습니다");
    let songs = fixture.songs();
    let info = |title: &str| {
        let song = songs.iter().find(|song| song.title == title).unwrap();
        (song.artist.clone().unwrap(), song.album.clone().unwrap())
    };
    assert_eq!(info("Z 고친 제목"), ("가수".into(), "모음".into()));
    assert_eq!(info("C"), ("다른 가수".into(), "모음".into()));
    assert_eq!(info("B"), ("가수".into(), "앨범".into()));

    // 취소하면 그대로다.
    wait_enabled(&mut app, "정보 고치기…");
    click(&mut app, "정보 고치기…");
    retype(&mut app, "앨범", "취소할 이름");
    click(&mut app, "취소");
    assert!(app.state().tag_editor.is_none());
    assert_eq!(fixture.songs(), songs);
}

#[test]
fn copies_songs_to_the_pc() {
    let fixture = Fixture::new();
    let mut app = library_app(&fixture, &SONGS);
    let folder = fixture.temp.path().join("exported");
    fs::create_dir(&folder).unwrap();
    let before = fixture.songs();
    let ids: Vec<i64> = before[..2].iter().map(|song| song.id).collect();
    app.state_mut().export_songs(&ids, folder.clone());
    wait_for(&mut app, "2곡을 저장했습니다");
    screenshot(&mut app, "29-PC에-저장");
    let source = fixture.device.music_dir().join(&before[0].location);
    let saved = fs::read(folder.join("가수 - A.mp3")).unwrap();
    assert_eq!(saved, fs::read(source).unwrap());

    let ids: Vec<i64> = before.iter().map(|song| song.id).collect();
    app.state_mut().export_songs(&ids, folder.clone());
    wait_for(&mut app, "이미 있는 2곡은 그대로");
    assert_eq!(folder.read_dir().unwrap().count(), 4);
    assert_eq!(fixture.songs(), before);
}

#[test]
fn levels_volumes() {
    let fixture = Fixture::new();
    let mut app = library_app(&fixture, &SONGS);
    assert!(
        app.query_by_label("음량 맞추기").is_none(),
        "넣을 때 이미 맞췄다"
    );
    drop(app);
    testing::forget_volumes(&fixture.device);
    app = fixture.app();
    wait_for(&mut app, "아이팟 곡 목록 (4)");
    click(&mut app, "아이팟 곡 목록 (4)");
    screenshot(&mut app, "30-음량-맞추기");
    click(&mut app, "음량 맞추기");
    wait_for(&mut app, "4곡의 음량을 맞췄습니다");
    screenshot(&mut app, "31-음량을-맞춘-뒤");
    assert!(fixture.songs().iter().all(|song| song.has_volume));
    wait(&mut app, "새 목록", |app| {
        app.query_by_label("음량 맞추기").is_none()
    });
}

/// 도구 줄은 그림뿐이라, 누를 수 없을 때도 무엇을 하는 단추인지 알 수 있어야 한다.
#[test]
fn explains_the_tool_buttons() {
    let mut fixture = Fixture::new();
    // 가장 좁은 창.
    fixture.window = vec2(900.0, 600.0);
    drop(library_app(&fixture, &SONGS));
    testing::forget_volumes(&fixture.device);
    let mut app = fixture.app();
    wait_for(&mut app, "아이팟 곡 목록 (4)");
    click(&mut app, "아이팟 곡 목록 (4)");

    let tools = [
        "모두 고르기",
        "같은 앨범 고르기",
        "표지 검색",
        "사진 파일…",
        "재생목록에 넣기",
        "정보 고치기…",
        "PC에 저장…",
        "삭제…",
        "파일 안의 사진 찾기",
        "음량 맞추기",
    ];
    let rects = tools.map(|tool| app.get_by_label(tool).rect());
    for (tool, pair) in tools.iter().zip(rects.windows(2)) {
        assert_eq!(pair[0].top(), pair[1].top(), "{tool}: 한 줄에 놓인다");
        assert!(pair[0].right() <= pair[1].left(), "{tool}: 겹치지 않는다");
    }
    assert!(rects[tools.len() - 1].right() < fixture.window.x);

    let hint = "먼저 곡을 고르세요";
    let hover = |app: &mut Harness<App>, tool: &str, description: &str| {
        let place = app.get_by_label(tool).rect().center();
        app.hover_at(place);
        wait_for(app, description);
    };
    hover(&mut app, "삭제…", "지우기 전에 한 번 더 묻습니다");
    assert!(app.query_by_label(hint).is_some());
    screenshot(&mut app, "32-누를-수-없는-단추-설명");
    click(&mut app, "A 고르기");
    hover(&mut app, "표지 검색", "인터넷에서 찾습니다");
    assert!(app.query_by_label(hint).is_none());
    screenshot(&mut app, "33-단추-설명");
}

#[test]
fn keeps_backups_only_when_asked() {
    use std::os::windows::fs::OpenOptionsExt;

    let mut fixture = Fixture::new();
    // 가장 좁은 창.
    fixture.window = vec2(900.0, 600.0);
    let folder = fixture.temp.path().join("backups");
    let backups = || fs::read_dir(&folder).map_or(0, |entries| entries.count());
    let mut app = library_app(&fixture, &SONGS);

    // 처음에는 켜져 있다. 끄고 고치면 백업이 남지 않는다.
    let edit_title = |app: &mut Harness<App>, title: &str| {
        wait_enabled(app, "정보 고치기…");
        click(app, "정보 고치기…");
        app.get_by_label("제목").type_text(title);
        app.run_steps(3);
    };
    click(&mut app, "A");
    edit_title(&mut app, "가");
    click(&mut app, "먼저 백업");
    screenshot(&mut app, "34-백업-끄고-고치기");
    click(&mut app, "아이팟에 저장");
    wait_for(&mut app, "1곡의 정보를 고쳤습니다");
    assert!(fixture.songs().iter().any(|song| song.title.contains('가')));
    assert_eq!(backups(), 0);

    // 앱을 다시 켜도 꺼져 있다.
    drop(app);
    app = fixture.app();
    wait_for(&mut app, "아이팟 곡 목록 (4)");
    let song = fixture.mp3("new.mp3", "E", "가수", "앨범");
    drop_files(&mut app, &[&song]);
    wait_for(&mut app, "아이팟에 1곡 넣기");
    let row = ["목록 비우기", "먼저 백업", "아이팟에 1곡 넣기"];
    let row = row.map(|label| app.get_by_label(label).rect());
    assert!(row[0].right() <= row[1].left() && row[1].right() <= row[2].left());
    screenshot(&mut app, "35-백업-끄고-넣기");
    click(&mut app, "아이팟에 1곡 넣기");
    wait_for(&mut app, "1곡을 넣었습니다");
    assert_eq!((fixture.songs().len(), backups()), (5, 0));

    // 끄고 지우다가 실패해도 아이팟은 처음으로 돌아온다.
    wait_for(&mut app, "아이팟 곡 목록 (5)");
    click(&mut app, "아이팟 곡 목록 (5)");
    let before = fixture.songs();
    let b = before.iter().find(|song| song.title == "B").unwrap();
    const FILE_SHARE_READ: u32 = 1;
    let held = fs::OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ)
        .open(fixture.device.music_dir().join(&b.location))
        .unwrap();
    click(&mut app, "B");
    click(&mut app, "삭제…");
    assert!(app.query_by_label_contains("되살릴 수 없습니다").is_some());
    screenshot(&mut app, "36-백업-끄고-지우기");
    click(&mut app, "지우기");
    wait(&mut app, "실패", |app| app.state().busy.is_none());
    drop(held);
    assert_eq!(fixture.songs(), before);
    assert_eq!(backups(), 0);

    // 끄고 지우면 되돌릴 수 있다고 하지 않는다.
    wait_enabled(&mut app, "삭제…");
    click(&mut app, "삭제…");
    click(&mut app, "지우기");
    wait_for(&mut app, "1곡을 지웠습니다");
    assert!(app.query_by_label_contains("되돌릴 수 있습니다").is_none());
    assert_eq!((fixture.songs().len(), backups()), (4, 0));

    // 백업 화면에서 다시 켜면 남는다.
    click(&mut app, "백업");
    screenshot(&mut app, "37-백업-꺼짐");
    click(&mut app, "아이팟을 고치기 전마다 이 PC에 백업");
    wait_for(&mut app, "아이팟 곡 목록 (4)");
    click(&mut app, "아이팟 곡 목록 (4)");
    click(&mut app, "C");
    edit_title(&mut app, "다");
    screenshot(&mut app, "38-백업-켜고-고치기");
    click(&mut app, "아이팟에 저장");
    wait_for(&mut app, "1곡의 정보를 고쳤습니다");
    assert_eq!(backups(), 1);
}

fn press(app: &mut Harness<App>, place: egui::Pos2) {
    app.hover_at(place);
    app.drag_at(place);
    app.drop_at(place);
    app.run_steps(3);
}

fn key(app: &mut Harness<App>, key: egui::Key) {
    app.key_press(key);
    app.run_steps(3);
}

/// 아이팟 곡 목록에서 고른 곡들의 제목.
fn selected(app: &Harness<App>, count: usize) -> Vec<String> {
    let app = app.state();
    let Some(Ok(library)) = &app.connected().unwrap().library else {
        panic!("곡 목록을 읽지 않았다");
    };
    let songs = library.listing.songs.iter();
    let chosen: Vec<String> = songs
        .filter(|song| app.selection.contains(song.id))
        .map(|song| song.title.clone())
        .collect();
    assert_eq!(chosen.len(), count, "{chosen:?}");
    chosen
}

#[test]
fn moves_through_the_song_list_with_the_keyboard() {
    use egui::{Key, Modifiers};
    let fixture = Fixture::new();
    let titles: Vec<String> = (0..60).map(|i| format!("곡 {i:02}")).collect();
    let songs: Vec<_> = titles.iter().map(|t| (&t[..], "가수", "앨범")).collect();
    let mut app = library_app(&fixture, &songs);

    key(&mut app, Key::ArrowDown);
    assert_eq!(selected(&app, 1), ["곡 00"], "처음에는 첫 곡을 고른다");
    key(&mut app, Key::ArrowDown);
    key(&mut app, Key::ArrowDown);
    key(&mut app, Key::ArrowUp);
    assert_eq!(selected(&app, 1), ["곡 01"]);
    key(&mut app, Key::End);
    assert_eq!(selected(&app, 1), ["곡 59"]);
    app.run_steps(30);
    // 고른 곡이 보이게 목록이 움직인다.
    let window = app.ctx.content_rect();
    assert!(window.contains_rect(app.get_by_label("곡 59").rect()));
    assert!(app.query_by_label("곡 01").is_none());
    key(&mut app, Key::PageUp);
    let page_up = selected(&app, 1).remove(0);
    assert!(("곡 40"..="곡 55").contains(&&page_up[..]), "{page_up}");
    key(&mut app, Key::PageDown);
    assert_eq!(selected(&app, 1), ["곡 59"]);
    key(&mut app, Key::Home);
    app.run_steps(30);
    assert_eq!(selected(&app, 1), ["곡 00"]);
    assert!(window.contains_rect(app.get_by_label("곡 00").rect()));

    // Shift를 누르면 이어서 고른다.
    app.key_press_modifiers(Modifiers::SHIFT, Key::ArrowDown);
    app.run_steps(3);
    app.key_press_modifiers(Modifiers::SHIFT, Key::ArrowDown);
    app.run_steps(3);
    assert_eq!(selected(&app, 3), ["곡 00", "곡 01", "곡 02"]);
    screenshot(&mut app, "22-키보드로-고르기");
    app.key_press_modifiers(Modifiers::COMMAND, Key::A);
    app.run_steps(3);
    selected(&app, 60);

    // 찾는 칸에서 아래로 내려가면 찾은 곡을 고르고, Home은 글자 사이를 움직인다.
    app.get_by_label("찾기").focus();
    app.step();
    app.get_by_label("찾기").type_text("곡 3");
    app.run_steps(3);
    key(&mut app, Key::Home);
    selected(&app, 60);
    key(&mut app, Key::ArrowDown);
    assert_eq!(selected(&app, 1), ["곡 30"]);
    key(&mut app, Key::End);
    assert_eq!(selected(&app, 1), ["곡 39"]);
}

#[test]
fn deletes_with_the_keyboard_after_using_other_controls() {
    use egui::Key;
    let fixture = Fixture::new();
    let mut app = library_app(&fixture, &SONGS);
    key(&mut app, Key::Delete);
    assert!(app.query_by_label("지울 곡을 먼저 골라 주세요.").is_some());

    // v0.2.1에서는 단추나 체크 상자에 초점이 있으면 Delete가 듣지 않았다.
    let row = app.get_by_label("B").rect().center();
    press(&mut app, row);
    key(&mut app, Key::Tab);
    assert!(app.ctx.memory(|memory| memory.focused().is_some()));
    key(&mut app, Key::Delete);
    assert!(app.query_by_label("아이팟에서 1곡을 지울까요?").is_some());
    // 확인하는 창이 떠 있는 동안에는 뒤의 목록이 움직이지 않는다.
    key(&mut app, Key::ArrowDown);
    assert_eq!(selected(&app, 1), ["B"]);
    click(&mut app, "취소");

    // 글자를 입력하는 중에는 글자만 지운다.
    app.get_by_label("찾기").focus();
    app.run_steps(2);
    key(&mut app, Key::Delete);
    assert!(app.query_by_label_contains("지울까요?").is_none());

    key(&mut app, Key::ArrowDown);
    assert_eq!(
        selected(&app, 1),
        ["C"],
        "초점이 있던 곳과 상관없이 움직인다"
    );
    key(&mut app, Key::Delete);
    click(&mut app, "지우기");
    wait_for(&mut app, "1곡을 지웠습니다");
    assert_eq!(fixture.songs().len(), 3);
}

#[test]
fn moves_through_the_other_lists_with_the_keyboard() {
    use egui::Key;
    let fixture = Fixture::new();
    let songs = ["1.mp3", "2.mp3", "3.mp3"].map(|name| fixture.mp3(name, name, "가수", "앨범"));
    let mut app = library_app(&fixture, &SONGS);
    app.key_press_modifiers(egui::Modifiers::COMMAND, Key::A);
    app.run_steps(3);
    click(&mut app, "재생목록에 넣기");
    click(&mut app, "새 재생목록에 넣기");
    click(&mut app, "재생목록");
    let list = |app: &Harness<App>| {
        let playlists = &app.state().playlists;
        (playlists.selected_song, playlists.drafts()[0].songs.len())
    };
    key(&mut app, Key::End);
    assert_eq!(list(&app), (Some(3), 4));
    key(&mut app, Key::Delete);
    assert_eq!(
        list(&app),
        (Some(2), 3),
        "아이팟의 곡이 아니라 목록에서 뺀다"
    );
    key(&mut app, Key::Home);
    key(&mut app, Key::ArrowDown);
    assert_eq!(list(&app), (Some(1), 3));
    assert_eq!(fixture.songs().len(), 4);
    // 고른 곡을 스페이스 키로 듣는다.
    key(&mut app, Key::Space);
    wait_for(&mut app, "일시 정지 B");
    assert_eq!(fixture.speaker.heard().songs.len(), 1);
    click(&mut app, "재생 끝내기");

    drop_files(&mut app, &[&songs[0], &songs[1], &songs[2]]);
    wait(&mut app, "세 곡", |app| {
        app.state().queue.songs().len() == 3
    });
    let title = |app: &Harness<App>| {
        let song = app.state().queue.selected_song().unwrap();
        song.fields.title.clone()
    };
    key(&mut app, Key::End);
    assert_eq!(title(&app), "3.mp3");
    key(&mut app, Key::ArrowUp);
    key(&mut app, Key::Delete);
    assert_eq!(title(&app), "3.mp3");
    assert_eq!(app.state().queue.songs().len(), 2);
}

#[test]
fn plays_songs() {
    use egui::Key;
    let fixture = Fixture::new();
    let mut app = library_app(&fixture, &SONGS);
    let speaker = fixture.speaker.clone();
    let on_ipod = |title: &str| {
        let song = fixture.songs().into_iter().find(|song| song.title == title);
        fs::read(fixture.device.music_dir().join(song.unwrap().location)).unwrap()
    };
    assert!(app.query_by_label("재생 위치").is_none());
    click(&mut app, "재생 B");
    wait_for(&mut app, "일시 정지 B");
    assert_eq!(speaker.heard().songs[0][..], on_ipod("B")[..]);
    assert!(app.query_by_label("재생 위치").is_some());
    screenshot(&mut app, "23-재생");

    // 스페이스 키와 단추로 멈추고 이어 간다.
    key(&mut app, Key::Space);
    assert!(speaker.heard().is_paused);
    click(&mut app, "재생 B");
    assert!(!speaker.heard().is_paused);
    click(&mut app, "일시 정지");
    assert!(speaker.heard().is_paused);
    assert_eq!(speaker.heard().songs.len(), 1);

    // 막대를 눌러 가운데로 옮긴다.
    let bar = app.get_by_label("재생 위치").rect().center();
    press(&mut app, bar);
    let length = fixture.songs()[1].duration_ms as f32 / 1000.0;
    let position = speaker.heard().position.as_secs_f32();
    assert!(
        (position - length / 2.0).abs() < length * 0.05,
        "{position}"
    );
    let quiet = app.get_by_label("음량").rect().left_center() + vec2(7.0, 0.0);
    press(&mut app, quiet);
    assert!(speaker.heard().volume < 0.05);

    // 다른 곡을 두 번 누르면 그 곡을 듣는다.
    let pos = app.get_by_label("C").rect().center();
    app.hover_at(pos);
    for pressed in [true, false, true, false] {
        app.input_mut().events.push(egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        });
    }
    app.step();
    wait_for(&mut app, "일시 정지 C");
    assert_eq!(speaker.heard().songs[1][..], on_ipod("C")[..]);
    // 끝까지 들으면 다음 곡으로 넘어간다.
    speaker.heard().is_finished = true;
    wait_for(&mut app, "일시 정지 D");
    assert_eq!(speaker.heard().songs[2][..], on_ipod("D")[..]);
    // 목록이 끝나면 멈추고, 다시 누르면 처음부터 듣는다.
    speaker.heard().is_finished = true;
    app.run_steps(3);
    assert!(app.query_by_label("일시 정지").is_none());
    key(&mut app, Key::Space);
    wait_for(&mut app, "일시 정지 D");
    assert_eq!(speaker.heard().songs.len(), 4);
    click(&mut app, "재생 끝내기");
    assert!(app.query_by_label("재생 위치").is_none());

    // 넣기 전인 곡도 들을 수 있다.
    let song = fixture.mp3("new.mp3", "New", "가수", "앨범");
    drop_files(&mut app, &[&song]);
    wait_for(&mut app, "아이팟에 1곡 넣기");
    click(&mut app, "재생 New");
    wait_for(&mut app, "일시 정지 New");
    assert_eq!(speaker.heard().songs[4][..], fs::read(&song).unwrap()[..]);

    // 읽을 수 없으면 까닭을 알린다.
    fs::remove_dir_all(fixture.device.music_dir()).unwrap();
    click(&mut app, "아이팟 곡 목록 (4)");
    click(&mut app, "재생 A");
    wait_for(&mut app, "곡을 재생하지 못했습니다");
    assert!(app.query_by_label("재생 위치").is_none());
}

#[test]
fn plays_through_the_list_it_started_from() {
    let fixture = Fixture::new();
    let mut app = library_app(&fixture, &SONGS);
    let speaker = fixture.speaker.clone();
    // 찾은 곡만 이어서 듣는다. 듣는 동안 다른 것을 찾아도 순서는 그대로다.
    app.get_by_label("찾기").focus();
    app.step();
    app.get_by_label("찾기").type_text("다른 가수");
    app.run_steps(3);
    click(&mut app, "재생 C");
    wait_for(&mut app, "일시 정지 C");
    app.state_mut().selection = Default::default();
    app.run_steps(3);
    click(&mut app, "다음 곡");
    wait_for(&mut app, "일시 정지 D");
    let next = app.get_by_label("다음 곡");
    assert!(next.accesskit_node().is_disabled(), "목록의 끝");

    // 조금 들었으면 처음으로, 막 시작했으면 앞 곡으로 돌아간다.
    speaker.heard().position = Duration::from_secs(5);
    click(&mut app, "이전 곡");
    assert_eq!(speaker.heard().position, Duration::ZERO);
    click(&mut app, "이전 곡");
    wait_for(&mut app, "일시 정지 C");
    assert_eq!(speaker.heard().songs.len(), 3);

    // 음량은 다음에 켤 때도 그대로다.
    let quiet = app.get_by_label("음량").rect().center();
    press(&mut app, quiet);
    app.run_steps(2);
    let volume = app.state().playback.volume();
    assert!((volume - 0.5).abs() < 0.05, "{volume}");
    assert_eq!(fixture.app().state().playback.volume(), volume);

    // 아이팟을 뽑으면 듣던 곡까지만 듣고 조용히 멈춘다.
    fixture.connected.lock().unwrap().clear();
    wait_for(&mut app, "아이팟 나노 6세대를 연결해 주세요");
    speaker.heard().is_finished = true;
    app.run_steps(3);
    assert!(app.query_by_label("일시 정지").is_none());
    assert_eq!(speaker.heard().songs.len(), 3);
    assert!(app.query_by_label_contains("재생하지 못했습니다").is_none());
}

#[test]
fn ejects_the_ipod() {
    let fixture = Fixture::new();
    let mut app = library_app(&fixture, &SONGS);
    screenshot(&mut app, "24-꺼내기");
    *fixture.in_use.lock().unwrap() = true;
    click(&mut app, "아이팟 꺼내기");
    wait_for(&mut app, "다른 프로그램이 아이팟을 쓰고 있습니다");
    assert!(app.state().connected().is_some());
    *fixture.in_use.lock().unwrap() = false;
    click(&mut app, "아이팟 꺼내기");
    wait_for(&mut app, "이제 케이블을 뽑아도 됩니다");
    assert!(app.state().connected().is_none());
    assert!(app.query_by_label("아이팟 꺼내기").is_none());
    // 다시 꽂으면 이어서 쓴다.
    thread::sleep(Duration::from_millis(2100));
    *fixture.connected.lock().unwrap() = vec![fixture.device.clone()];
    wait_for(&mut app, "아이팟 곡 목록 (4)");
}

#[test]
fn deletes_backups() {
    let fixture = Fixture::new();
    let backups = fixture.temp.path().join("backups");
    let create = |name: String| {
        ipod_core::Backup::create(&fixture.device, &backups.join(name)).unwrap();
    };
    for day in 1..=8 {
        create(format!("2026-01-{day:02}_120000_before-adding"));
    }
    let count = || fs::read_dir(&backups).unwrap().count();
    let mut app = fixture.app();
    wait_for(&mut app, "남은 공간");
    click(&mut app, "백업");
    wait_for(&mut app, "모두 8개");
    screenshot(&mut app, "25-백업");
    // 최근 다섯 개와 맨 처음 것만 남는다.
    click(&mut app, "오래된 백업 정리…");
    screenshot(&mut app, "26-백업-정리");
    assert!(app.query_by_label("오래된 백업 2개를 지울까요?").is_some());
    click(&mut app, "취소");
    assert_eq!(count(), 8);
    click(&mut app, "오래된 백업 정리…");
    click(&mut app, "지우기");
    wait_for(&mut app, "모두 6개");
    assert_eq!(count(), 6);
    assert!(app.query_by_label("오래된 백업 정리…").is_none());

    click(&mut app, "곡 넣기 전 2026년 1월 1일 12:00:00 지우기");
    screenshot(&mut app, "27-백업-지우기");
    click(&mut app, "지우기");
    wait_for(&mut app, "모두 5개");
    assert!(!backups.join("2026-01-01_120000_before-adding").exists());
}

/// 화면에 보이는 모든 글자.
fn texts(app: &Harness<App>) -> Vec<String> {
    let nodes = app.root().children_recursive();
    let texts = nodes.flat_map(|node| {
        let node = node.accesskit_node();
        [
            node.label(),
            node.value(),
            node.description(),
            node.placeholder().map(Into::into),
        ]
    });
    texts.flatten().collect()
}

/// 영어 화면을 모두 돌아보며 한글이 섞이지 않았는지 본다.
#[test]
#[ignore = "언어를 바꿔야 해서 `shows_only_english`가 따로 실행한다"]
fn english_tour() {
    assert!(is_english(), "MYOLDIPOD_LANG=en이 필요하다");
    let mut fixture = Fixture::new();
    fixture.window = vec2(900.0, 600.0);
    let check = |app: &mut Harness<App>, name: &str| {
        screenshot(app, &format!("en-{name}"));
        let is_hangul =
            |c: char| ('\u{3131}'..='\u{318e}').contains(&c) || ('가'..='힣').contains(&c);
        for text in texts(app) {
            assert!(!text.contains(is_hangul), "{name}: {text}");
        }
    };
    fixture.connected.lock().unwrap().clear();
    let mut app = fixture.app();
    wait_for(&mut app, "Connect your iPod nano");
    check(&mut app, "disconnected");
    for tab in ["Songs on iPod", "Playlists", "Backups"] {
        click(&mut app, tab);
        check(&mut app, &format!("disconnected {tab}"));
    }
    *fixture.connected.lock().unwrap() = vec![fixture.device.clone()];
    wait_for(&mut app, "No backups yet");
    check(&mut app, "no backups");
    click(&mut app, "Songs on iPod");
    wait_for(&mut app, "no songs on this iPod");
    check(&mut app, "no songs");
    click(&mut app, "Playlists");
    check(&mut app, "no playlists");

    let songs = ["One", "Two", "Three"].map(|title| {
        let path = fixture.mp3(&format!("{title}.mp3"), title, "Band", "First");
        testing::write_mp3(&path, title, "Band", "First");
        path
    });
    let broken = fixture.temp.path().join("broken.mp3");
    fs::write(&broken, "not an mp3").unwrap();
    drop_files(&mut app, &[&songs[0], &songs[1], &songs[2], &broken]);
    wait_for(&mut app, "Skipped broken.mp3");
    wait_for(&mut app, "Add 3 songs to iPod");
    check(&mut app, "queue");
    click(&mut app, "Find cover");
    wait_enabled(&mut app, "DJ & DOC - First");
    click(&mut app, "DJ & DOC - First");
    wait_enabled(&mut app, "Use this cover");
    click(&mut app, "Paste picture");
    wait_for(&mut app, "There is no copied picture");
    check(&mut app, "covers");
    click(&mut app, "Use this cover");
    click(&mut app, "Add 3 songs to iPod");
    wait_for(&mut app, "Added 3 songs.");
    wait_for(&mut app, "Songs on iPod (3)");
    check(&mut app, "added");

    click(&mut app, "Songs on iPod (3)");
    click(&mut app, "Play One");
    wait_for(&mut app, "Pause One");
    click(&mut app, "One");
    check(&mut app, "library");
    click(&mut app, "Add to playlist");
    check(&mut app, "playlist menu");
    click(&mut app, "To a new playlist");
    check(&mut app, "added to a playlist");
    click(&mut app, "Playlists");
    check(&mut app, "playlist");
    click(&mut app, "Save to iPod");
    wait_for(&mut app, "Playlists saved");
    check(&mut app, "playlist saved");
    click(&mut app, "Songs on iPod (3)");
    let folder = fixture.temp.path().join("exported");
    fs::create_dir(&folder).unwrap();
    let ids: Vec<i64> = fixture.songs().iter().map(|song| song.id).collect();
    for text in ["Copied 3 songs", "3 already there"] {
        app.state_mut().export_songs(&ids, folder.clone());
        wait_for(&mut app, text);
        check(&mut app, "copied to the PC");
    }
    click(&mut app, "Edit info…");
    check(&mut app, "edit info");
    app.get_by_label("Title").type_text(" more");
    app.run_steps(3);
    click(&mut app, "Save to iPod");
    wait_for(&mut app, "Updated 1 song.");
    check(&mut app, "edited info");
    app.get_by_label("Two")
        .click_modifiers(egui::Modifiers::COMMAND);
    app.run_steps(3);
    click(&mut app, "Edit info…");
    check(&mut app, "edit info of several songs");
    click(&mut app, "Cancel");
    click(&mut app, "Two");
    click(&mut app, "Delete…");
    check(&mut app, "delete");
    click(&mut app, "Back up");
    check(&mut app, "delete without a backup");
    click(&mut app, "Back up");
    click(&mut app, "Delete");
    wait_for(&mut app, "Deleted 1 song.");
    wait_for(&mut app, "Songs on iPod (2)");
    click(&mut app, "Backups");
    wait_for(&mut app, "includes 1 deleted song");
    check(&mut app, "backups");
    app.get_by_label_contains("Delete Before deleting songs")
        .click();
    app.run_steps(3);
    check(&mut app, "delete a backup");
    click(&mut app, "Cancel");
    app.get_by_label_contains("Restore Before deleting songs")
        .click();
    app.run_steps(3);
    check(&mut app, "restore");
    click(&mut app, "Restore");
    wait_for(&mut app, "Restored.");
    check(&mut app, "restored");
    for day in 1..=8 {
        let name = format!("2026-01-{day:02}_120000_before-adding");
        let folder = fixture.temp.path().join("backups").join(name);
        ipod_core::Backup::create(&fixture.device, &folder).unwrap();
    }
    click(&mut app, "Back up now");
    wait_for(&mut app, "Delete old backups…");
    click(&mut app, "Delete old backups…");
    check(&mut app, "delete old backups");
    click(&mut app, "Delete");
    wait_for(&mut app, "Deleted");
    wait_for(&mut app, "Songs on iPod (3)");
    testing::forget_volumes(&fixture.device);
    click(&mut app, "Back up now");
    wait_for(&mut app, "Backed up to");
    click(&mut app, "Songs on iPod (3)");
    wait_for(&mut app, "Level volume");
    check(&mut app, "volume to level");
    click(&mut app, "Level volume");
    wait_for(&mut app, "Leveled 3 songs.");
    check(&mut app, "leveled");
    click(&mut app, "Backups");
    wait_for(&mut app, "Restore Before leveling volume");
    check(&mut app, "all backup reasons");
    click(&mut app, "Eject iPod");
    wait_for(&mut app, "You can unplug the iPod now.");
    check(&mut app, "ejected");
}

#[test]
fn shows_only_english() {
    let tour = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "tests::english_tour", "--ignored"])
        .env("MYOLDIPOD_LANG", "en")
        .output()
        .unwrap();
    let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();
    let output = text(&tour.stdout) + &text(&tour.stderr);
    assert!(tour.status.success(), "{output}");
    assert!(output.contains("1 passed"), "{output}");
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

/// 실제 기기 백업의 사본에서 사진을 채우고, 재생목록을 만들고, 곡을 지운다. 가장 작은 창으로 본다.
#[test]
#[ignore = "실제 아이팟의 백업이 필요하다"]
fn edits_a_real_library() {
    let backup = PathBuf::from(std::env::var_os("MYOLDIPOD_BACKUP").expect("MYOLDIPOD_BACKUP"));
    let mut fixture = Fixture::new();
    let root = fixture.temp.path().join("real");
    fixture.device = testing::nano_from_backup(&backup, &root);
    fixture.window = vec2(900.0, 600.0);
    *fixture.connected.lock().unwrap() = vec![fixture.device.clone()];
    let before = fixture.songs();
    let mut app = fixture.app();
    wait_for(&mut app, "남은 공간");
    click(&mut app, &format!("아이팟 곡 목록 ({})", before.len()));
    click(&mut app, "사진 없는 곡만");
    click(&mut app, "모두 고르기");
    let cover = fixture.temp.path().join("cover.png");
    fs::write(&cover, image([30, 120, 200])).unwrap();
    drop_files(&mut app, &[&cover]);
    wait_for(&mut app, "의 사진을 아이팟에 쓰기");
    click(&mut app, "사진 없는 곡만");
    screenshot(&mut app, "14-실제-사진-채우기");
    let started = Instant::now();
    app.get_by_label_contains("의 사진을 아이팟에 쓰기").click();
    wait_for(&mut app, "앨범 사진을 넣었습니다");
    println!("사진을 쓰는 데 {:?}", started.elapsed());
    assert!(fixture.songs().iter().all(|song| song.has_artwork));

    wait_for(&mut app, "사진 없는 곡 0곡");
    click(&mut app, "재생목록에 넣기");
    click(&mut app, "새 재생목록에 넣기");
    click(&mut app, "재생목록");
    screenshot(&mut app, "15-실제-재생목록");
    // 마지막 곡까지 내려갈 수 있다.
    let last = before.iter().rfind(|song| !song.has_artwork).unwrap();
    for _ in 0..3 {
        app.hover_at(egui::pos2(500.0, 300.0));
        app.event(egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Page,
            delta: vec2(0.0, -100.0),
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Wheel,
            modifiers: egui::Modifiers::NONE,
        });
        app.run_steps(30);
    }
    screenshot(&mut app, "17-실제-재생목록-끝");
    let last = format!("{} 빼기", last.title);
    let last_row = app.get_by_label(&last);
    assert!(last_row.rect().bottom() < 600.0 - 100.0);
    click(&mut app, "아이팟에 저장");
    wait_for(&mut app, "재생목록을 아이팟에 저장했습니다");
    wait(&mut app, "다시 읽기", |app| {
        !app.state().playlists.is_outdated()
    });

    click(&mut app, &format!("아이팟 곡 목록 ({})", before.len()));
    click(&mut app, "삭제…");
    screenshot(&mut app, "16-실제-삭제");
    let started = Instant::now();
    click(&mut app, "지우기");
    wait_for(&mut app, "지웠습니다");
    println!("지우는 데 {:?}", started.elapsed());
    let kept: Vec<_> = before.into_iter().filter(|song| song.has_artwork).collect();
    assert_eq!(fixture.songs(), kept, "원래 사진이 있던 곡만 남는다");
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
        songs: vec![
            root.join("a.mp3"),
            root.join("b").join("1.mp3"),
            root.join("b").join("deep").join("2.MP3"),
        ],
        images: vec![root.join("x.jpeg")],
        others: 1,
    };
    assert_eq!(sort_dropped(&paths), expected);
}
