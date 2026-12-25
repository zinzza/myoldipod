# 개발 안내

## 명령줄 도구

아이팟을 연결하고 실행한다.

| 명령 | 하는 일 | 아이팟에 쓰기 |
| --- | --- | --- |
| `cargo run -p ipod-cli -- list` | 들어 있는 곡 보기 | 안 함 |
| `cargo run -p ipod-cli -- add <음악 파일> [--cover <그림>]` | MP3나 M4A 한 곡과 앨범 사진 넣기 | 함 |
| `cargo run -p ipod-cli -- verify` | DB 서명 확인 | 안 함 |
| `cargo run -p ipod-cli -- backup` | DB와 앨범 사진을 `사용자 폴더\MyOldIPod\Backups`에 백업 | 안 함 |
| `cargo run -p ipod-cli -- restore <백업 폴더>` | 백업 당시로 되돌리기 | 함 |

`add`는 넣기 전에 자동으로 백업하고, 쓰다가 실패하면 되돌린다. `--cover`를 생략하면 파일에 들어 있는 사진을 쓴다.

백업에 음악 파일은 앱에서 지운 곡의 것만 들어간다. 다른 방법으로 지운 음악 파일은 복원해도 돌아오지 않는다. 복원은 시작하기 전에 지금 상태를 먼저 백업한다.

## 언어

화면과 명령줄 도구는 영어가 기본이고, Windows의 표시 언어가 한국어이면 한국어로 나온다. `MYOLDIPOD_LANG`에 `en`이나 `ko`를 적으면 직접 정할 수 있다.

```powershell
$env:MYOLDIPOD_LANG = "en"; cargo run -p ipod-app
```

문구는 두 언어를 나란히 적는다. 값이 없으면 `tr!("Songs", "곡")`, 있으면 `trf!("{name} saved", "{name} 저장됨")`을 쓴다. 테스트 `shows_only_english`가 영어 화면을 모두 돌아보며 한글이 남았는지 확인한다. 나머지 화면 테스트는 한국어로 돈다.

## 검사와 테스트

```powershell
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

실제 아이팟의 백업이 있으면 그 사본을 고쳐 보는 테스트도 돌릴 수 있다.

```powershell
$env:MYOLDIPOD_BACKUP = "<백업 폴더>"; $env:MYOLDIPOD_MUSIC = "<음악 폴더>"; cargo test --workspace -- --include-ignored
```

`MYOLDIPOD_SCREENSHOTS`에 폴더를 적으면 화면 테스트가 화면을 그림으로 저장한다. `MYOLDIPOD_LIGHT`에 아무 값이나 적으면 밝은 테마로 저장한다. 그래픽 장치를 여러 개 동시에 만들고 닫으면 드라이버가 죽을 수 있으므로 `-- --test-threads=1`을 붙인다. 2026-12-25에 NVIDIA 드라이버(32.0.15.9571) 안에서 힙 손상이 한 번 났다.

| 크레이트 | 역할 |
| --- | --- |
| `crates/hashab` | DB 서명 계산 |
| `crates/ipod-core` | 기기 찾기, 곡 추가·삭제·목록, 곡 정보 고치기, 앨범 사진, 재생목록, 음량 맞추기, PC로 꺼내기, 서명 확인, 백업과 복원 |
| `crates/ipod-cli` | 명령줄 도구 `myoldipod-cli` |
| `crates/ipod-app` | 화면 앱 `MyOldIPod.exe`: 끌어다 놓기, 곡 목록, 곡 듣기, 표지 검색, 재생목록, 백업과 복원 |

화면 앱의 설정(음량)은 `사용자 폴더\MyOldIPod\settings.json`에 있다.

테스트에 쓰는 `tone.m4a`와 `lossless.m4a`는 ffmpeg로 만든 소리다. 다른 사람의 음악을 넣지 않는다.

작업 규칙은 [Rules](Rules/README.md)를 따른다. `crates/hashab`은 [dstaley/hashab](https://github.com/dstaley/hashab)(The Unlicense)을 옮긴 것이고, `edonr.rs`에는 원저작자의 고지를 그대로 두었다.

배포는 [배포 절차](release.md)를, 전체 계획은 [제품 계획](Research/00-product-plan.md)을 따른다.
