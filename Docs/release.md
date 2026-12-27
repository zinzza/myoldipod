# 배포 절차

배포는 사용자가 요청할 때만 한다. 결과물은 [GitHub Releases](https://github.com/zinzza/myoldipod/releases)에 올리는 `MyOldIPod.exe`, `THIRD-PARTY-LICENSES.txt`, `SHA256SUMS.txt`다.

## 준비

- PowerShell 7, Rust(stable, MSVC), Visual Studio Build Tools의 C++ 도구, [GitHub CLI](https://cli.github.com)
- `gh auth login`으로 이 저장소에 쓰기 권한이 있는 계정에 로그인한다.
- PC의 Rust를 새 버전으로 올리면 `.github/workflows/test.yml`의 버전도 함께 올린다.

## 순서

1. `Cargo.toml`의 `version`을 올리고 `cargo check`로 `Cargo.lock`에 반영한다. 첫 버전은 `0.1.0`이다.
   - 고치기만 했으면 `0.1.1`, 기능이 늘었으면 `0.2.0`처럼 올린다.
   - `0.2.0-beta.1`처럼 `-`가 있으면 시험판으로 올라가고, README의 다운로드 링크는 바뀌지 않는다.
2. `Docs/releases/v<버전>.md`에 릴리즈 설명을 영어와 한글로 쓴다.
3. 연습 실행으로 검사, 테스트, 빌드를 확인한다. GitHub에는 아무것도 올리지 않는다.

   ```powershell
   ./scripts/release.ps1 -DryRun
   ```

4. 커밋하고 `main`을 푸시한다.
5. 배포한다.

   ```powershell
   ./scripts/release.ps1 -NotesFile Docs/releases/v0.1.0.md
   ```

스크립트는 커밋하지 않은 변경이 있거나, `main`이 `origin/main`과 다르거나, 같은 태그가 이미 있으면 멈춘다. 올린 뒤에는 exe를 공개 주소에서 다시 받아 SHA-256을 견준다.

배포한 뒤 파일을 따로 더 받아 확인하지 않는다. 받을 때마다 다운로드 수가 올라가고, 확인은 스크립트가 이미 한다. 올라간 파일의 이름, 크기, SHA-256은 받지 않고도 볼 수 있다.

```powershell
gh release view v0.1.0 --json assets --jq '.assets[] | [.name, .size, .digest] | @tsv'
```

README의 다운로드 배지는 두 개다. `downloads`는 모든 버전의 모든 파일을, `downloads (latest)`는 최신 버전의 `MyOldIPod.exe`만 센다. 둘 다 스크립트가 확인하며 받는 1회가 들어 있다.

이미 공개한 버전의 파일은 바꾸지 않는다. 고친 뒤 버전을 올려 새로 배포한다.

## 소개 영상과 화면 그림

`assets/intro.mp4`와 `assets/intro.webp`는 같은 영상이다. 곡과 표지는 모두 지어낸 것이고 음악도 합성한 소리다. 화면이 크게 바뀌면 새로 만든다. `assets/screenshots`도 지어낸 곡으로 찍고, 단추가 바뀌면 배포할 때 새로 찍는다.
