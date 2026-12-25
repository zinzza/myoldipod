# 기기 형식

나노 6세대가 음악을 저장하는 방식이다. **확인**은 실제 기기의 파일로 직접 본 것, **추정**은 아직 확인하지 못한 것이다.

## 파일

기기는 FAT32 이동식 디스크로 보인다. 아래 경로는 모두 `iPod_Control` 아래다.

| 경로 | 내용 |
| --- | --- |
| `Music/` | 음악 파일(MP3, M4A) |
| `iTunes/iTunes Library.itlp/Library.itdb` | 곡·앨범·아티스트 정보(SQLite) |
| `iTunes/iTunes Library.itlp/Locations.itdb` | 곡과 파일 경로의 연결(SQLite) |
| `iTunes/iTunes Library.itlp/Locations.itdb.cbk` | `Locations.itdb`의 서명 |
| `iTunes/iTunes Library.itlp/{Dynamic,Extras,Genius}.itdb` | 재생 횟수, 가사, Genius(SQLite) |
| `iTunes/iTunesCDB` | 곡 목록 전체. 244바이트 머리말 뒤가 zlib로 압축돼 있다 |
| `Artwork/ArtworkDB`, `Artwork/F<번호>_1.ithmb` | 앨범 사진 목록과 픽셀 데이터 |

## 서명(HashAB)

