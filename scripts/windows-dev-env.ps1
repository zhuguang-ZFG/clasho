# Dot-source this script before running development commands in PowerShell.
$conviaGitBin = Join-Path $env:ProgramFiles 'Git\bin'
if ($env:CONVIA_GIT_ROOT) {
    $conviaGitBin = Join-Path $env:CONVIA_GIT_ROOT 'bin'
}
if (-not (Test-Path -LiteralPath (Join-Path $conviaGitBin 'bash.exe'))) {
    $conviaGitBin = Join-Path $env:LOCALAPPDATA 'Programs\Git\bin'
}
if (-not (Test-Path -LiteralPath (Join-Path $conviaGitBin 'bash.exe'))) {
    throw 'Git Bash is missing. Install Git for Windows or set CONVIA_GIT_ROOT.'
}
$conviaCargoBin = Join-Path $env:USERPROFILE '.cargo\bin'
if ($env:CARGO_HOME) {
    $conviaCargoBin = Join-Path $env:CARGO_HOME 'bin'
}
$conviaGhBin = Join-Path $env:LOCALAPPDATA 'Programs\GitHub CLI\bin'
$env:Path = (@($conviaGitBin, $conviaCargoBin, $conviaGhBin) +
    ($env:Path -split ';') | Select-Object -Unique) -join ';'
foreach ($conviaTool in 'bash', 'node', 'cargo', 'rustc', 'gh') {
    Get-Command $conviaTool -CommandType Application -ErrorAction Stop |
        Select-Object -First 1 Name, Source
}
