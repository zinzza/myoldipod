//! 앨범 사진을 기기 형식으로 바꾸고 `ArtworkDB`를 고친다.
//!
//! 형식은 `Docs/Research/01-device-format.md`에 정리했다. 모든 수는 리틀 엔디언이다.

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::sync::Arc;

use image::imageops::{self, FilterType};
use image::{DynamicImage, RgbImage};

use crate::Error;

const DAMAGED: Error = Error::Format(
    "ArtworkDB has an unexpected structure",
    "ArtworkDB의 구조가 예상과 다릅니다",
);

const FILE_HEADER_SIZE: usize = 132;
const IMAGE_HEADER_SIZE: usize = 152;
const THUMBNAIL_CHILD_SIZE: usize = 164;
const FACES_CHILD_SIZE: usize = 120;

/// 기기의 가장 큰 사진(240)보다 넉넉한 크기. 여러 곡의 사진을 함께 들고 있어도 메모리를 적게 쓴다.
const MAX_SIDE: u32 = 480;

/// 디코딩한 앨범 사진.
#[derive(PartialEq, Eq)]
pub struct Cover {
    image: RgbImage,
    source_size: u32,
}

impl fmt::Debug for Cover {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (width, height) = self.image.dimensions();
        write!(f, "Cover({width}×{height})")
    }
}

impl Cover {
    /// JPEG나 PNG를 읽는다. 큰 그림은 줄여서 갖고 있는다.
    pub fn decode(bytes: &[u8]) -> Result<Self, Error> {
        let image = image::load_from_memory(bytes).map_err(Error::Cover)?;
        Ok(Self::shrink(image, bytes.len() as u32))
    }

    /// RGBA 픽셀(한 점에 4바이트)로 만든다. 크기가 맞지 않으면 `None`.
    pub fn from_rgba(width: u32, height: u32, pixels: Vec<u8>) -> Option<Self> {
        let source_size = u32::try_from(pixels.len()).ok()?;
        let image = image::RgbaImage::from_raw(width, height, pixels)?;
        (width > 0 && height > 0).then(|| Self::shrink(image.into(), source_size))
    }

    fn shrink(mut image: DynamicImage, source_size: u32) -> Self {
        if image.width().max(image.height()) > MAX_SIDE {
            image = image.resize(MAX_SIDE, MAX_SIDE, FilterType::Lanczos3);
        }
        Self {
            image: flatten(image),
            source_size,
        }
    }

    /// 너비, 높이, RGB 픽셀(한 점에 3바이트).
    pub fn rgb(&self) -> (u32, u32, &[u8]) {
        let (width, height) = self.image.dimensions();
        (width, height, self.image.as_raw())
    }

    /// 한 변이 `side`인 RGB565 픽셀로 바꾼다. 정사각형이 아니면 남는 곳을 검게 채운다.
    fn render(&self, side: u32) -> Vec<u8> {
        let (width, height) = self.image.dimensions();
        let longest = width.max(height);
        let scale = |length: u32| {
            let scaled = (u64::from(length) * u64::from(side)).div_ceil(u64::from(longest));
            (scaled as u32).clamp(1, side)
        };
        let resized = imageops::resize(
            &self.image,
            scale(width),
            scale(height),
            FilterType::Lanczos3,
        );
        let mut canvas = RgbImage::new(side, side);
        let left = (side - resized.width()) / 2;
        let top = (side - resized.height()) / 2;
        imageops::replace(&mut canvas, &resized, left.into(), top.into());
        canvas
            .pixels()
            .flat_map(|pixel| {
                let [r, g, b] = pixel.0.map(u16::from);
                ((r >> 3) << 11 | (g >> 2) << 5 | b >> 3).to_le_bytes()
            })
            .collect()
    }
}

/// 기기에 들어 있는 작은 앨범 사진.
#[derive(PartialEq, Eq)]
pub struct Thumbnail {
    /// 기기의 사진 번호. 여러 곡이 한 사진을 함께 쓸 수 있다.
    pub image: u32,
    /// 한 변의 길이.
    pub side: u32,
    /// RGB 픽셀(한 점에 3바이트).
    pub rgb: Vec<u8>,
}

impl fmt::Debug for Thumbnail {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Thumbnail({}, {}×{})", self.image, self.side, self.side)
    }
}

