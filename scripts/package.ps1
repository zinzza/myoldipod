#requires -Version 7.0
<#
.SYNOPSIS
  검사와 테스트를 거쳐 배포할 파일을 publish 폴더에 만든다.
.PARAMETER Tag
  v0.1.0 같은 태그. 주면 Cargo.toml의 버전과 같은지 확인한다.
#>
param([string]$Tag)

$ErrorActionPreference = 'Stop'

function Invoke-Checked([string]$Name, [scriptblock]$Command) {
    Write-Host "== $Name"
    & $Command
    if ($LASTEXITCODE) { throw "$Name 실패 (종료 코드 $LASTEXITCODE)" }
}

Push-Location (Split-Path $PSScriptRoot)
try {
    $metadata = cargo metadata --format-version 1 --locked --filter-platform x86_64-pc-windows-msvc
    if ($LASTEXITCODE) { throw 'Cargo.toml이나 Cargo.lock을 읽지 못했습니다.' }
    $packages = ($metadata | ConvertFrom-Json -AsHashtable).packages
    $version = $packages.Where({ $_.name -eq 'ipod-app' })[0].version
    if ($Tag -and $Tag -ne "v$version") { throw "태그 $Tag 와 Cargo.toml의 버전 $version 이 다릅니다." }

    Invoke-Checked '형식 검사' { cargo fmt --all --check }
    Invoke-Checked '정적 검사' { cargo clippy --locked --workspace --all-targets -- -D warnings }
    Invoke-Checked '테스트' { cargo test --locked --workspace }
    # 오류 메시지에 이 PC의 사용자 폴더와 작업 폴더가 남지 않게 한다
    $cargoHome = $env:CARGO_HOME ?? (Join-Path $HOME '.cargo')
    $flags = "--remap-path-prefix=$cargoHome=cargo", "--remap-path-prefix=$PWD=."
    $config = 'target.x86_64-pc-windows-msvc.rustflags=' + (ConvertTo-Json -Compress $flags)
    # C 라이브러리는 짧은 이름(CARGO~1)으로 된 경로를 쓰기도 한다
    $short = (New-Object -ComObject Scripting.FileSystemObject).GetFolder($cargoHome).ShortPath
    $previous = $env:CFLAGS
    $env:CFLAGS = "$previous /d1trimfile:$cargoHome\ /d1trimfile:$short\".Trim()
    try {
        Invoke-Checked '릴리즈 빌드' { cargo build --release --locked -p ipod-app --target-dir target --config $config }
    }
    finally { $env:CFLAGS = $previous }

    New-Item -ItemType Directory -Force publish | Out-Null
    Copy-Item target/release/MyOldIPod.exe publish/ -Force
    $built = (Get-Item publish/MyOldIPod.exe).VersionInfo.ProductVersion
    if ($built -ne $version) { throw "exe의 버전이 $built 입니다. $version 이어야 합니다." }
    $bytes = [Text.Encoding]::Latin1.GetString([IO.File]::ReadAllBytes("$PWD/publish/MyOldIPod.exe"))
    if ($bytes.Contains("\Users\$env:USERNAME\")) { throw 'exe에 이 PC의 사용자 폴더 경로가 들어 있습니다.' }

    Write-Host '== 라이선스 고지'
    $notices = foreach ($package in $packages | Sort-Object { $_.name }, { $_.version }) {
        $folder = Split-Path $package.manifest_path
        $files = Get-ChildItem $folder -File | Where-Object Name -Match '^(LICEN[SC]E|COPYING|NOTICE|UNLICENSE)'
        if (-not $package.source -and -not $files) { continue }
        "`n==== $($package.name) $($package.version) ($($package.license)) $($package.repository)"
        $files | ForEach-Object { Get-Content $_ -Raw }
    }
    # 라이선스 파일을 싣지 않은 라이브러리는 고를 수 있으면 Apache-2.0을 따르고, 그 전문을 한 번 싣는다
    $bare = $packages.Where({ $_.source -and -not (Get-ChildItem (Split-Path $_.manifest_path) -File | Where-Object Name -Match '^(LICEN[SC]E|COPYING|NOTICE|UNLICENSE)') })
    $texts = [ordered]@{ 'Apache-2.0' = @('serde', 'LICENSE-APACHE'); 'BSL-1.0' = @('error-code', 'LICENSE'); 'MPL-2.0' = @($null, 'scripts/MPL-2.0.txt') }
    foreach ($package in $bare) {
        if (-not ($texts.Keys | Where-Object { $package.license.Contains($_) })) { throw "$($package.name)의 라이선스 전문이 없습니다: $($package.license)" }
    }
    $fullTexts = foreach ($id in $texts.Keys) {
        $name, $file = $texts[$id]
        # 어느 라이브러리에도 전문이 없으면 이 저장소에 둔 것을 쓴다
        $folder = $name ? (Split-Path $packages.Where({ $_.name -eq $name })[0].manifest_path) : $PWD
        $names = $bare.Where({ $_.license.Contains($id) }).name -join ', '
        "`n==== $id, used for: $names"
        Get-Content (Join-Path $folder $file) -Raw
    }
    # EDON-R'의 고지는 소스 파일 머리에 있다
    $edonr = Get-Content crates/hashab/src/edonr.rs | Where-Object { $_ -match '^//!' } | ForEach-Object { $_ -replace '^//! ?' }
    $fonts = $packages.Where({ $_.name -eq 'epaint_default_fonts' })[0]
    $fontNotices = Get-ChildItem (Join-Path (Split-Path $fonts.manifest_path) 'fonts') -Filter '*.txt' | ForEach-Object { "`n==== $($_.Name)"; Get-Content $_ -Raw }
    Set-Content publish/THIRD-PARTY-LICENSES.txt (@('MyOldIPod includes the following third-party software, unmodified unless noted.', 'The source code of each library is available at the address next to its name.', '', "==== EDON-R'") + $edonr + $notices + $fullTexts + $fontNotices) -Encoding utf8

    $sums = foreach ($name in 'MyOldIPod.exe', 'THIRD-PARTY-LICENSES.txt') {
        "$((Get-FileHash "publish/$name" -Algorithm SHA256).Hash.ToLower())  $name"
    }
    Set-Content publish/SHA256SUMS.txt (($sums -join "`n") + "`n") -NoNewline -Encoding ascii
    Write-Host "== 완료 v$version"
    $sums | Write-Host
}
finally { Pop-Location }
