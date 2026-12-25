//! 곡을 PC에서 들어 본다.

use std::io::Cursor;
use std::path::PathBuf;
use std::time::Duration;

use eframe::egui::{
    self, Align, Align2, Color32, Layout, Panel, Sense, TextureHandle, Ui, Vec2, WidgetInfo,
    accesskit::Role, pos2, vec2,
};
use ipod_core::tr;
use rodio::{Decoder, DeviceSinkBuilder, MixerDeviceSink, Player};

use crate::theme::{self, icon};

/// 재생하고 있는 소리. 버리면 멈춘다.
pub trait Sound: Send {
    fn set_paused(&self, paused: bool);
    fn set_volume(&self, volume: f32);
    fn seek(&self, position: Duration);
    fn position(&self) -> Duration;
    /// 끝까지 재생했는지.
    fn is_finished(&self) -> bool;
}

/// Windows의 기본 스피커에서 나는 소리.
struct Playing {
    player: Player,
    /// 살아 있는 동안에만 소리가 난다.
    _device: MixerDeviceSink,
}

/// 음악 파일의 내용을 처음부터 재생한다. 장치를 여는 데 0.5초쯤 걸리므로 화면과 따로 부른다.
pub fn play_on_speaker(file: Vec<u8>) -> Result<Box<dyn Sound>, String> {
    let song = decode(file)?;
    // 이어폰을 꽂아 기본 장치가 바뀌었을 수 있어 재생할 때마다 연다.
    let mut device = DeviceSinkBuilder::open_default_sink().map_err(|_| {
        tr!(
            "no speakers or headphones were found",
            "스피커나 이어폰을 찾지 못했습니다"
        )
    })?;
    device.log_on_drop(false);
    let player = Player::connect_new(device.mixer());
    // 화면이 음량을 정할 때까지 소리를 내지 않는다.
    player.set_volume(0.0);
    player.append(song);
    Ok(Box::new(Playing {
        player,
        _device: device,
    }))
}

impl Sound for Playing {
    fn set_paused(&self, paused: bool) {
        match paused {
            true => self.player.pause(),
            false => self.player.play(),
        }
    }

    fn set_volume(&self, volume: f32) {
        self.player.set_volume(volume);
    }

    fn seek(&self, position: Duration) {
        // 옮기지 못하면 듣던 곳에서 이어 간다.
        let _ = self.player.try_seek(position);
    }

    fn position(&self) -> Duration {
        self.player.get_pos()
    }

    fn is_finished(&self) -> bool {
        self.player.empty()
    }
}