/// 목록에 보여 주기에 넉넉한 크기.
const LIST_SIDE: u32 = 56;

/// 모든 사진을 목록에 쓸 크기로 읽는다. 열쇠는 사진 번호다.
pub(crate) fn thumbnails(
    database: &[u8],
    read_file: impl FnOnce(&str) -> Result<Vec<u8>, Error>,
) -> Result<HashMap<u32, Arc<Thumbnail>>, Error> {
    let layout = Layout::parse(database)?;
    if layout.images.is_empty() {
        return Ok(HashMap::new());
    }
    let formats = layout.formats.iter();
    let format = formats
        .min_by_key(|format| (format.side < LIST_SIDE, format.side.abs_diff(LIST_SIDE)))
        .ok_or(DAMAGED)?;
    let pixels = read_file(&format.file_name())?;
    let mut found = HashMap::new();
    for &item in &layout.images {
        let entry = &database[item..];
        let image = read_u32(entry, 0x10)?;
        let offsets = thumbnail_offsets(entry)?;
        let offset = offsets.iter().find(|(id, _)| *id == format.id);
        // 픽셀이 없는 사진 하나 때문에 나머지를 못 보여 주지는 않는다.
        let slot = offset.and_then(|&(_, offset)| {
            let start = offset as usize;
            pixels.get(start..start.checked_add(format.slot_size() as usize)?)
        });
        if let Some(slot) = slot {
            let thumbnail = Thumbnail {
                image,
                side: format.side,
                rgb: slot.chunks_exact(2).flat_map(rgb565_to_rgb).collect(),
            };
            found.insert(image, Arc::new(thumbnail));
        }
    }
    Ok(found)
}

fn rgb565_to_rgb(pixel: &[u8]) -> [u8; 3] {
    let value = u16::from_le_bytes([pixel[0], pixel[1]]);
    let (r, g, b) = (value >> 11, value >> 5 & 0x3f, value & 0x1f);
    [r << 3 | r >> 2, g << 2 | g >> 4, b << 3 | b >> 2].map(|value| value as u8)
}

/// 투명한 부분을 흰 바탕에 얹는다.
fn flatten(image: DynamicImage) -> RgbImage {
    if !image.color().has_alpha() {
        return image.into_rgb8();
    }
    let rgba = image.into_rgba8();
    RgbImage::from_fn(rgba.width(), rgba.height(), |x, y| {
        let [r, g, b, alpha] = rgba.get_pixel(x, y).0;
        let blend = |value: u8| {
            let alpha = u16::from(alpha);
            ((u16::from(value) * alpha + 255 * (255 - alpha)) / 255) as u8
        };
        image::Rgb([blend(r), blend(g), blend(b)])
    })
}

/// 기기가 쓰는 사진 크기 하나. `F<번호>_1.ithmb` 파일에 같은 크기의 칸으로 이어 붙는다.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ThumbnailFormat {
    id: u32,
    side: u32,
}

impl ThumbnailFormat {
    fn slot_size(self) -> u32 {
        self.side * self.side * 2
    }

    fn file_name(self) -> String {
        format!("F{}_1.ithmb", self.id)
    }
}

/// 덧붙일 앨범 사진 하나. 여러 곡이 함께 쓸 수 있다.
pub(crate) struct NewImage<'a> {
    pub cover: &'a Cover,
    /// 이 사진을 쓰는 곡 가운데 하나.
    pub song: i64,
    pub song_count: u32,
}

/// 이미 있는 사진의 바뀐 쓰임.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ImageUse {
    pub image: u32,
    /// 이 사진을 쓰는 곡 가운데 하나.
    pub song: i64,
    /// 0이면 사진을 지운다.
    pub song_count: u32,
}

#[derive(Debug)]
pub(crate) struct Updated {
    /// 더한 사진의 번호. 넘겨받은 순서와 같다.
    pub image_ids: Vec<u32>,
    pub database: Vec<u8>,
    /// 바뀐 `.ithmb` 파일의 이름과 전체 내용.
    pub thumbnails: Vec<(String, Vec<u8>)>,
}

