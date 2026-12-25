# MyOldIpod

iTunes 없이 아이팟 나노 6세대에 MP3와 앨범 사진을 넣는 Windows 앱이다. MP3나 폴더를 창에 끌어다 놓고, 표지를 검색해 고르고, 한 번에 넣는다.

## 앱 실행

```powershell
cargo run --release -p ipod-app
```

- **곡 넣기**: MP3나 폴더를 끌어다 놓는다. 제목·아티스트·앨범을 고칠 수 있고, 원본 파일은 바꾸지 않는다. 아이팟에 이미 있는 곡은 빼고 넣는다.
- **표지**: MP3에 들어 있는 사진, 같은 폴더의 `Folder.jpg`·`cover.jpg` 순으로 자동으로 쓴다. 없으면 검색해서 고르거나 그림 파일을 창에 놓는다. 검색할 때 아티스트와 앨범 이름, 그리고 이 앱의 이름과 저장소 주소가 MusicBrainz로 전송된다.
- **아이팟 곡 목록**: 들어 있는 곡을 찾고, 골라서 사진을 채우거나 지우거나 재생목록에 담는다. 아이팟의 MP3 안에 든 사진을 찾아 채울 수도 있다.
- **재생목록**: 만들고, 이름과 순서를 바꾸고, 지운다. "아이팟에 저장"을 눌러야 아이팟에 쓴다. 스마트 재생목록은 보기만 한다.
- **백업**: 아이팟을 고치기 전마다 자동으로 백업하고, 고른 백업으로 되돌릴 수 있다. 지운 곡은 음악 파일까지 백업해 두므로 함께 돌아온다.

아이팟에 쓰는 동안에는 케이블을 뽑지 않는다.

전체 계획은 [제품 계획](Docs/Research/00-product-plan.md)에 있다.

## 사용

아이팟을 연결하고 실행한다.

| 명령 | 하는 일 | 아이팟에 쓰기 |
| --- | --- | --- |
| `cargo run -p ipod-cli -- list` | 들어 있는 곡 보기 | 안 함 |
| `cargo run -p ipod-cli -- add <MP3> [--cover <그림>]` | MP3 한 곡과 앨범 사진 넣기 | 함 |
| `cargo run -p ipod-cli -- verify` | DB 서명 확인 | 안 함 |
| `cargo run -p ipod-cli -- backup` | DB와 앨범 사진을 `사용자 폴더\MyOldIpod\Backups`에 백업 | 안 함 |
| `cargo run -p ipod-cli -- restore <백업 폴더>` | 백업 당시로 되돌리기 | 함 |

`add`는 넣기 전에 자동으로 백업하고, 쓰다가 실패하면 되돌린다. `--cover`를 생략하면 MP3에 들어 있는 사진을 쓴다.

백업에 음악 파일은 앱에서 지운 곡의 것만 들어간다. 다른 방법으로 지운 음악 파일은 복원해도 돌아오지 않는다. 복원은 시작하기 전에 지금 상태를 먼저 백업한다.

## 개발

```powershell
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

실제 아이팟의 백업이 있으면 그 사본을 고쳐 보는 테스트도 돌릴 수 있다.

```powershell
$env:MYOLDIPOD_BACKUP = "<백업 폴더>"; $env:MYOLDIPOD_MUSIC = "<음악 폴더>"; cargo test --workspace -- --include-ignored
```

| 크레이트 | 역할 |
| --- | --- |
| `crates/hashab` | DB 서명 계산 |
| `crates/ipod-core` | 기기 찾기, 곡 추가·삭제·목록, 앨범 사진, 재생목록, 서명 확인, 백업과 복원 |
| `crates/ipod-cli` | 명령줄 도구 `myoldipod-cli` |
| `crates/ipod-app` | 화면 앱 `MyOldIpod.exe`: 끌어다 놓기, 곡 목록, 표지 검색, 재생목록, 백업과 복원 |

작업 규칙은 [Docs/Rules](Docs/Rules/README.md)를 따른다. `crates/hashab`은 [dstaley/hashab](https://github.com/dstaley/hashab)(The Unlicense)을 옮긴 것이고, `edonr.rs`에는 원저작자의 고지를 그대로 두었다.
