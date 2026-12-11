$ErrorActionPreference = "Stop"
. "$PSScriptRoot\enter-rust.ps1"

$repoRoot = Split-Path -Parent $PSScriptRoot
$manifest = Join-Path $repoRoot "rust-toolchain.toml"
$toolchain = [regex]::Match((Get-Content -LiteralPath $manifest -Raw), '(?m)^channel\s*=\s*"([^"]+)"').Groups[1].Value
if (-not $toolchain) {
    throw "No pinned Rust toolchain found in rust-toolchain.toml"
}

$cargoConfig = Join-Path $env:CARGO_HOME "config.toml"
if (-not (Test-Path -LiteralPath $cargoConfig)) {
    New-Item -ItemType Directory -Path $env:CARGO_HOME -Force | Out-Null
    $mirrorConfig = "[source.crates-io]`nreplace-with = 'rsproxy'`n`n[source.rsproxy]`nregistry = 'sparse+https://rsproxy.cn/index/'`n"
    [IO.File]::WriteAllText($cargoConfig, $mirrorConfig, [Text.UTF8Encoding]::new($false))
}

$cargo = Join-Path $env:CARGO_HOME "bin\cargo.exe"
if (-not (Test-Path -LiteralPath $cargo)) {
    $platform = "x86_64-pc-windows-msvc"
    $installerUri = "$($env:RUSTUP_UPDATE_ROOT)/dist/$platform/rustup-init.exe"
    $checksumUri = "$installerUri.sha256"
    $installer = Join-Path $env:TEMP "rustup-init-$platform.exe"
    $checksumFile = "$installer.sha256"

    & curl.exe --fail --location --silent --show-error $checksumUri --output $checksumFile
    if ($LASTEXITCODE -ne 0) { throw "Could not download rustup-init checksum from $checksumUri" }
    $expectedHash = [regex]::Match((Get-Content -LiteralPath $checksumFile -Raw), '^[0-9a-fA-F]{64}').Value.ToLowerInvariant()
    if (-not $expectedHash) { throw "rustup-init checksum response is invalid" }

    & curl.exe --fail --location --silent --show-error $installerUri --output $installer
    if ($LASTEXITCODE -ne 0) { throw "Could not download rustup-init from $installerUri" }
    $actualHash = (Get-FileHash -LiteralPath $installer -Algorithm SHA256).Hash.ToLowerInvariant()
    if ($actualHash -ne $expectedHash) { throw "rustup-init SHA-256 mismatch" }

    & $installer -y --no-modify-path --profile minimal --default-toolchain $toolchain --component rustfmt --component clippy
    if ($LASTEXITCODE -ne 0) { throw "rustup-init failed with exit code $LASTEXITCODE" }
}

& (Join-Path $env:CARGO_HOME "bin\rustup.exe") show active-toolchain
if ($LASTEXITCODE -ne 0) { throw "Rust toolchain is not available" }
& $cargo --version
& (Join-Path $env:CARGO_HOME "bin\rustc.exe") --version