fn decode(file: Vec<u8>) -> Result<Decoder<Cursor<Vec<u8>>>, String> {
    let length = file.len() as u64;
    let is_mp4 = file.get(4..8) == Some(b"ftyp");
    Decoder::builder()
        .with_data(Cursor::new(file))
        .with_byte_len(length)
        .with_seekable(true)
        .with_hint(if is_mp4 { "m4a" } else { "mp3" })
        .build()
        .map_err(|error| error.to_string())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrackId {
    /// 아이팟에 있는 곡.
    Ipod(i64),
    /// 넣으려고 담아 둔 곡.
    Queue(u64),
}

#[derive(Clone)]
pub struct Track {
    pub id: TrackId,
    pub title: String,
    pub artist: String,
    pub duration: Duration,
    pub cover: Option<TextureHandle>,
    /// 음악 파일.
    pub path: PathBuf,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum State {
    /// 음악 파일을 읽고 스피커를 여는 중이다.
    Loading,
    Playing,
    Paused,
    /// 끝까지 들었다.
    Finished,
}

/// 재생 막대에서 시킨 일.
pub enum Command {
    /// 음악 파일을 준비해 이 번호로 `loaded`를 부른다.
    Load(u64, PathBuf),
    /// 다음 곡으로 넘어간다.
    Next,
    /// 앞 곡으로 돌아간다.
    Previous,
}

pub struct Playback {
    current: Option<(Track, State)>,
    sound: Option<Box<dyn Sound>>,
    /// 재생을 시작한 목록의 곡들. 그 뒤에 정렬하거나 찾아도 바뀌지 않는다.
    list: Vec<TrackId>,
    /// `list`에서 듣는 곡의 자리.
    index: usize,
    /// 곡을 고를 때마다 늘어난다. 늦게 준비된 다른 곡이 재생되지 않게 한다.
    generation: u64,
    /// 화면의 막대가 가리키는 음량.
    volume: f32,
}

impl Playback {
    /// 이만큼 듣고 나면 앞 곡으로 돌아가는 대신 처음부터 듣는다.
    const RESTART_AFTER: Duration = Duration::from_secs(3);

    pub fn new(volume: f32) -> Self {
        Self {
            current: None,
            sound: None,
            list: Vec::new(),
            index: 0,
            generation: 0,
            volume,
        }
    }

    pub fn volume(&self) -> f32 {
        self.volume
    }

    pub fn state_of(&self, id: TrackId) -> Option<State> {
        let (track, state) = self.current.as_ref()?;
        (track.id == id).then_some(*state)
    }

    /// 듣던 곡이 있는지.
    pub fn is_open(&self) -> bool {
        self.current.is_some()
    }

    /// 듣던 곡이면 멈추거나 이어 가고, 다른 곡이면 그 곡을 고른다. `list`는 이어서 들을 곡들이다.
    /// 음악 파일을 준비해야 하면 `loaded`에 넘길 번호와 파일의 위치를 돌려준다.
    pub fn toggle(&mut self, track: Track, list: Vec<TrackId>) -> Option<(u64, PathBuf)> {
        if self.state_of(track.id).is_some() {
            return self.toggle_current();
        }
        self.index = list.iter().position(|&id| id == track.id).unwrap_or(0);
        self.list = list;
        self.start(track)
    }

    /// 다음에 들을 곡들의 (자리, 곡). 가까운 것부터다.
    pub fn following(&self) -> Vec<(usize, TrackId)> {
        let list = self.list.iter().copied().enumerate();
        list.skip(self.index + 1).collect()
    }

    /// 앞에 있던 곡들의 (자리, 곡). 가까운 것부터다.
    pub fn preceding(&self) -> Vec<(usize, TrackId)> {
        let list = self.list.iter().copied().enumerate();
        let mut list: Vec<_> = list.take(self.index).collect();
        list.reverse();
        list
    }

    /// 목록의 `index`번째 곡인 `track`으로 옮긴다.
    pub fn go_to(&mut self, index: usize, track: Track) -> Option<(u64, PathBuf)> {
        self.index = index;
        self.start(track)
    }

    /// 듣던 곡을 처음으로 되돌린다. 막 시작한 곡이면 그대로 두고 `false`를 돌려준다.
    pub fn restart(&mut self) -> bool {
        match (&self.current, &self.sound) {
            (Some((_, State::Playing | State::Paused)), Some(sound))
                if sound.position() > Self::RESTART_AFTER =>
            {
                sound.seek(Duration::ZERO);
                true
            }
            _ => false,
        }
    }

    /// 듣던 곡이 방금 끝났는지. 창이 가려져 있어도 부른다.
    pub fn has_just_finished(&mut self, ctx: &egui::Context) -> bool {
        let Some((_, state @ State::Playing)) = &mut self.current else {
            return false;
        };
        ctx.request_repaint_after(Duration::from_millis(200));
        let finished = self.sound.as_ref().is_none_or(|sound| sound.is_finished());
        if finished {
            *state = State::Finished;
        }
        finished
    }

    pub fn toggle_current(&mut self) -> Option<(u64, PathBuf)> {
        let (track, state) = self.current.as_mut()?;
        match state {
            State::Loading => {}
            State::Playing => *state = State::Paused,
            State::Paused => *state = State::Playing,
            State::Finished => {
                let track = track.clone();
                return self.start(track);
            }
        }
        if let Some(sound) = &self.sound {
            sound.set_paused(*state == State::Paused);
        }
        None
    }

    fn start(&mut self, track: Track) -> Option<(u64, PathBuf)> {
        let path = track.path.clone();
        self.sound = None;
        self.current = Some((track, State::Loading));
        self.generation += 1;
        Some((self.generation, path))
    }

    pub fn loaded(
        &mut self,
        generation: u64,
        sound: Result<Box<dyn Sound>, String>,
    ) -> Result<(), String> {
        if generation != self.generation {
            return Ok(());
        }
        let Some((_, state)) = &mut self.current else {
            return Ok(());
        };
        match sound {
            Ok(sound) => {
                *state = State::Playing;
                self.sound = Some(sound);
                self.apply_volume();
                Ok(())
            }
            Err(error) => {
                self.close();
                Err(error)
            }
        }
    }

    /// 귀에는 가운데쯤이 절반 크기로 들리도록 제곱한 값을 스피커에 넘긴다.
    fn apply_volume(&self) {
        if let Some(sound) = &self.sound {
            sound.set_volume(self.volume * self.volume);
        }
    }

    /// 다른 아이팟을 연결하면 곡 번호의 뜻이 달라진다.
    pub fn forget_ipod(&mut self) {
        if let Some((track, _)) = &self.current
            && matches!(track.id, TrackId::Ipod(_))
        {
            self.close();
        }
    }

    pub fn close(&mut self) {
        self.sound = None;
        self.current = None;
    }

    /// 듣는 곡이 있으면 화면 아래에 재생 막대를 보여 준다.
    pub fn show(&mut self, ui: &mut Ui) -> Option<Command> {
        let (track, state) = self.current.clone()?;
        Panel::bottom("player")
            .frame(theme::bar_frame(ui))
            .show(ui, |ui| self.bar(ui, &track, state))
            .inner
    }

    fn bar(&mut self, ui: &mut Ui, track: &Track, state: State) -> Option<Command> {
        let mut command = None;
        let colors = theme::palette(ui);
        let narrow = ui.available_width() < 700.0;
        ui.horizontal(|ui| {
            ui.set_height(44.0);
            let (cover, _) = ui.allocate_exact_size(Vec2::splat(44.0), Sense::hover());
            theme::paint_cover(ui, cover, track.cover.as_ref(), icon::MUSIC);
            let width = if narrow { 130.0 } else { 210.0 };
            let (names, response) = ui.allocate_exact_size(vec2(width, 44.0), Sense::hover());
            let left = names.left() + 4.0;
            let (top, bottom) = (names.top() + 4.0, names.bottom() - 4.0);
            let title = pos2(left, top);
            let align = Align2::LEFT_TOP;
            theme::strong_text(ui, title, align, &track.title, 14.0, colors.text, width);
            let artist = pos2(left, bottom);
            let align = Align2::LEFT_BOTTOM;
            theme::text(ui, artist, align, &track.artist, 12.5, colors.weak, width);
            response.on_hover_text(format!("{} - {}", track.title, track.artist));

            ui.spacing_mut().item_spacing.x = 6.0;
            let step = |ui: &mut Ui, enabled: bool, glyph: &str, label: &str| {
                ui.add_enabled_ui(enabled, |ui| {
                    let button = theme::icon_button(ui, glyph, label);
                    button.on_hover_text(label).clicked()
                })
                .inner
            };
            let previous = tr!("Previous song", "이전 곡");
            if step(ui, true, icon::PREVIOUS, previous) {
                command = Some(Command::Previous);
            }
            if play_button(ui, state).clicked() {
                let load = self.toggle_current();
                command = load.map(|(generation, path)| Command::Load(generation, path));
            }
            let has_next = self.index + 1 < self.list.len();
            if step(ui, has_next, icon::NEXT, tr!("Next song", "다음 곡")) {
                command = Some(Command::Next);
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let close = tr!("Stop playing", "재생 끝내기");
                if theme::icon_button(ui, icon::CLOSE, close)
                    .on_hover_text(close)
                    .clicked()
                {
                    self.close();
                }
                let volume = self.volume;
                let label = tr!("Volume", "음량");
                if let Some(volume) = slider(ui, label, volume, if narrow { 50.0 } else { 80.0 }) {
                    self.volume = volume;
                    self.apply_volume();
                }
                let font = theme::icon_font(14.0);
                ui.label(egui::RichText::new(icon::VOLUME).font(font).weak());
                ui.add_space(8.0);

                let position = match state {
                    State::Loading => Duration::ZERO,
                    State::Finished => track.duration,
                    State::Playing | State::Paused => {
                        let position = self.sound.as_ref().map(|sound| sound.position());
                        position.unwrap_or_default().min(track.duration)
                    }
                };
                ui.label(egui::RichText::new(minutes(track.duration)).small().weak());
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    ui.label(egui::RichText::new(minutes(position)).small().weak());
                    let seconds = track.duration.as_secs_f32().max(0.001);
                    let fraction = position.as_secs_f32() / seconds;
                    let width = ui.available_width();
                    let label = tr!("Position", "재생 위치");
                    if let Some(fraction) = slider(ui, label, fraction, width)
                        && let Some(sound) = &self.sound
                    {
                        sound.seek(track.duration.mul_f32(fraction));
                    }
                });
            });
        });
        command
    }
}