기기 ID, SHA1, 임의의 23바이트로 57바이트 서명을 만든다. 구현은 `crates/hashab`에 있다. 기기 ID는 USB 일련번호로 보이는 8바이트 FireWire GUID이며, 드라이브 속성의 일련번호(12자)와는 다른 값이다. Windows 업데이트가 Apple 드라이버(`AppleIPod`)를 설치하면 아이팟이 복합 장치가 되어 디스크 장치의 이름이 바뀌므로, 일련번호는 디스크의 부모 장치를 따라 올라가 `USB\VID_05AC&PID_1266\` 장치에서 읽는다.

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

곡 하나를 넣을 때 바뀌는 표다. "추정"이라고 적은 것 말고는 실제 기기의 값에서 확인한 규칙이다.

| 표 | 규칙 |
| --- | --- |
| `item` | 시각은 2001-01-01(UTC)부터 센 초. 이름이 없는 열은 NULL |
| `track_artist` | 곡의 아티스트. 대소문자를 구분하지 않고 찾는다 |
| `artist` | 앨범 아티스트. 태그가 없으면 곡의 아티스트 |
| `album` | 이름과 앨범 아티스트가 모두 같아야 같은 앨범 |
| `genre_map`, `composer` | 이름마다 하나 |
| `avformat_info` | 형식은 MPEG-1 301, MPEG-2 302, AAC 502(추정). 소리 크기는 아래 "음량" |
| `location_kind_map` | 파일 종류의 이름. 없으면 새로 적는다 |
| `item_to_container` | `db_info.primary_container_pid` 목록의 맨 끝 |
| `track_size_calc` | 음악 파일 크기의 합 |
| `Locations.location` | 파일 위치. 확장자와 종류는 네 글자 코드 |
| `Dynamic.item_stats` | 재생 횟수 |

정렬 번호(`*_order`)는 이름마다 100씩 띄어 적고(`genre_map`만 1씩), 같은 이름은 같은 번호를 쓴다. "알 수 없음"은 기준 표에서 4294967295, `item`에서는 마지막 이름의 다음 번호다. 이름의 순서는 `crates/ipod-core/src/sort.rs`에 적었다.

- **추정** — 실제 기기에는 AAC 곡이 없어 값을 보지 못했다. `audio_format` 502와 확장자 코드 `M4A `는 libgpod가 적는 값이고, 종류의 이름 "AAC audio file"은 MP3의 이름("MPEG 오디오 파일")을 본떠 정했다.

## 곡 정보 고치기

- 이름이 바뀐 곡을 새 아티스트·앨범으로 옮기고, 곡이 없어진 이름을 지운 뒤 정렬 번호를 다시 적는다. 실제 기기 데이터의 사본에서 고쳤다가 되돌리면 순서까지 처음과 같다.
- 이름은 대소문자를 구분하지 않고 찾으므로, 대소문자만 고칠 때는 기준 표의 표기도 바꾼다. 음악 파일의 태그는 그대로다.

## 음량

`avformat_info.volume_normalization_energy`는 음량 자동 조절(Sound Check)이 쓰는 값으로 보인다. 0은 재지 않은 곡이다.

- **확인** — iTunes가 넣은 227곡은 모두 0이었다.
- **추정** — 값은 `1000 × 10^(-키울 dB / 10)`이다. 10dB 줄일 곡은 10000, 10dB 키울 곡은 100이다. libgpod가 이 열에 Sound Check 값을 적고, 그 값의 식은 Sound Check를 다루는 여러 프로그램이 같다.
- 앱은 EBU R128로 잰 크기를 -18 LUFS에 맞춘다. 키울 때는 가장 큰 소리가 한계를 넘지 않는 만큼만, 많아도 12dB까지 키운다. 잰 크기는 실제 음악 13곡에서 ffmpeg의 값과 0.05 LU 안에서 같았다.

## 사진 바꾸기

- 새 번호의 사진을 더하고 곡이 그 번호를 가리키게 한다. 쓰는 곡이 없어진 사진은 `ArtworkDB`에서 지운다.
- `.ithmb`에서는 지운 자리를 비워 두고, 다음 사진을 그 자리에 쓴다.

## 곡 삭제

- 곡 추가에서 적은 모든 표에서 지우고, 곡이 하나도 남지 않은 앨범·아티스트·장르도 지운다. iTunes가 남긴 이름 없는 행은 둔다.
- **확인** — 실제 기기의 정렬 번호와 `physical_order`에는 빈 번호가 없다. 지운 뒤에 다시 촘촘하게 적는다.
- **추정** — `iTunesCDB`에는 지운 곡이 남는다. 곡 추가처럼 기기가 SQLite DB만 본다면 문제없다.

## 재생목록

- **확인** — `container`가 목록, `item_to_container`가 순서, `Dynamic.container_ui`가 재생 설정이다. `db_info.primary_container_pid`는 전체 곡 목록이며 `name_order`가 100이고, 나머지는 이름 순서로 200부터다. 숨긴 목록은 `is_hidden`이 1이다.
- **추정** — `container_ui`에 행이 없으면 기기에 보이지 않고, `play_order` 1이 직접 정한 순서다. 나노 5세대용 공개 구현들을 따른 것이다.

## 참고

- [dstaley/hashab](https://github.com/dstaley/hashab) — HashAB의 C 구현(The Unlicense)
- [reupen/ipod_manager](https://github.com/reupen/ipod_manager), [dstaley/clickwheel](https://github.com/dstaley/clickwheel) — 재생목록의 `container_ui` 값
- [Sound Check 값의 식](https://community.mp3tag.de/t/7853/17)
- [libgpod](https://github.com/fadingred/libgpod)(LGPL), [iOpenPod](https://github.com/TheRealSavi/iOpenPod)(GPL-3.0) — DB 열의 뜻
- [buldiei/ipodsync](https://github.com/buldiei/ipodsync) — 나노 6·7세대용 Python 도구(MIT). 7세대에서만 확인됐고 앨범 사진 형식이 다르다

hashab 말고는 형식을 이해하는 데만 참고했고 코드를 가져오지 않았다. 2026-12-25에 낱말 9개 이상이 이어서 같은 곳을 찾아 대조했으며, 겹친 것은 DB의 표와 열 이름, 0이 이어지는 숫자, 짧은 SQL 문장 하나뿐이다. 테스트용 표 구조(`testdata/*.sql`)는 실제 기기의 DB에서 뽑았다. GPL·LGPL 코드는 앞으로도 옮기지 않는다.
