$repoRoot = Split-Path -Parent $PSScriptRoot
$repoParent = Split-Path -Parent $repoRoot
$workspaceRoot = if ((Split-Path -Leaf $repoParent) -eq ".worktrees") {
    Split-Path -Parent $repoParent
} else {
    $repoRoot
}
$rustRoot = Join-Path $workspaceRoot ".rust-local"
$env:CARGO_HOME = Join-Path $rustRoot "cargo"
$env:RUSTUP_HOME = Join-Path $rustRoot "rustup"
$env:RUSTUP_DIST_SERVER = if ($env:RUSTUP_DIST_SERVER) { $env:RUSTUP_DIST_SERVER } else { "https://rsproxy.cn" }
$env:RUSTUP_UPDATE_ROOT = if ($env:RUSTUP_UPDATE_ROOT) { $env:RUSTUP_UPDATE_ROOT } else { "$($env:RUSTUP_DIST_SERVER)/rustup" }
$env:Path = "$($env:CARGO_HOME)\bin;$env:Path"
