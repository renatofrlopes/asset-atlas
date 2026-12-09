# Builds the release installer without embedding this machine's user/home paths.
# Rust panic locations are remapped with --remap-path-prefix; C code compiled by
# dependencies (aws-lc via rustls) gets MSVC's /d1trimfile for the cargo home.
$ErrorActionPreference = 'Stop'
Set-Location (Split-Path $PSScriptRoot)
$cargoHome = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { "$env:USERPROFILE\.cargo" }
$short = (New-Object -ComObject Scripting.FileSystemObject).GetFolder($cargoHome).ShortPath
$repo = (Get-Location).Path
$env:CFLAGS = "/d1trimfile:$cargoHome\ /d1trimfile:$short\"
$env:RUSTFLAGS = @(
  "--remap-path-prefix=$cargoHome\registry\src=crates",
  "--remap-path-prefix=$cargoHome\git\checkouts=git",
  "--remap-path-prefix=$env:USERPROFILE\.rustup=rustup",
  "--remap-path-prefix=$env:USERPROFILE=home",
  "--remap-path-prefix=$repo=fab-multi-downloader"
) -join ' '
# C objects are cached by cargo; rebuild them so the trim flags apply.
cargo clean --manifest-path src-tauri/Cargo.toml --release -p aws-lc-sys
npm run tauri build
