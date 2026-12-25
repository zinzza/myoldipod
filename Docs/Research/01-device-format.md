# 기기 형식

나노 6세대가 음악을 저장하는 방식이다. **확인**은 실제 기기의 파일로 직접 본 것, **추정**은 아직 확인하지 못한 것이다.

## 파일

기기는 FAT32 이동식 디스크로 보인다. 아래 경로는 모두 `iPod_Control` 아래다.

| 경로 | 내용 |
| --- | --- |
| `Music/` | MP3 파일 |
| `iTunes/iTunes Library.itlp/Library.itdb` | 곡·앨범·아티스트 정보(SQLite) |
| `iTunes/iTunes Library.itlp/Locations.itdb` | 곡과 파일 경로의 연결(SQLite) |
| `iTunes/iTunes Library.itlp/Locations.itdb.cbk` | `Locations.itdb`의 서명 |
| `iTunes/iTunes Library.itlp/{Dynamic,Extras,Genius}.itdb` | 재생 횟수, 가사, Genius(SQLite) |
| `iTunes/iTunesCDB` | 곡 목록 전체. 244바이트 머리말 뒤가 zlib로 압축돼 있다 |
| `Artwork/ArtworkDB`, `Artwork/F<번호>_1.ithmb` | 앨범 사진 목록과 픽셀 데이터 |

## 서명(HashAB)

기기 ID, SHA1, 임의의 23바이트로 57바이트 서명을 만든다. 구현은 `crates/hashab`에 있다. 기기 ID는 USB 일련번호로 보이는 8바이트 FireWire GUID이며, 드라이브 속성의 일련번호(12자)와는 다른 값이다.

- **확인** — `Locations.itdb.cbk` = 서명(57) + 블록 SHA1 전체의 SHA1(20) + 1KB 블록별 SHA1(20 × n). 서명 대상은 가운데 20바이트다.
- **확인** — `iTunesCDB`의 서명은 0xAB에 있다. 압축된 파일 그대로에서 DB ID(0x18, 8바이트)와 서명 자리를 0으로 두고 낸 SHA1에 서명한다.
- **확인** — `iTunesCDB`를 고치지 않고 SQLite DB에만 곡을 추가해도 기기에 새 곡이 보인다. iTunes가 이 상태의 기기를 어떻게 다루는지는 확인하지 않았다.

## 앨범 사진

- **확인** — 픽셀은 RGB565 리틀 엔디언이다. `F<번호>_1.ithmb`에 같은 크기의 칸으로 빈틈없이 이어진다.

| 파일 | 크기 | 한 칸 |
| --- | --- | --- |
| `F1073_1.ithmb` | 240×240 | 115,200바이트 |
| `F1085_1.ithmb` | 88×88 | 15,488바이트 |
| `F1089_1.ithmb` | 58×58 | 6,728바이트 |
| `F1074_1.ithmb` | 50×50 | 5,000바이트 |

- **확인** — `ArtworkDB`는 `mhfd`(파일) 아래 구역 `mhsd`가 셋이다: 1 사진 목록(`mhli`→`mhii`), 2 앨범 목록(비어 있음), 3 크기 목록(`mhlf`→`mhif`). 사진 하나(`mhii`)는 928바이트이고 크기별 위치(`mhni`) 네 개를 가진다.
- **확인** — `mhfd`의 0x1C가 다음 사진 번호다. 이 번호를 `item.artwork_cache_id`에 적고 `item.artwork_status`를 1로 둔다. 사진이 없으면 0과 2다.
- **추정** — `mhfd`의 0x20부터 있는 16바이트는 뜻을 모른다. 파일 전체의 MD5나 SHA1은 아니다. 사진을 더할 때 그대로 둔다.

## 곡 추가

곡 하나를 넣을 때 바뀌는 표다. 모두 실제 기기의 값에서 확인한 규칙이다.

| 표 | 규칙 |
| --- | --- |
| `item` | 시각은 2001-01-01(UTC)부터 센 초. 이름이 없는 열은 NULL |
| `track_artist` | 곡의 아티스트. 대소문자를 구분하지 않고 찾는다 |
| `artist` | 앨범 아티스트. 태그가 없으면 곡의 아티스트 |
| `album` | 이름과 앨범 아티스트가 모두 같아야 같은 앨범 |
| `genre_map`, `composer` | 이름마다 하나 |
| `avformat_info` | MPEG-1은 301, MPEG-2는 302 |
| `item_to_container` | `db_info.primary_container_pid` 목록의 맨 끝 |
| `track_size_calc` | 음악 파일 크기의 합 |
| `Locations.location` | 파일 위치. 확장자와 종류는 네 글자 코드 |
| `Dynamic.item_stats` | 재생 횟수 |

정렬 번호(`*_order`)는 이름마다 100씩 띄어 적고(`genre_map`만 1씩), 같은 이름은 같은 번호를 쓴다. "알 수 없음"은 기준 표에서 4294967295, `item`에서는 마지막 이름의 다음 번호다. 이름의 순서는 `crates/ipod-core/src/sort.rs`에 적었다.

## 참고

- [dstaley/hashab](https://github.com/dstaley/hashab) — HashAB의 C 구현(The Unlicense)
- [buldiei/ipodsync](https://github.com/buldiei/ipodsync) — 나노 6·7세대용 Python 도구(MIT). 7세대에서만 확인됐고 앨범 사진 형식이 다르다