/// 기존 사진의 쓰임을 고치고 새 사진을 더한 `ArtworkDB`와 `.ithmb` 파일을 만든다.
///
/// `read_file`은 `.ithmb` 파일의 지금 내용을 준다. 새 사진은 아무도 쓰지 않는 칸부터 채운다.
pub(crate) fn update(
    database: &[u8],
    added: &[NewImage],
    uses: &[ImageUse],
    mut read_file: impl FnMut(&str) -> Result<Vec<u8>, Error>,
) -> Result<Updated, Error> {
    let layout = Layout::parse(database)?;
    let first_id = read_u32(database, 0x1c)?;
    let next_id = first_id.checked_add(added.len() as u32).ok_or(DAMAGED)?;

    let mut entries: Vec<Vec<u8>> = Vec::new();
    for &item in &layout.images {
        let end = item + read_size(database, item + 8)?;
        let mut entry = database.get(item..end).ok_or(DAMAGED)?.to_vec();
        let id = read_u32(&entry, 0x10)?;
        if let Some(changed) = uses.iter().find(|changed| changed.image == id) {
            if changed.song_count == 0 {
                continue;
            }
            put(&mut entry, 0x14, &changed.song.to_le_bytes())?;
            put(&mut entry, 0x38, &changed.song_count.to_le_bytes())?;
        }
        entries.push(entry);
    }

    let mut thumbnails = Vec::new();
    let mut offsets = Vec::new();
    if !added.is_empty() {
        let mut used = HashSet::new();
        for entry in &entries {
            used.extend(thumbnail_offsets(entry)?);
        }
        for format in &layout.formats {
            let name = format.file_name();
            let mut contents = read_file(&name)?;
            let slot = format.slot_size() as usize;
            if contents.len() % slot != 0 {
                return Err(DAMAGED);
            }
            let mut free = (0..).step_by(slot).filter(|&offset| {
                u32::try_from(offset).is_ok_and(|offset| !used.contains(&(format.id, offset)))
            });
            let mut chosen = Vec::new();
            for image in added {
                let offset: usize = free.next().ok_or(DAMAGED)?;
                contents.resize(contents.len().max(offset + slot), 0);
                contents[offset..offset + slot].copy_from_slice(&image.cover.render(format.side));
                chosen.push(offset as u32);
            }
            u32::try_from(contents.len()).map_err(|_| DAMAGED)?;
            thumbnails.push((name, contents));
            offsets.push(chosen);
        }
    }
    let image_ids: Vec<u32> = (first_id..next_id).collect();
    for (index, (id, image)) in image_ids.iter().zip(added).enumerate() {
        let locations = layout.formats.iter().zip(&offsets);
        let locations = locations.map(|(format, chosen)| (*format, chosen[index]));
        entries.push(image_entry(*id, image, &locations.collect::<Vec<_>>()));
    }

    let images = entries.concat();
    let images_start = layout.images_list + read_size(database, layout.images_list + 4)?;
    let mut result = database.to_vec();
    let size_change = images.len() as i64 - (layout.images_end - images_start) as i64;
    let resized = |offset: usize| {
        let size = i64::from(read_u32(database, offset)?) + size_change;
        u32::try_from(size).map_err(|_| DAMAGED)
    };
    put(&mut result, 0x08, &resized(0x08)?.to_le_bytes())?;
    put(&mut result, 0x1c, &next_id.to_le_bytes())?;
    let section_size = layout.images_section + 8;
    put(
        &mut result,
        section_size,
        &resized(section_size)?.to_le_bytes(),
    )?;
    let count = entries.len() as u32;
    put(&mut result, layout.images_list + 8, &count.to_le_bytes())?;
    result.splice(images_start..layout.images_end, images);

    Ok(Updated {
        image_ids,
        database: result,
        thumbnails,
    })
}

/// 사진 항목이 가리키는 (크기 번호, `.ithmb` 파일 안의 위치)들.
fn thumbnail_offsets(entry: &[u8]) -> Result<Vec<(u32, u32)>, Error> {
    let mut offsets = Vec::new();
    let mut child = read_size(entry, 4)?;
    for _ in 0..read_u32(entry, 0x0c)? {
        expect_magic(entry, child, b"mhod")?;
        if read_u32(entry, child + 0x0c)? == 2 {
            let location = child + read_size(entry, child + 4)?;
            expect_magic(entry, location, b"mhni")?;
            offsets.push((
                read_u32(entry, location + 0x10)?,
                read_u32(entry, location + 0x14)?,
            ));
        }
        child += read_size(entry, child + 8)?.max(1);
    }
    Ok(offsets)
}

