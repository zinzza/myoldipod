//! 음악 파일(MP3, M4A)의 태그, 재생 정보, 내장 사진을 읽는다.

use std::fmt;
use std::fs::File;
use std::io::BufReader;
use std::path::{Path, PathBuf};

use lofty::config::ParseOptions;
use lofty::file::{AudioFile as _, FileType, TaggedFile, TaggedFileExt};
use lofty::mp4::{AudioObjectType, Mp4Codec, Mp4File};
use lofty::picture::PictureType;
use lofty::probe::Probe;
use lofty::tag::{Accessor, ItemKey, Tag};

use crate::loudness::Loudness;
use crate::{Error, FileContext, tr};

/// 기기에 넣을 수 있는 음악 파일의 형식.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Format {
    Mp3,
    /// M4A에 담긴 AAC.
    Aac,
}

impl Format {
    pub fn file_extension(self) -> &'static str {
        match self {
            Self::Mp3 => "mp3",
            Self::Aac => "m4a",
        }
    }
}

/// 기기에 넣을 수 없는 까닭.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unplayable {
    /// MP3나 M4A가 아니거나 망가졌다.
    NotAudio,
    /// 다른 사람이 재생하지 못하게 잠근 곡(DRM).
    Protected,
    /// M4A 안에 AAC가 아닌 소리가 들어 있거나, 기기가 재생하지 못하는 AAC다.
    Codec,
}

impl fmt::Display for Unplayable {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(match self {
            Self::NotAudio => tr!(
                "can't be read as MP3 or M4A",
                "MP3나 M4A로 읽을 수 없습니다"
            ),
            Self::Protected => tr!("is copy-protected", "복사 방지가 걸린 곡입니다"),
            Self::Codec => tr!(
                "uses an M4A format that isn't supported",
                "지원하지 않는 형식의 M4A입니다"
            ),
        })
    }
}

/// 기기에 넣을 음악 파일 하나.
#[derive(Debug, Clone)]
pub struct AudioFile {
    pub path: PathBuf,
    pub tags: Tags,
    /// 파일 안에 들어 있는 앨범 사진(JPEG나 PNG).
    pub embedded_cover: Option<Vec<u8>>,
    /// 미리 잰 소리 크기. 없으면 기기에 넣을 때 잰다.
    pub loudness: Option<Loudness>,
    pub(crate) format: Format,
    pub(crate) duration_ms: u64,
    pub(crate) sample_rate: u32,
    pub(crate) bit_rate: u32,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Tags {
    pub title: String,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub album_artist: Option<String>,
    pub composer: Option<String>,
    pub genre: Option<String>,
    pub year: u32,
    pub track: u32,
    pub track_count: u32,
    pub disc: u32,
    pub disc_count: u32,
}

impl AudioFile {
    pub fn duration_ms(&self) -> u64 {
        self.duration_ms
    }