fn minutes(time: Duration) -> String {
    let seconds = time.as_secs();
    format!("{}:{:02}", seconds / 60, seconds % 60)
}

fn play_button(ui: &mut Ui, state: State) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(38.0), Sense::click());
    let label = match state {
        State::Playing => tr!("Pause", "일시 정지"),
        _ => tr!("Play", "재생"),
    };
    response.widget_info(|| WidgetInfo::labeled(Role::Button, true, label));
    if state == State::Loading {
        egui::Spinner::new().paint_at(ui, rect.shrink(9.0));
        return response;
    }
    let tint = match response.hovered() {
        true => Color32::WHITE,
        false => Color32::from_gray(238),
    };
    theme::paint_gradient(ui, rect, 19, tint);
    let glyph = match state {
        State::Playing => icon::PAUSE,
        _ => icon::PLAY,
    };
    let font = theme::icon_font(15.0);
    let center = rect.center();
    ui.painter()
        .text(center, Align2::CENTER_CENTER, glyph, font, Color32::WHITE);
    response.on_hover_text(label)
}

/// 0부터 1까지의 값을 옮기는 가는 막대. 옮겼으면 새 값을 돌려준다.
fn slider(ui: &mut Ui, label: &str, value: f32, width: f32) -> Option<f32> {
    let size = vec2(width.max(24.0), 20.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click_and_drag());
    response.widget_info(|| WidgetInfo::slider(true, f64::from(value), label));
    let track = rect.shrink2(vec2(6.0, 8.0));
    let moved = response
        .interact_pointer_pos()
        .filter(|_| response.clicked() || response.dragged())
        .map(|pointer| ((pointer.x - track.left()) / track.width()).clamp(0.0, 1.0));
    let value = moved.unwrap_or(value).clamp(0.0, 1.0);
    theme::paint_progress(ui, track, value);
    if response.hovered() || response.dragged() {
        let knob = pos2(track.left() + track.width() * value, track.center().y);
        ui.painter().circle_filled(knob, 6.0, Color32::WHITE);
    }
    moved
}