/// 사진 목록을 고치는 데 필요한 위치들.
struct Layout {
    images_section: usize,
    images_list: usize,
    images: Vec<usize>,
    images_end: usize,
    formats: Vec<ThumbnailFormat>,
}

impl Layout {
    fn parse(data: &[u8]) -> Result<Self, Error> {
        expect_magic(data, 0, b"mhfd")?;
        if read_size(data, 4)? != FILE_HEADER_SIZE || read_size(data, 8)? != data.len() {
            return Err(DAMAGED);
        }

        let mut images = None;
        let mut formats = Vec::new();
        let mut offset = FILE_HEADER_SIZE;
        for _ in 0..read_u32(data, 0x14)? {
            expect_magic(data, offset, b"mhsd")?;
            let list = offset + read_size(data, offset + 4)?;
            let end = offset + read_size(data, offset + 8)?;
            if list <= offset || end < list || end > data.len() {
                return Err(DAMAGED);
            }
            match read_u32(data, offset + 12)? {
                1 => {
                    let items = check_items(data, list, end, b"mhli", b"mhii")?;
                    images = Some((offset, list, items, end));
                }
                3 => {
                    for item in check_items(data, list, end, b"mhlf", b"mhif")? {
                        formats.push(thumbnail_format(
                            read_u32(data, item + 0x10)?,
                            read_u32(data, item + 0x14)?,
                        )?);
                    }
                }
                _ => {}
            }
            offset = end;
        }

        let (images_section, images_list, images, images_end) = images.ok_or(DAMAGED)?;
        if formats.is_empty() || offset != data.len() {
            return Err(DAMAGED);
        }
        Ok(Self {
            images_section,
            images_list,
            images,
            images_end,
            formats,
        })
    }
}

/// 목록의 항목들이 구역 끝까지 빈틈없이 이어지는지 확인하고 각 위치를 돌려준다.
fn check_items(
    data: &[u8],
    list: usize,
    end: usize,
    list_magic: &[u8; 4],
    item_magic: &[u8; 4],
) -> Result<Vec<usize>, Error> {
    expect_magic(data, list, list_magic)?;
    let mut offset = list + read_size(data, list + 4)?;
    let mut items = Vec::new();
    for _ in 0..read_u32(data, list + 8)? {
        expect_magic(data, offset, item_magic)?;
        items.push(offset);
        offset += read_size(data, offset + 8)?.max(1);
    }
    if offset != end {
        return Err(DAMAGED);
    }
    Ok(items)
}

/// 칸 크기로 한 변의 길이를 구한다. 나노 6세대의 앨범 사진은 모두 정사각형 RGB565다.
fn thumbnail_format(id: u32, slot_size: u32) -> Result<ThumbnailFormat, Error> {
    let format = ThumbnailFormat {
        id,
        side: (slot_size / 2).isqrt(),
    };
    if slot_size == 0 || format.slot_size() != slot_size {
        return Err(DAMAGED);
    }
    Ok(format)
}

/// `locations`는 크기마다 픽셀이 있는 위치다.
fn image_entry(id: u32, image: &NewImage, locations: &[(ThumbnailFormat, u32)]) -> Vec<u8> {
    let size = IMAGE_HEADER_SIZE + locations.len() * THUMBNAIL_CHILD_SIZE + FACES_CHILD_SIZE;
    let mut entry = Record::new(b"mhii", IMAGE_HEADER_SIZE, size);
    entry.put(0x0c, &(locations.len() as u32 + 1).to_le_bytes());
    entry.put(0x10, &id.to_le_bytes());
    entry.put(0x14, &image.song.to_le_bytes());
    entry.put(0x30, &image.cover.source_size.to_le_bytes());
    // 이 사진을 쓰는 곡 수.
    entry.put(0x38, &image.song_count.to_le_bytes());
    entry.put(0x3c, &1u32.to_le_bytes());
    // 뜻은 모르지만 기존 항목이 모두 NaN이다.
    entry.put(0x48, &f64::NAN.to_le_bytes());
    entry.put(0x50, &f64::NAN.to_le_bytes());

    let mut bytes = entry.0;
    for (format, offset) in locations {
        bytes.extend(thumbnail_child(*format, *offset));
    }
    // 얼굴 인식 정보 자리. 기존 항목이 모두 비어 있다.
    let mut faces = Record::new(b"mhod", 24, FACES_CHILD_SIZE);
    faces.put(0x0c, &6u32.to_le_bytes());
    bytes.extend(faces.0);
    bytes.extend(Record::new(b"mhaf", 96, 60).0);
    debug_assert_eq!(bytes.len(), size);
    bytes
}