    pub fn read(path: &Path) -> Result<Self, Error> {
        let unplayable = |reason| Error::Unplayable {
            path: path.to_owned(),
            reason,
        };
        let damaged = |_| unplayable(Unplayable::NotAudio);
        let file = BufReader::new(File::open(path).at(path)?);
        let probe = Probe::new(file)
            .options(ParseOptions::new())
            .guess_file_type()
            .at(path)?;
        let (format, file) = match probe.file_type() {
            Some(FileType::Mpeg) => (Format::Mp3, probe.read().map_err(damaged)?),
            Some(FileType::Mp4) => {
                let mut file = probe.into_inner();
                let file = Mp4File::read_from(&mut file, ParseOptions::new()).map_err(damaged)?;
                check_mp4(&file).map_err(unplayable)?;
                (Format::Aac, TaggedFile::from(file))
            }
            _ => return Err(unplayable(Unplayable::NotAudio)),
        };

        let properties = file.properties();
        let duration_ms = properties.duration().as_millis() as u64;
        let sample_rate = properties.sample_rate().unwrap_or(0);
        if duration_ms == 0 || sample_rate == 0 {
            return Err(unplayable(Unplayable::NotAudio));
        }

        // 형식의 기본 태그를 먼저 보고, 없는 항목만 다른 태그에서 채운다.
        let mut tags: Vec<&Tag> = file.primary_tag().into_iter().collect();
        tags.extend(
            file.tags()
                .iter()
                .filter(|tag| Some(tag.tag_type()) != file.primary_tag().map(Tag::tag_type)),
        );
        let text = |read: &dyn Fn(&Tag) -> Option<String>| {
            tags.iter()
                .filter_map(|tag| read(tag))
                .map(|text| repair_korean(text.trim_matches(['\0', ' ']).trim()))
                .find(|text| !text.is_empty())
        };
        let number =
            |read: &dyn Fn(&Tag) -> Option<u32>| tags.iter().find_map(|tag| read(tag)).unwrap_or(0);
        let by_key = |key: ItemKey| move |tag: &Tag| tag.get_string(key).map(str::to_owned);

        let file_stem = path.file_stem().unwrap_or_default().to_string_lossy();
        let tag_values = Tags {
            title: text(&by_key(ItemKey::TrackTitle)).unwrap_or_else(|| file_stem.into_owned()),
            artist: text(&by_key(ItemKey::TrackArtist)),
            album: text(&by_key(ItemKey::AlbumTitle)),
            album_artist: text(&by_key(ItemKey::AlbumArtist)),
            composer: text(&by_key(ItemKey::Composer)),
            genre: text(&|tag| tag.genre().map(|genre| genre.into_owned())),
            year: number(&|tag| tag.date().map(|date| date.year.into())),
            track: number(&|tag| tag.track()),
            track_count: number(&|tag| tag.track_total()),
            disc: number(&|tag| tag.disk()),
            disc_count: number(&|tag| tag.disk_total()),
        };
        let embedded_cover = tags.iter().find_map(|tag| {
            tag.get_picture_type(PictureType::CoverFront)
                .or_else(|| tag.pictures().first())
                .map(|picture| picture.data().to_vec())
        });

        Ok(Self {
            path: path.to_owned(),
            tags: tag_values,
            embedded_cover,
            loudness: None,
            format,
            duration_ms,
            sample_rate,
            bit_rate: properties.audio_bitrate().unwrap_or(0),
        })
    }
}

/// 나노 6세대는 48kHz 스테레오까지 재생한다.
fn check_mp4(file: &Mp4File) -> Result<(), Unplayable> {
    let properties = file.properties();
    if properties.is_drm_protected() {
        return Err(Unplayable::Protected);
    }
    let is_playable = properties.codec() == Some(Mp4Codec::AAC)
        && properties.audio_object_type() == Some(AudioObjectType::AacLowComplexity)
        && properties.sample_rate().is_some_and(|rate| rate <= 48_000)
        && properties.channels().is_some_and(|count| count <= 2);
    is_playable.then_some(()).ok_or(Unplayable::Codec)
}

/// 한글이나, 한글 글꼴로 적던 `…`·`～` 같은 기호. 한자는 우연히 맞아떨어진 유럽 문자일 수 있어 뺀다.
fn is_korean_text(c: char) -> bool {
    matches!(c, '가'..='힣' | '\u{2000}'..='\u{33ff}' | '\u{ff00}'..='\u{ffef}')
}

/// CP949로 적고 Latin-1이라고 표시한 옛날 한글 태그를 바로잡는다.
fn repair_korean(text: &str) -> String {
    let latin1: Option<Vec<u8>> = text.chars().map(|c| u8::try_from(c).ok()).collect();
    // 한글은 한 글자가 0x80 이상인 두 바이트로 이어진다. 하나만 떨어져 있으면 Å 같은 유럽 문자다.
    let has_pair = |bytes: &Vec<u8>| {
        bytes
            .windows(2)
            .any(|pair| !pair[0].is_ascii() && !pair[1].is_ascii())
    };
    if let Some(bytes) = latin1.filter(has_pair) {
        let decoded =
            encoding_rs::EUC_KR.decode_without_bom_handling_and_without_replacement(&bytes);
        if let Some(decoded) = decoded
            && decoded.chars().any(is_korean_text)
        {
            return decoded.into_owned();
        }
    }
    text.to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repairs_cp949_text_read_as_latin1() {
        let (bytes, _, _) = encoding_rs::EUC_KR.encode("노래 제목");
        let misread: String = bytes.iter().map(|&byte| char::from(byte)).collect();
        assert_eq!(repair_korean(&misread), "노래 제목");
        assert_eq!(repair_korean("노래 제목"), "노래 제목");
        assert_eq!(repair_korean("The Life¡¦Blues"), "The Life…Blues");
        assert_eq!(repair_korean("éè"), "éè");
        assert_eq!(repair_korean("Café"), "Café");
        assert_eq!(repair_korean("Ångel"), "Ångel");
        assert_eq!(repair_korean("Plain"), "Plain");
    }
}