/// 앨범 사진 위에 겹쳐 그리는 재생 단추. 사진을 가리키거나 듣는 중일 때만 보인다.
pub fn cover_button(
    ui: &mut Ui,
    rect: egui::Rect,
    id: impl egui::AsIdSalt,
    title: &str,
    state: Option<State>,
    show: bool,
) -> bool {
    let response = ui.interact(rect, ui.scope_id().with(id), Sense::click());
    let label = match state {
        Some(State::Playing) => format!("{} {title}", tr!("Pause", "일시 정지")),
        _ => format!("{} {title}", tr!("Play", "재생")),
    };
    let enabled = ui.is_enabled();
    response.widget_info(|| WidgetInfo::labeled(Role::Button, enabled, &label));
    if show || state.is_some() || response.hovered() {
        let radius = (rect.width() * 0.13).clamp(5.0, 14.0);
        let shade = Color32::from_black_alpha(130);
        ui.painter().rect_filled(rect, radius, shade);
        if state == Some(State::Loading) {
            let size = Vec2::splat(rect.width() * 0.5);
            let place = egui::Rect::from_center_size(rect.center(), size);
            egui::Spinner::new().paint_at(ui, place);
        } else {
            let glyph = match state {
                Some(State::Playing) => icon::PAUSE,
                _ => icon::PLAY,
            };
            let font = theme::icon_font(rect.width() * 0.42);
            let (center, align) = (rect.center(), Align2::CENTER_CENTER);
            ui.painter()
                .text(center, align, glyph, font, Color32::WHITE);
        }
    }
    response.clicked()
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::time::Instant;
    use std::{fs, thread};

    use rodio::Source;

    use super::*;

    fn mp3s(folder: &Path, found: &mut Vec<PathBuf>) {
        for entry in fs::read_dir(folder).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() {
                mp3s(&path, found);
            } else if path
                .extension()
                .is_some_and(|name| name.eq_ignore_ascii_case("mp3"))
            {
                found.push(path);
            }
        }
    }

    #[test]
    fn decodes_m4a() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("a.m4a");
        ipod_core::testing::write_m4a(&path, "Title", "Artist", "Album");
        let mut song = decode(fs::read(&path).unwrap()).unwrap();
        assert_eq!(song.sample_rate().get(), 44100);
        song.try_seek(Duration::from_secs(1)).unwrap();
        let rest: Vec<f32> = song.collect();
        assert!((80_000..100_000).contains(&rest.len()), "{}", rest.len());
        assert!(rest.iter().any(|sample| sample.abs() > 0.05));
    }

    #[test]
    fn decodes_mp3s_only() {
        let folder = tempfile::TempDir::new().unwrap();
        let path = folder.path().join("a.mp3");
        ipod_core::testing::write_mp3(&path, "Title", "Artist", "Album");
        let song = decode(fs::read(&path).unwrap()).unwrap();
        let samples = song.sample_rate().get() as usize * song.channels().get() as usize;
        assert!(song.count() > samples, "1초보다 길다");
        assert!(decode(b"not an mp3".to_vec()).is_err());
        assert!(decode(Vec::new()).is_err());
    }

    /// `MYOLDIPOD_MUSIC`의 모든 MP3를 읽고 가운데로 옮겨 본다.
    #[test]
    #[ignore = "실제 음악 폴더가 필요하다"]
    fn decodes_real_songs() {
        let folder = std::env::var_os("MYOLDIPOD_MUSIC").expect("MYOLDIPOD_MUSIC");
        let mut paths = Vec::new();
        mp3s(Path::new(&folder), &mut paths);
        let mut slowest = Duration::ZERO;
        let mut failed = Vec::new();
        for path in &paths {
            let mp3 = fs::read(path).unwrap();
            let length = ipod_core::AudioFile::read(path).map_or(0, |mp3| mp3.duration_ms());
            let started = Instant::now();
            let result = decode(mp3).and_then(|mut song| {
                let middle = Duration::from_millis(length / 2);
                song.try_seek(middle).map_err(|error| error.to_string())?;
                match song.take(20_000).count() {
                    20_000 => Ok(()),
                    count => Err(format!("{count}개만 나왔다")),
                }
            });
            slowest = slowest.max(started.elapsed());
            if let Err(error) = result {
                failed.push((path, error));
            }
        }
        println!(
            "{}곡, 가장 느린 곡 {slowest:?}, 실패 {failed:?}",
            paths.len()
        );
        assert!(!paths.is_empty() && failed.is_empty());
    }

    /// 소리를 0으로 하고 진짜 장치에서 재생해 본다.
    #[test]
    #[ignore = "실제 스피커가 필요하다"]
    fn plays_on_the_real_speaker() {
        let folder = tempfile::TempDir::new().unwrap();
        let path = folder.path().join("a.mp3");
        ipod_core::testing::write_mp3(&path, "Title", "Artist", "Album");
        let started = Instant::now();
        let sound = play_on_speaker(fs::read(&path).unwrap()).unwrap();
        println!("재생을 시작하는 데 {:?}", started.elapsed());
        thread::sleep(Duration::from_millis(700));
        let position = sound.position();
        assert!(position > Duration::from_millis(300), "{position:?}");
        sound.set_paused(true);
        thread::sleep(Duration::from_millis(100));
        let paused = sound.position();
        thread::sleep(Duration::from_millis(300));
        assert_eq!(sound.position(), paused);
        assert!(!sound.is_finished());
        sound.set_paused(false);
        thread::sleep(Duration::from_secs(3));
        assert!(sound.is_finished(), "{:?}", sound.position());
    }
}