fn thumbnail_child(format: ThumbnailFormat, offset: u32) -> Vec<u8> {
    let path: Vec<u8> = format!(":{}", format.file_name())
        .encode_utf16()
        .flat_map(u16::to_le_bytes)
        .collect();
    let mut name = Record::new(b"mhod", 24, 24 + 12 + path.len());
    name.put(0x0c, &3u32.to_le_bytes());
    let mut name = name.0;
    name.extend((path.len() as u32).to_le_bytes());
    // 문자열 부호화 방식: UTF-16.
    name.extend(2u32.to_le_bytes());
    name.extend(0u32.to_le_bytes());
    name.extend(path);

    let side = (format.side as u16).to_le_bytes();
    let mut location = Record::new(b"mhni", 76, 76 + name.len());
    location.put(0x0c, &1u32.to_le_bytes());
    location.put(0x10, &format.id.to_le_bytes());
    location.put(0x14, &offset.to_le_bytes());
    location.put(0x18, &format.slot_size().to_le_bytes());
    location.put(0x20, &side);
    location.put(0x22, &side);
    location.put(0x28, &format.slot_size().to_le_bytes());

    let mut child = Record::new(b"mhod", 24, 24 + 76 + name.len());
    child.put(0x0c, &2u32.to_le_bytes());
    let mut child = child.0;
    child.extend(location.0);
    child.extend(name);
    child
}

/// 표식, 머리말 크기, 전체 크기로 시작하는 `ArtworkDB`의 기본 단위.
struct Record(Vec<u8>);

impl Record {
    fn new(magic: &[u8; 4], header_size: usize, total_size: usize) -> Self {
        let mut record = Self(vec![0; header_size]);
        record.put(0, magic);
        record.put(4, &(header_size as u32).to_le_bytes());
        record.put(8, &(total_size as u32).to_le_bytes());
        record
    }

    fn put(&mut self, offset: usize, bytes: &[u8]) {
        self.0[offset..offset + bytes.len()].copy_from_slice(bytes);
    }
}

fn expect_magic(data: &[u8], offset: usize, magic: &[u8; 4]) -> Result<(), Error> {
    match data
        .get(offset..)
        .is_some_and(|rest| rest.starts_with(magic))
    {
        true => Ok(()),
        false => Err(DAMAGED),
    }
}

fn put(data: &mut [u8], offset: usize, bytes: &[u8]) -> Result<(), Error> {
    let target = data.get_mut(offset..offset + bytes.len());
    target.ok_or(DAMAGED)?.copy_from_slice(bytes);
    Ok(())
}

fn read_u32(data: &[u8], offset: usize) -> Result<u32, Error> {
    let bytes = data.get(offset..).and_then(|rest| rest.first_chunk());
    bytes.map(|bytes| u32::from_le_bytes(*bytes)).ok_or(DAMAGED)
}

fn read_size(data: &[u8], offset: usize) -> Result<usize, Error> {
    read_u32(data, offset).map(|size| size as usize)
}

#[cfg(any(test, feature = "testing"))]
/// 사진이 없는 `ArtworkDB`. 형식 번호와 크기는 나노 6세대와 같다.
pub(crate) fn empty_database() -> Vec<u8> {
    let section = |kind: u32, list_magic, items: Vec<Vec<u8>>| {
        let mut list = Record::new(list_magic, 92, items.len()).0;
        list.extend(items.concat());
        let mut section = Record::new(b"mhsd", 96, 96 + list.len());
        section.put(12, &kind.to_le_bytes());
        [section.0, list].concat()
    };
    let formats = [(1085u32, 88u32), (1073, 240), (1074, 50), (1089, 58)].map(|(id, side)| {
        let mut item = Record::new(b"mhif", 124, 124);
        item.put(0x10, &id.to_le_bytes());
        item.put(0x14, &(side * side * 2).to_le_bytes());
        item.0
    });
    let sections = [
        section(1, b"mhli", vec![]),
        section(2, b"mhla", vec![]),
        section(3, b"mhlf", formats.to_vec()),
    ]
    .concat();
    let mut header = Record::new(b"mhfd", FILE_HEADER_SIZE, FILE_HEADER_SIZE + sections.len());
    header.put(0x14, &3u32.to_le_bytes());
    header.put(0x1c, &100u32.to_le_bytes());
    [header.0, sections].concat()
}

