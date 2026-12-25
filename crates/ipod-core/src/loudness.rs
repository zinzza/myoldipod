//! 곡마다 다른 소리 크기를 재어, 아이팟의 음량 자동 조절(Sound Check)이 쓰는 값을 정한다.

use std::fs::File;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc;
use std::thread;

use ebur128::{EbuR128, Mode};
use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::{CODEC_TYPE_NULL, DecoderOptions};
use symphonia::core::errors::Error;
use symphonia::core::formats::FormatOptions;
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;

/// 모든 곡을 맞출 소리 크기(LUFS). ReplayGain 2.0과 같다.
const TARGET: f64 = -18.0;
/// 바꾸지 않아도 되는 곡의 값. 0은 재지 않았다는 뜻이다.
const UNCHANGED: f64 = 1000.0;
/// 거의 소리가 없는 곡을 지나치게 키우지 않는다.
const MAX_BOOST: f64 = 12.0;

/// 곡의 소리 크기. DB의 `volume_normalization_energy`에 적는 값이다.
///
/// 크기를 10dB 줄여야 하는 곡은 10000, 10dB 키워야 하는 곡은 100이다.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Loudness(pub(crate) i64);

/// 해독할 수 없는 파일이면 `None`.
fn measure(path: &Path) -> Option<Loudness> {
    let (loudness, peak) = loudness(path)?;
    Some(Loudness(energy(loudness, peak)))
}

fn energy(loudness: f64, peak: f64) -> i64 {
    // 소리가 없는 곡은 크기를 잴 수 없다.
    if !loudness.is_finite() || peak <= 0.0 {
        return UNCHANGED as i64;
    }
    // 키우다가 가장 큰 소리가 찌그러지지 않게 한다.
    let headroom = -20.0 * peak.log10();
    let boost = (TARGET - loudness).min(headroom.clamp(0.0, MAX_BOOST));
    (UNCHANGED * 10_f64.powf(-boost / 10.0)).round() as i64
}

/// (곡 전체의 소리 크기(LUFS), 가장 큰 진폭)
fn loudness(path: &Path) -> Option<(f64, f64)> {
    let mut hint = Hint::new();
    if let Some(extension) = path.extension().and_then(|extension| extension.to_str()) {
        hint.with_extension(extension);
    }
    let file = MediaSourceStream::new(Box::new(File::open(path).ok()?), Default::default());
    let (format, metadata) = (FormatOptions::default(), MetadataOptions::default());
    let probed = symphonia::default::get_probe().format(&hint, file, &format, &metadata);
    let mut format = probed.ok()?.format;
    let track = format
        .tracks()
        .iter()
        .find(|track| track.codec_params.codec != CODEC_TYPE_NULL)?;
    let track_id = track.id;
    let mut decoder = symphonia::default::get_codecs()
        .make(&track.codec_params, &DecoderOptions::default())
        .ok()?;

    let mut meter: Option<EbuR128> = None;
    let mut samples: Option<SampleBuffer<f32>> = None;
    // 파일의 끝이나 읽을 수 없는 곳까지 잰다.
    while let Ok(packet) = format.next_packet() {
        if packet.track_id() != track_id {
            continue;
        }
        let decoded = match decoder.decode(&packet) {
            Ok(decoded) => decoded,
            // 망가진 조각은 재생할 때처럼 건너뛴다.
            Err(Error::DecodeError(_)) => continue,
            Err(_) => break,
        };
        let spec = *decoded.spec();
        let (channels, rate) = (spec.channels.count() as u32, spec.rate);
        let meter = match &mut meter {
            Some(meter) => {
                if (meter.channels(), meter.rate()) != (channels, rate) {
                    meter.change_parameters(channels, rate).ok()?;
                    samples = None;
                }
                meter
            }
            None => meter.insert(EbuR128::new(channels, rate, Mode::I | Mode::SAMPLE_PEAK).ok()?),
        };
        let needed = decoded.capacity() as u64;
        let samples = match &mut samples {
            Some(samples) if samples.capacity() >= needed as usize * channels as usize => samples,
            _ => samples.insert(SampleBuffer::new(needed, spec)),
        };
        samples.copy_interleaved_ref(decoded);
        meter.add_frames_f32(samples.samples()).ok()?;
    }
    let meter = meter?;
    let peaks = (0..meter.channels()).filter_map(|channel| meter.sample_peak(channel).ok());
    Some((meter.loudness_global().ok()?, peaks.fold(0.0, f64::max)))
}

