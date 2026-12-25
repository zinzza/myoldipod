//! 앨범 사진을 기기 형식으로 바꾸고 `ArtworkDB`에 덧붙인다.
//!
//! 형식은 `Docs/Research/01-device-format.md`에 정리했다. 모든 수는 리틀 엔디언이다.

use std::fmt;

use image::imageops::{self, FilterType};
use image::{DynamicImage, RgbImage};

use crate::Error;

const DAMAGED: Error = Error::Format("ArtworkDB의 구조가 예상과 다릅니다");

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
        let mut image = image::load_from_memory(bytes).map_err(Error::Cover)?;
        if image.width().max(image.height()) > MAX_SIDE {
            image = image.resize(MAX_SIDE, MAX_SIDE, FilterType::Lanczos3);
        }
        Ok(Self {
            image: flatten(image),
            source_size: bytes.len() as u32,
        })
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

/// `.ithmb` 파일 끝에 덧붙일 사진.
#[derive(Debug)]
pub(crate) struct Thumbnail {
    pub file_name: String,
    /// 덧붙일 위치. 파일의 지금 크기와 같아야 한다.
    pub offset: u32,
    pub pixels: Vec<u8>,
}

/// 덧붙일 앨범 사진 하나. 여러 곡이 함께 쓸 수 있다.
pub(crate) struct NewImage<'a> {
    pub cover: &'a Cover,
    /// 이 사진을 쓰는 곡 가운데 하나.
    pub song: i64,
    pub song_count: u32,
}

/// 앨범 사진들을 덧붙인 결과.
#[derive(Debug)]
pub(crate) struct Appended {
    /// 넘겨받은 사진과 같은 순서.
    pub image_ids: Vec<u32>,
    pub database: Vec<u8>,
    pub thumbnails: Vec<Thumbnail>,
}

/// 사진들을 덧붙인 새 `ArtworkDB`를 만든다.
///
/// `file_size`는 `.ithmb` 파일의 지금 크기를 알려 준다. 기존 사진과 항목은 그대로 둔다.
pub(crate) fn append(
    database: &[u8],
    images: &[NewImage],
    mut file_size: impl FnMut(&str) -> Result<u64, Error>,
) -> Result<Appended, Error> {
    let layout = Layout::parse(database)?;
    let first_id = read_u32(database, 0x1c)?;
    let count = images.len() as u32;
    first_id.checked_add(count).ok_or(DAMAGED)?;

    let mut thumbnails = Vec::new();
    for format in &layout.formats {
        let file_name = format.file_name();
        let size = file_size(&file_name)?;
        let offset = u32::try_from(size).map_err(|_| DAMAGED)?;
        let grown = u64::from(format.slot_size()) * u64::from(count) + size;
        if offset % format.slot_size() != 0 || u32::try_from(grown).is_err() {
            return Err(DAMAGED);
        }
        thumbnails.push(Thumbnail {
            file_name,
            offset,
            pixels: images
                .iter()
                .flat_map(|image| image.cover.render(format.side))
                .collect(),
        });
    }

    let image_ids: Vec<u32> = (first_id..first_id + count).collect();
    let mut entries = Vec::new();
    for (slot, (id, image)) in image_ids.iter().zip(images).enumerate() {
        let locations = layout.formats.iter().zip(&thumbnails);
        let locations = locations.map(|(format, thumbnail)| {
            let offset = thumbnail.offset + slot as u32 * format.slot_size();
            (*format, offset)
        });
        entries.extend(image_entry(*id, image, &locations.collect::<Vec<_>>()));
    }
    let mut result = database.to_vec();
    result.splice(
        layout.images_end..layout.images_end,
        entries.iter().copied(),
    );
    let grow = |result: &mut [u8], offset: usize, by: u32| {
        let value = read_u32(database, offset)?.checked_add(by).ok_or(DAMAGED)?;
        result[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
        Ok::<_, Error>(())
    };
    grow(&mut result, 0x08, entries.len() as u32)?;
    grow(&mut result, 0x1c, count)?;
    grow(&mut result, layout.images_section + 8, entries.len() as u32)?;
    grow(&mut result, layout.images_list + 8, count)?;

    Ok(Appended {
        image_ids,
        database: result,
        thumbnails,
    })
}

/// 새 항목을 끼워 넣는 데 필요한 위치들.
struct Layout {
    images_section: usize,
    images_list: usize,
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
                    check_items(data, list, end, b"mhli", b"mhii")?;
                    images = Some((offset, list, end));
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

        let (images_section, images_list, images_end) = images.ok_or(DAMAGED)?;
        if formats.is_empty() || offset != data.len() {
            return Err(DAMAGED);
        }
        Ok(Self {
            images_section,
            images_list,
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

    #[test]
    fn appends_images_without_touching_existing_ones() {
        let cover = Cover::decode(&png(10, 10, [1, 2, 3])).unwrap();
        let empty = empty_database();
        let first = append(&empty, &[image(7, &cover)], |_| Ok(0)).unwrap();
        assert_eq!(first.image_ids, [100]);
        // 실제 기기의 항목 크기와 같다.
        assert_eq!(first.database.len(), empty.len() + 928);

        let sizes = |name: &str| {
            let thumbnail = first.thumbnails.iter().find(|t| t.file_name == name);
            Ok(thumbnail.unwrap().pixels.len() as u64)
        };
        let blue = Cover::decode(&png(10, 10, [0, 0, 255])).unwrap();
        let more = [image(-8, &cover), image(9, &blue)];
        let second = append(&first.database, &more, sizes).unwrap();
        assert_eq!(second.image_ids, [101, 102]);

        let layout = Layout::parse(&second.database).unwrap();
        let list = layout.images_list;
        let end = layout.images_end;
        let items = check_items(&second.database, list, end, b"mhli", b"mhii").unwrap();
        assert_eq!(items.len(), 3);
        assert_eq!(read_u32(&second.database, 0x1c).unwrap(), 103);
        assert_eq!(
            second.database[items[0]..items[1]],
            first.database[items[0]..items[1]]
        );
        assert_eq!(
            second.database[items[1] + 0x14..][..8],
            (-8i64).to_le_bytes()
        );
        for thumbnail in &second.thumbnails {
            // 이미 한 장이 있던 파일에 두 장을 더했다.
            let slot = thumbnail.offset as usize;
            assert_eq!(thumbnail.pixels.len(), slot * 2);
            assert_eq!(thumbnail.pixels[slot..slot + 2], [0x1f, 0], "파랑");
        }
        // 88×88 사진의 위치.
        let offset = |item: usize| {
            read_u32(
                &second.database,
                items[item] + IMAGE_HEADER_SIZE + 24 + 0x14,
            )
            .unwrap()
        };
        assert_eq!([0, 1, 2].map(offset), [0, 15488, 30976]);
        let names: Vec<_> = second.thumbnails.iter().map(|t| &t.file_name[..]).collect();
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
    fn rejects_unexpected_structure() {
        let cover = Cover::decode(&png(10, 10, [1, 2, 3])).unwrap();
        let images = [image(1, &cover)];
        let database = empty_database();
        assert!(append(&database[..200], &images, |_| Ok(0)).is_err());
        assert!(
            append(&database, &images, |_| Ok(3)).is_err(),
            "칸 중간에서 끝난 파일"
        );
        let mut wrong_count = database.clone();
        wrong_count[FILE_HEADER_SIZE + 96 + 8] = 1;
        assert!(append(&wrong_count, &images, |_| Ok(0)).is_err());
    }
}