#[cfg(test)]
pub(crate) mod tests {
    use std::collections::HashMap;
    use std::io::Cursor;

    use super::*;

    pub(crate) fn png(width: u32, height: u32, color: [u8; 3]) -> Vec<u8> {
        let mut bytes = Vec::new();
        RgbImage::from_pixel(width, height, image::Rgb(color))
            .write_to(&mut Cursor::new(&mut bytes), image::ImageFormat::Png)
            .unwrap();
        bytes
    }

    fn image(song: i64, cover: &Cover) -> NewImage<'_> {
        NewImage {
            cover,
            song,
            song_count: 1,
        }
    }

    #[test]
    fn shrinks_large_covers() {
        let cover = Cover::decode(&png(1200, 600, [1, 2, 3])).unwrap();
        let (width, height, pixels) = cover.rgb();
        assert_eq!((width, height, pixels.len()), (480, 240, 480 * 240 * 3));
    }

    #[test]
    fn renders_rgb565_with_black_bars() {
        let cover = Cover::decode(&png(200, 100, [255, 0, 0])).unwrap();
        let pixels = cover.render(50);
        assert_eq!(pixels.len(), 50 * 50 * 2);
        let pixel = |x: usize, y: usize| &pixels[(y * 50 + x) * 2..][..2];
        assert_eq!(pixel(25, 25), [0x00, 0xf8], "빨강");
        assert_eq!(pixel(25, 2), [0, 0], "위쪽 여백");
        assert_eq!(pixel(25, 47), [0, 0], "아래쪽 여백");
    }

    /// 사진을 더하고, 기기의 파일도 그만큼 바꾼다.
    fn apply(
        files: &mut HashMap<String, Vec<u8>>,
        database: &[u8],
        added: &[NewImage],
        uses: &[ImageUse],
    ) -> Updated {
        let updated = update(database, added, uses, |name| {
            Ok(files.get(name).cloned().unwrap_or_default())
        })
        .unwrap();
        files.extend(updated.thumbnails.iter().cloned());
        updated
    }

    fn entries(database: &[u8]) -> Vec<&[u8]> {
        let layout = Layout::parse(database).unwrap();
        let end = |item: usize| item + read_size(database, item + 8).unwrap();
        let items = layout.images.iter();
        items.map(|&item| &database[item..end(item)]).collect()
    }

    /// 88×88 사진의 위치.
    fn offset(entry: &[u8]) -> u32 {
        thumbnail_offsets(entry).unwrap()[0].1
    }

    #[test]
    fn adds_images_without_touching_existing_ones() {
        let cover = Cover::decode(&png(10, 10, [1, 2, 3])).unwrap();
        let empty = empty_database();
        let mut files = HashMap::new();
        let first = apply(&mut files, &empty, &[image(7, &cover)], &[]);
        assert_eq!(first.image_ids, [100]);
        // 실제 기기의 항목 크기와 같다.
        assert_eq!(first.database.len(), empty.len() + 928);
        let old_files = files.clone();

        let blue = Cover::decode(&png(10, 10, [0, 0, 255])).unwrap();
        let more = [image(-8, &cover), image(9, &blue)];
        let second = apply(&mut files, &first.database, &more, &[]);
        assert_eq!(second.image_ids, [101, 102]);
        assert_eq!(read_u32(&second.database, 0x1c).unwrap(), 103);

        let items = entries(&second.database);
        assert_eq!(items.len(), 3);
        assert_eq!(items[0], entries(&first.database)[0]);
        assert_eq!(items[1][0x14..][..8], (-8i64).to_le_bytes());
        assert_eq!([0, 1, 2].map(|i| offset(items[i])), [0, 15488, 30976]);
        for (name, old) in &old_files {
            let new = &files[name];
            assert_eq!(new.len(), old.len() * 3);
            assert!(new.starts_with(old));
            assert_eq!(new[old.len() * 2..][..2], [0x1f, 0], "파랑");
        }
        let names: Vec<_> = second
            .thumbnails
            .iter()
            .map(|(name, _)| &name[..])
            .collect();
        assert_eq!(
            names,
            [
                "F1085_1.ithmb",
                "F1073_1.ithmb",
                "F1074_1.ithmb",
                "F1089_1.ithmb"
            ]
        );
    }

    #[test]
    fn removes_unused_images_and_reuses_their_place() {
        let red = Cover::decode(&png(10, 10, [255, 0, 0])).unwrap();
        let blue = Cover::decode(&png(10, 10, [0, 0, 255])).unwrap();
        let mut files = HashMap::new();
        let images = [image(1, &red), image(2, &red), image(3, &red)];
        let before = apply(&mut files, &empty_database(), &images, &[]);
        let uses = [
            ImageUse {
                image: 101,
                song: 0,
                song_count: 0,
            },
            ImageUse {
                image: 102,
                song: 9,
                song_count: 4,
            },
        ];

        let removed = apply(&mut files, &before.database, &[], &uses);
        assert!(removed.thumbnails.is_empty(), "픽셀 파일은 그대로 둔다");
        let items = entries(&removed.database);
        assert_eq!(items.len(), 2);
        assert_eq!(items[0], entries(&before.database)[0]);
        assert_eq!(items[1][0x14..][..8], 9i64.to_le_bytes());
        assert_eq!(items[1][0x38], 4);

        let added = [image(5, &blue), image(6, &blue)];
        let refilled = apply(&mut files, &removed.database, &added, &[]);
        // 지운 사진의 번호는 다시 쓰지 않는다.
        assert_eq!(refilled.image_ids, [103, 104]);
        let items = entries(&refilled.database);
        assert_eq!([2, 3].map(|i| offset(items[i])), [15488, 15488 * 3]);
        let colors = files["F1085_1.ithmb"].chunks(15488).map(|slot| slot[0]);
        assert_eq!(colors.collect::<Vec<_>>(), [0, 0x1f, 0, 0x1f]);
    }

    #[test]
    fn reads_thumbnails_back() {
        let red = Cover::decode(&png(10, 10, [255, 0, 0])).unwrap();
        let blue = Cover::decode(&png(10, 10, [0, 0, 255])).unwrap();
        let mut files = HashMap::new();
        let images = [image(1, &red), image(2, &blue)];
        let database = apply(&mut files, &empty_database(), &images, &[]).database;
        let read = |files: &HashMap<String, Vec<u8>>| {
            thumbnails(&database, |name| Ok(files[name].clone())).unwrap()
        };
        let found = read(&files);
        assert_eq!(found.len(), 2);
        assert_eq!((found[&100].side, found[&100].rgb.len()), (58, 58 * 58 * 3));
        assert_eq!(found[&100].rgb[..3], [255, 0, 0]);
        assert_eq!(found[&101].rgb[..3], [0, 0, 255]);
        // 픽셀 파일이 짧으면 있는 사진만 읽는다.
        files
            .get_mut("F1089_1.ithmb")
            .unwrap()
            .truncate(58 * 58 * 3);
        assert_eq!(read(&files).into_keys().collect::<Vec<_>>(), [100]);
        assert!(
            thumbnails(&empty_database(), |_| Err(DAMAGED))
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn makes_a_cover_from_copied_pixels() {
        let cover = Cover::from_rgba(2, 1, vec![9, 8, 7, 255, 0, 0, 0, 0]).unwrap();
        assert_eq!(cover.rgb(), (2, 1, &[9, 8, 7, 255, 255, 255][..]));
        assert!(Cover::from_rgba(2, 2, vec![0; 4]).is_none());
        assert!(Cover::from_rgba(0, 0, vec![]).is_none());
    }

    #[test]
    fn rejects_unexpected_structure() {
        let cover = Cover::decode(&png(10, 10, [1, 2, 3])).unwrap();
        let images = [image(1, &cover)];
        let database = empty_database();
        assert!(update(&database[..200], &images, &[], |_| Ok(vec![])).is_err());
        assert!(
            update(&database, &images, &[], |_| Ok(vec![0; 3])).is_err(),
            "칸 중간에서 끝난 파일"
        );
        let mut wrong_count = database.clone();
        wrong_count[FILE_HEADER_SIZE + 96 + 8] = 1;
        assert!(update(&wrong_count, &images, &[], |_| Ok(vec![])).is_err());
    }
}
