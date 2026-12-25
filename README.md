# MyOldIpod

iTunes 없이 아이팟 나노 6세대에 MP3와 앨범 사진을 넣는 Windows 앱이다. 지금은 DB 서명 확인과 백업·복원까지 되어 있고, 곡을 넣는 기능은 아직 없다. 전체 계획은 [제품 계획](Docs/Research/00-product-plan.md)에 있다.

## 사용

아이팟을 연결하고 실행한다.

| 명령 | 하는 일 | 아이팟에 쓰기 |
| --- | --- | --- |
| `cargo run -p ipod-cli -- verify` | DB 서명 확인 | 안 함 |
| `cargo run -p ipod-cli -- backup` | DB와 앨범 사진을 `사용자 폴더\MyOldIpod\Backups`에 백업 | 안 함 |
| `cargo run -p ipod-cli -- restore <백업 폴더>` | 백업 당시로 되돌리기 | 함 |

백업에 음악 파일은 들어가지 않는다. 백업한 뒤 음악 파일을 지웠다면 복원해도 그 곡은 재생되지 않는다. 복원은 시작하기 전에 지금 상태를 먼저 백업한다.

## 개발

```powershell
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

| 크레이트 | 역할 |
| --- | --- |
| `crates/hashab` | DB 서명 계산 |
| `crates/ipod-core` | 기기 찾기, DB 서명 확인, 백업과 복원 |
| `crates/ipod-cli` | 명령줄 도구 `myoldipod-cli` |

작업 규칙은 [Docs/Rules](Docs/Rules/README.md)를 따른다. `crates/hashab`은 [dstaley/hashab](https://github.com/dstaley/hashab)(The Unlicense)을 옮긴 것이고, `edonr.rs`에는 원저작자의 고지를 그대로 두었다.
