<div align="center">

<img src="assets/icon.png" width="96" alt="MyOldIPod icon">

<h1>MyOldIPod</h1>

<a href="assets/intro.mp4">
  <img src="assets/intro.webp" width="880" alt="MyOldIPod demo: drag MP3s into the window, search for album art, pick a cover, and copy everything to an iPod nano. MP3를 끌어다 놓고, 표지를 검색해 고르고, 아이팟 나노에 한 번에 넣는다.">
</a>

[Watch the 20-second intro · 20초 소개 영상 보기 (MP4, sound · 소리 포함)](assets/intro.mp4)

[![Latest release](https://img.shields.io/github/v/release/zinzza/myoldipod)](https://github.com/zinzza/myoldipod/releases/latest)
[![Downloads](https://img.shields.io/github/downloads/zinzza/myoldipod/total)](https://github.com/zinzza/myoldipod/releases)
[![Downloads of the latest version](https://img.shields.io/github/downloads/zinzza/myoldipod/latest/MyOldIPod.exe?displayAssetName=false&label=downloads%20%28latest%29)](https://github.com/zinzza/myoldipod/releases/latest)
[![Test](https://github.com/zinzza/myoldipod/actions/workflows/test.yml/badge.svg)](https://github.com/zinzza/myoldipod/actions/workflows/test.yml)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue)](LICENSE)
![Windows 10 | 11](https://img.shields.io/badge/platform-Windows%2010%20%7C%2011-lightgrey)
![iPod nano 6](https://img.shields.io/badge/iPod%20nano-6th%20generation-ff7a59)

**Put MP3s, M4As, and album art on an iPod nano (6th generation). No iTunes needed.**<br>
**iTunes 없이 아이팟 나노 6세대에 MP3·M4A와 앨범 사진을 넣는다.**

[![Download for Windows · Windows용 다운로드](https://img.shields.io/badge/Download_for_Windows_%C2%B7_%EB%8B%A4%EC%9A%B4%EB%A1%9C%EB%93%9C-.exe-2ea44f?style=for-the-badge)](https://github.com/zinzza/myoldipod/releases/latest/download/MyOldIPod.exe)

**[English](#english)** · **[한국어](#한국어)**

Unofficial. Not affiliated with Apple. · 비공식 프로그램이며 Apple과 관계가 없다.

</div>

---

## English

[Install](#install) · [Getting started](#getting-started) · [Backups](#backups) · [Privacy](#privacy) · [Good to know](#good-to-know) · [Build](#build)

- **Drag and drop.** Drop MP3s, M4As, or whole folders into the window and copy them all at once. Songs already on the iPod are skipped.
- **Album art.** Covers come from the music file or its folder. If there isn't one, search online and pick the one you like, or paste a picture you copied in your browser.
- **See and hear what's on it.** Browse the iPod's songs with their covers, sort them by title, artist, or album, and play them one after another on your PC.
- **Tidy up.** Fix titles, artists, and albums, fill in missing covers, delete songs, and make playlists.
- **Even volume.** Songs are measured so that the iPod can play loud and quiet ones at a similar volume.
- **Copy back.** Save songs from the iPod to your PC.
- **Backed up first.** Every change to the iPod is backed up to your PC before it is written. You can turn this off.

The app is in English, or in Korean if Windows is displayed in Korean.

| | |
| --- | --- |
| ![Adding songs: a list of MP3s with covers, and the details of the selected song](assets/screenshots/add.webp) | ![Choosing a cover from the search results](assets/screenshots/cover.webp) |
| ![Songs on the iPod, one of them playing](assets/screenshots/songs.webp) | ![Editing a playlist](assets/screenshots/playlist.webp) |

### Install

1. Download [`MyOldIPod.exe`](https://github.com/zinzza/myoldipod/releases/latest/download/MyOldIPod.exe).
2. Put it in any folder and run it. There is no installer and nothing else to install.

The program is not code-signed, so Windows may show "Windows protected your PC" the first time. Click `More info`, then `Run anyway`. You can check the file against [`SHA256SUMS.txt`](https://github.com/zinzza/myoldipod/releases/latest/download/SHA256SUMS.txt).

| You need | Details |
| --- | --- |
| Windows | 10 or 11, 64-bit |
| iPod | iPod nano 6th generation (the small square one with a touchscreen). Other models are not supported, and the app won't write to them |
| Connection | The iPod must show up as a drive in File Explorer |
| Music | MP3, or M4A with AAC audio. Copy-protected songs and Apple Lossless are skipped, and the app tells you why |

### Getting started

1. Connect the iPod and start the app. The bottom left shows its drive letter and free space.
2. On `Add songs`, drop in music files or folders. You can edit the title, artist, and album. Your original files are not changed.
3. For songs without a cover, click `Find cover`, pick one, and click `Use this cover`. If nothing fits, click `Search Google`, copy a picture in your browser, and click `Paste picture`. You can also drop an image file into the window.
4. Click `Add … songs to iPod`.
5. When it finishes, click the eject button next to the iPod's name at the bottom left, then unplug it.

| Page | What it does |
| --- | --- |
| `Add songs` | Add music files, edit their details, and choose covers |
| `Songs on iPod` | Find songs, sort them by clicking `Title`, `Artist`, or `Album`, edit their info, fill in covers, add them to playlists, copy them to your PC, or delete them |
| `Playlists` | Create, rename, reorder, and delete playlists. Click `Save to iPod` to write the changes. Smart playlists are view-only |
| `Backups` | Back up now, restore an earlier backup, or delete old ones |

The buttons above the song list are icons. Hover over one to see its name and what it does.

**Edit info.** Select songs and click `Edit info…`. With several songs selected, only the fields you change are applied to all of them. This changes what the iPod shows, not the tags inside the music files.

**Copy to PC.** Select songs, click `Copy to PC…`, and choose a folder. Files are named `Artist - Title`, and existing files are never overwritten.

**Even volume.** New songs are measured as you add them. For songs already on the iPod, click `Level volume` once. Then turn on `Settings` > `Music` > `Sound Check` on the iPod. The music files are not changed.

To play a song on your PC, click its cover or double-click its row. The next song in the list follows. These keys work in every song list:

| Key | What it does |
| --- | --- |
| `↑` `↓` `Page Up` `Page Down` `Home` `End` | Move through the list. In `Songs on iPod`, hold `Shift` to select a range |
| `Space` | Play or pause |
| `Delete` | Delete the selected songs from the iPod after asking you, or take a song off the list on the other pages |
| `Ctrl`+`A` | Select every song shown in `Songs on iPod` |

### Backups

Backups are kept in `%USERPROFILE%\MyOldIPod\Backups`. They hold the iPod's song database and album art. When you delete songs in this app, their music files are saved too, so restoring brings them back. Music files removed any other way cannot be restored. Files that did not change since the previous backup are stored only once and shared, so most backups take just a few MB. You can delete any backup without affecting the others.

While `Back up` is checked, a backup is made before every change. Uncheck it next to the save button or on `Backups` if you don't want to keep one; the app remembers your choice. A copy is still made while writing, so the iPod can be put back if something fails, and it is deleted once the change is saved. Songs you delete without a backup cannot be brought back. Restoring always backs up the current state first.

Old backups are not deleted automatically. `Delete old backups…` removes the ones you no longer need. It keeps the 5 newest, the very first one, the ones you made yourself, and the ones that hold deleted songs.

### Privacy

The app goes online only when you search for covers. It sends the artist and album name to Apple's [iTunes Search](https://performance-partners.apple.com/search-api), [Deezer](https://www.deezer.com), and [MusicBrainz](https://musicbrainz.org), and downloads images from Apple, Deezer, and the [Cover Art Archive](https://coverartarchive.org). MusicBrainz also gets the app's name, version, and repository address, as it requires.

`Search Google` opens a Google image search for the artist and album in your browser.

### Good to know

- **Don't unplug the iPod while the app is writing.**
- Adding an MP3 with its cover and playing it has been confirmed on a real iPod nano. **These have not: M4A songs, even volume, editing song info, filling in covers for existing songs, deleting songs, playlists, restoring a backup, and the eject button.** They were tested only on copies of a real iPod's data or a simulated iPod. Try them with a song or two first.
- If you sync with iTunes later, it may undo changes made here. This has not been tested.
- Covers belong to their owners. Use them for your own iPod.

### Build

You need [Rust](https://rustup.rs) (stable, MSVC) and the C++ tools from Visual Studio Build Tools.

```powershell
cargo build --release -p ipod-app
```

This creates `target\release\MyOldIPod.exe`. Developer notes are in [Docs/development.md](Docs/development.md) (Korean).

---

## 한국어

[설치](#설치) · [처음 쓰기](#처음-쓰기) · [백업](#백업) · [개인정보](#개인정보) · [주의사항](#주의사항) · [빌드](#빌드)

- **끌어다 놓기.** MP3, M4A, 폴더를 창에 놓고 한 번에 넣는다. 아이팟에 이미 있는 곡은 빼고 넣는다.
- **앨범 사진.** 음악 파일이나 폴더에 있는 사진을 자동으로 쓴다. 없으면 검색해서 마음에 드는 것을 고르거나, 브라우저에서 복사한 그림을 붙여 넣는다.
- **곡 목록과 듣기.** 아이팟에 든 곡을 앨범 사진과 함께 보고, 제목·아티스트·앨범 순으로 정렬하고, PC에서 이어서 들어 본다.
- **정리.** 제목, 아티스트, 앨범을 고치고, 사진이 없는 곡에 사진을 채우고, 곡을 지우고, 재생목록을 만든다.
- **고른 음량.** 곡마다 소리 크기를 재어, 큰 곡과 작은 곡을 아이팟이 비슷한 크기로 들려주게 한다.
- **PC로 꺼내기.** 아이팟에 든 곡을 PC에 저장한다.
- **백업 먼저.** 아이팟을 고치기 전마다 PC에 백업한다. 끌 수도 있다.

한국어 Windows에서는 한국어로, 다른 언어의 Windows에서는 영어로 나온다. 화면 모습은 [위의 영어 화면](#english)과 같다.

### 설치

1. [`MyOldIPod.exe`](https://github.com/zinzza/myoldipod/releases/latest/download/MyOldIPod.exe)를 받는다.
2. 원하는 폴더에 두고 실행한다. 설치 과정이 없고 따로 깔 것도 없다.

서명하지 않은 프로그램이라 처음 실행할 때 Windows가 "PC 보호" 창을 띄울 수 있다. `추가 정보`를 누른 뒤 `실행`을 누른다. 받은 파일은 [`SHA256SUMS.txt`](https://github.com/zinzza/myoldipod/releases/latest/download/SHA256SUMS.txt)로 대조할 수 있다.

| 필요한 것 | 내용 |
| --- | --- |
| Windows | 10 또는 11, 64비트 |
| 아이팟 | 아이팟 나노 6세대(터치 화면이 있는 작고 네모난 모델). 다른 기종은 지원하지 않으며 앱이 쓰지 않는다 |
| 연결 | 파일 탐색기에 아이팟이 드라이브로 보여야 한다 |
| 음악 | MP3, 또는 AAC로 된 M4A. 복사 방지가 걸린 곡과 Apple Lossless는 까닭을 알리고 건너뛴다 |

### 처음 쓰기

1. 아이팟을 연결하고 앱을 켠다. 왼쪽 아래에 드라이브와 남은 공간이 나온다.
2. `곡 넣기`에 음악 파일이나 폴더를 끌어다 놓는다. 제목, 아티스트, 앨범을 고칠 수 있고 원본 파일은 바뀌지 않는다.
3. 사진이 없는 곡은 `표지 검색`을 눌러 고른 뒤 `이 표지 쓰기`를 누른다. 마음에 드는 것이 없으면 `구글에서 찾기`를 눌러 브라우저에서 그림을 복사하고 `복사한 그림 붙여넣기`를 누른다. 그림 파일을 창에 놓아도 된다.
4. `아이팟에 N곡 넣기`를 누른다.
5. 끝나면 왼쪽 아래 아이팟 이름 옆의 꺼내기 단추를 누른 뒤 뽑는다.

| 화면 | 하는 일 |
| --- | --- |
| `곡 넣기` | 음악 파일을 담고, 정보를 고치고, 표지를 정한다 |
| `아이팟 곡 목록` | 들어 있는 곡을 찾고, `제목`·`아티스트`·`앨범`을 눌러 정렬한다. 정보를 고치고, 사진을 채우고, 재생목록에 담고, PC에 저장하고, 지운다 |
| `재생목록` | 만들고, 이름과 순서를 바꾸고, 지운다. `아이팟에 저장`을 눌러야 아이팟에 쓴다. 스마트 재생목록은 보기만 한다 |
| `백업` | 지금 백업하거나, 이전 백업으로 되돌리거나, 오래된 백업을 지운다 |

곡 목록 위의 단추는 그림으로 되어 있다. 마우스를 올리면 이름과 하는 일이 나온다.

**정보 고치기.** 곡을 고르고 `정보 고치기…`를 누른다. 여러 곡을 고르면 바꾼 칸만 모두에 적용한다. 아이팟에 보이는 정보가 바뀌고, 음악 파일 안의 태그는 그대로다.

**PC에 저장.** 곡을 고르고 `PC에 저장…`을 누른 뒤 폴더를 고른다. 파일 이름은 `아티스트 - 제목`이고, 이미 있는 파일은 덮어쓰지 않는다.

**음량 맞추기.** 새로 넣는 곡은 저절로 잰다. 이미 있던 곡은 `음량 맞추기`를 한 번 누른다. 그런 다음 아이팟에서 `설정` > `음악` > `음량 자동 조절`을 켠다. 음악 파일은 바뀌지 않는다.

앨범 사진을 누르거나 줄을 두 번 누르면 PC에서 그 곡이 재생되고, 끝나면 목록의 다음 곡으로 넘어간다. 곡 목록에서는 이런 키를 쓸 수 있다.

| 키 | 하는 일 |
| --- | --- |
| `↑` `↓` `Page Up` `Page Down` `Home` `End` | 목록에서 움직인다. `아이팟 곡 목록`에서는 `Shift`를 누르면 이어서 고른다 |
| `Space` | 재생하거나 멈춘다 |
| `Delete` | 고른 곡을 아이팟에서 지운다. 지우기 전에 묻는다. 다른 화면에서는 목록에서만 뺀다 |
| `Ctrl`+`A` | `아이팟 곡 목록`에 보이는 곡을 모두 고른다 |

### 백업

백업은 `%USERPROFILE%\MyOldIPod\Backups`에 있다. 아이팟의 곡 데이터베이스와 앨범 사진이 들어간다. 이 앱에서 지운 곡은 음악 파일도 함께 백업하므로 복원하면 돌아온다. 다른 방법으로 지운 음악 파일은 돌아오지 않는다. 앞 백업과 똑같은 파일은 한 번만 저장해 함께 쓰므로 백업은 대부분 몇 MB다. 어느 백업을 지워도 나머지는 온전하다.

`먼저 백업`이 켜져 있으면 아이팟을 고치기 전마다 백업한다. 남기고 싶지 않으면 저장 단추 옆이나 `백업` 화면에서 끈다. 고른 값은 다음에 켤 때도 그대로다. 꺼도 쓰는 동안에는 사본을 만들어 실패하면 되돌리고, 잘 저장하면 지운다. 백업을 끄고 지운 곡은 되살릴 수 없다. 복원할 때는 늘 지금 상태를 먼저 백업한다.

오래된 백업을 자동으로 지우지 않는다. `오래된 백업 정리…`를 누르면 필요 없는 것을 지운다. 최근 5개, 맨 처음 백업, 직접 만든 백업, 지운 곡이 든 백업은 남긴다.

### 개인정보

표지를 검색할 때만 인터넷을 쓴다. 아티스트와 앨범 이름을 애플의 [iTunes Search](https://performance-partners.apple.com/search-api), [Deezer](https://www.deezer.com), [MusicBrainz](https://musicbrainz.org)로 보내고, 그림은 애플, Deezer, [Cover Art Archive](https://coverartarchive.org)에서 받는다. MusicBrainz에는 그쪽 규칙에 따라 앱의 이름, 버전, 저장소 주소도 보낸다.

`구글에서 찾기`는 브라우저에서 아티스트와 앨범 이름으로 구글 이미지 검색을 연다.

### 주의사항

- **앱이 쓰는 동안에는 아이팟을 뽑지 않는다.**
- MP3와 앨범 사진을 넣고 재생하는 것은 실제 아이팟 나노에서 확인했다. **M4A, 음량 맞추기, 정보 고치기, 기존 곡에 사진 채우기, 곡 삭제, 재생목록, 백업 복원, 꺼내기 단추는 아직 실제 아이팟에서 확인하지 못했다.** 실제 아이팟 데이터의 사본이나 가짜 아이팟으로만 테스트했다. 처음에는 한두 곡으로 해 본다.
- 나중에 iTunes로 동기화하면 여기서 바꾼 내용이 되돌아갈 수 있다. 확인해 보지 않았다.
- 표지의 권리는 원래 주인에게 있다. 내 아이팟에만 쓴다.

### 빌드

[Rust](https://rustup.rs)(stable, MSVC)와 Visual Studio Build Tools의 C++ 도구가 필요하다.

```powershell
cargo build --release -p ipod-app
```

`target\release\MyOldIPod.exe`가 만들어진다. 명령줄 도구, 테스트, 코드 구성은 [개발 안내](Docs/development.md)에 있다.

---

## License · 라이선스

[MIT](LICENSE). `crates/hashab` keeps the original [Unlicense](crates/hashab/LICENSE). · [MIT 라이선스](LICENSE)를 따른다. `crates/hashab`은 원본의 [Unlicense](crates/hashab/LICENSE)를 그대로 따른다.

## Credits · 출처

- [dstaley/hashab](https://github.com/dstaley/hashab) (The Unlicense) — the database signature, ported to Rust in `crates/hashab` · DB 서명 계산을 Rust로 옮겼다. `edonr.rs`에는 원저작자의 고지를 그대로 두었다.
- [AI-Account-Switcher](https://github.com/zinzza/AI-Account-Switcher) ([MIT](scripts/LICENSE-AI-Account-Switcher)) — the scripts in `scripts/` and the release guide are adapted from it · `scripts/`의 스크립트와 배포 절차 문서를 가져와 고쳤다.
- [iTunes Search](https://performance-partners.apple.com/search-api), [Deezer](https://www.deezer.com), [MusicBrainz](https://musicbrainz.org), [Cover Art Archive](https://coverartarchive.org) — cover search · 표지 검색
- [Symphonia](https://github.com/pdeljanov/Symphonia) ([MPL-2.0](scripts/MPL-2.0.txt)) — MP3 and AAC decoding, used unmodified · MP3와 AAC 해독. 고치지 않고 그대로 쓴다.
- [ebur128](https://github.com/sdroege/ebur128) (MIT) — loudness measurement · 소리 크기 재기
- Licenses of the bundled libraries · 함께 들어간 라이브러리의 라이선스: [`THIRD-PARTY-LICENSES.txt`](https://github.com/zinzza/myoldipod/releases/latest/download/THIRD-PARTY-LICENSES.txt)
