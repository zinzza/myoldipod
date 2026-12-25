# MyOldIpod

iTunes 없이 아이팟 나노 6세대에 MP3와 앨범 사진을 넣는 Windows 앱이다. 지금은 연결된 아이팟의 DB 서명을 확인하는 데까지 되어 있고, 곡을 넣는 기능은 아직 없다. 전체 계획은 [제품 계획](Docs/Research/00-product-plan.md)에 있다.

## 사용

아이팟을 연결하고 실행한다. 아이팟에는 아무것도 쓰지 않는다.

```powershell
cargo run -p ipod-cli -- verify
```

## 개발

```powershell
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

| 크레이트 | 역할 |
| --- | --- |
| `crates/hashab` | DB 서명 계산 |
| `crates/ipod-core` | 기기 찾기, DB 서명 확인 |
| `crates/ipod-cli` | 명령줄 도구 `myoldipod-cli` |

작업 규칙은 [Docs/Rules](Docs/Rules/README.md)를 따른다. `crates/hashab`은 [dstaley/hashab](https://github.com/dstaley/hashab)(The Unlicense)을 옮긴 것이고, `edonr.rs`에는 원저작자의 고지를 그대로 두었다.
