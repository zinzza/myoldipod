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
- **추정** — 기기가 `iTunesCDB`를 쓰는지, SQLite 쪽만 읽는지는 모른다. ipodsync는 나노 7세대에서 SQLite만 고친다. 3단계에서 확인한다.

## 앨범 사진

- **확인** — `F1073`, `F1074`, `F1085`, `F1089` 네 파일이 있다.
- **추정** — 파일 크기로 보면 각각 240×240, 50×50, 88×88, 58×58 크기의 16비트(RGB565) 사진 10장이다. 픽셀 순서와 `ArtworkDB` 구조는 3단계에서 확인한다.
- **확인** — `Library.itdb`의 `item.artwork_status`는 1과 2 두 값이 쓰인다. 1이 사진 있음, 2가 없음으로 **추정**한다.

## 참고

- [dstaley/hashab](https://github.com/dstaley/hashab) — HashAB의 C 구현(The Unlicense)
- [buldiei/ipodsync](https://github.com/buldiei/ipodsync) — 나노 6·7세대용 Python 도구(MIT). 7세대에서만 확인됐고 앨범 사진 형식이 다르다