/// 여러 곡의 소리 크기를 CPU가 견딜 만큼 나누어 한꺼번에 잰다.
///
/// 한 곡이 끝날 때마다 `done`에 `paths`에서의 자리와 결과를 알린다. 해독할 수 없는 곡은 `None`이다.
/// `stop`이 참이 되면 재던 곡까지만 잰다.
pub fn measure_loudness<P: AsRef<Path> + Sync>(
    paths: &[P],
    stop: &AtomicBool,
    mut done: impl FnMut(usize, Option<Loudness>),
) {
    // 화면과 다른 프로그램이 쓸 자리를 남긴다.
    let threads = thread::available_parallelism().map_or(1, |count| count.get() / 2);
    let threads = threads.clamp(1, 8).min(paths.len());
    let next = AtomicUsize::new(0);
    let (sender, receiver) = mpsc::channel();
    thread::scope(|scope| {
        for _ in 0..threads {
            let (sender, next) = (sender.clone(), &next);
            scope.spawn(move || {
                while !stop.load(Ordering::Relaxed) {
                    let index = next.fetch_add(1, Ordering::Relaxed);
                    let Some(path) = paths.get(index) else {
                        break;
                    };
                    let _ = sender.send((index, measure(path.as_ref())));
                }
            });
        }
        drop(sender);
        for (index, loudness) in receiver {
            done(index, loudness);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn follows_the_sound_check_scale() {
        assert_eq!(energy(-18.0, 1.0), 1000);
        assert_eq!(energy(-8.0, 1.0), 10_000);
        // 가장 큰 소리가 이미 한계면 키우지 않는다.
        assert_eq!(energy(-28.0, 1.0), 1000);
        assert_eq!(energy(-28.0, 0.1), 100);
        assert_eq!(energy(-60.0, 0.001), 63);
        assert_eq!(energy(f64::NEG_INFINITY, 0.0), 1000);
    }

    /// `MYOLDIPOD_MUSIC`의 곡들을 재고 `MYOLDIPOD_LOUDNESS`에 적는다.
    #[test]
    #[ignore = "실제 음악 폴더가 필요하다"]
    fn measures_real_songs() {
        let folder = std::env::var("MYOLDIPOD_MUSIC").expect("MYOLDIPOD_MUSIC에 폴더를 적는다");
        let mut paths = Vec::new();
        let mut folders = vec![std::path::PathBuf::from(folder)];
        while let Some(folder) = folders.pop() {
            for entry in std::fs::read_dir(folder).unwrap() {
                let path = entry.unwrap().path();
                match path.extension() {
                    _ if path.is_dir() => folders.push(path),
                    Some(name) if name.eq_ignore_ascii_case("mp3") => paths.push(path),
                    _ => {}
                }
            }
        }
        paths.sort();
        let started = std::time::Instant::now();
        let paths: Vec<&Path> = paths.iter().map(|path| &**path).collect();
        let mut values = vec![None; paths.len()];
        measure_loudness(&paths, &AtomicBool::new(false), |index, loudness| {
            values[index] = loudness;
        });
        println!("{}곡을 재는 데 {:?}", paths.len(), started.elapsed());
        let failed = values.iter().filter(|value| value.is_none()).count();
        println!("실패 {failed}곡");
        let mut sorted: Vec<i64> = values.into_iter().flatten().map(|value| value.0).collect();
        sorted.sort();
        println!(
            "값 {:?} {:?} {:?}",
            sorted[0],
            sorted[sorted.len() / 2],
            sorted.last()
        );
        if let Ok(output) = std::env::var("MYOLDIPOD_LOUDNESS") {
            let lines = paths.iter().step_by(paths.len() / 12).map(|path| {
                let (loudness, peak) = loudness(path).unwrap();
                format!(
                    "{loudness:.2}\t{:.2}\t{}\n",
                    20.0 * peak.log10(),
                    path.display()
                )
            });
            std::fs::write(output, lines.collect::<String>()).unwrap();
        }
    }
}
