param(
  [Parameter(Mandatory = $true)][string]$SourceDirectory,
  [Parameter(Mandatory = $true)][string]$WorkspaceDirectory
)

$ErrorActionPreference = 'Stop'
$expectedCommit = '04dfcbb7128982d78b63a2ecb15f6d20c7305f44'
$expectedVersion = 'v1.0.0-rc.52'
$sourcePath = Resolve-Path -LiteralPath $SourceDirectory -ErrorAction Stop
$workspacePath = Resolve-Path -LiteralPath $WorkspaceDirectory -ErrorAction Stop
$source = $sourcePath.Path
$workspace = $workspacePath.Path
$patch = Join-Path $workspace 'validation/phase0/patches/newapi-managed.patch'
$output = Join-Path $workspace 'src-tauri/newapi'
$temp = Join-Path $env:RUNNER_TEMP 'clasho-newapi-build'
$exe = Join-Path $temp 'new-api.exe'
$archive = Join-Path $temp 'newapi-source.tar.gz'

if (-not (Test-Path -LiteralPath $env:RUNNER_TEMP -PathType Container)) {
  throw 'RUNNER_TEMP must name an existing temporary directory.'
}
if (Test-Path -LiteralPath $output) {
  throw "Refusing to replace existing Tauri resources: $output"
}
$actualCommit = (& git -C $source rev-parse HEAD 2>$null | Out-String).Trim()
if ($LASTEXITCODE -ne 0 -or $actualCommit -ne $expectedCommit) {
  throw 'NewAPI checkout does not match the pinned source commit.'
}
$versionFile = Join-Path $source 'VERSION'
if (-not (Test-Path -LiteralPath $versionFile -PathType Leaf)) {
  throw 'NewAPI checkout is missing its VERSION file.'
}
$actualVersion = (Get-Content -LiteralPath $versionFile -Raw | Out-String).Trim()
if ($actualVersion -ne $expectedVersion) {
  throw 'NewAPI checkout version does not match the pinned version.'
}

New-Item -ItemType Directory -Path $temp | Out-Null
git -C $source apply --check $patch
if ($LASTEXITCODE -ne 0) { throw 'Managed patch does not apply cleanly.' }
git -C $source apply $patch
if ($LASTEXITCODE -ne 0) { throw 'Could not apply the managed NewAPI patch.' }

$env:VITE_REACT_APP_VERSION = $expectedVersion
Push-Location (Join-Path $source 'web')
try {
  bun install --frozen-lockfile
  if ($LASTEXITCODE -ne 0) { throw 'Bun dependency installation failed.' }
  bun run build
  if ($LASTEXITCODE -ne 0) { throw 'NewAPI web frontend build failed.' }
} finally {
  Pop-Location
}

$env:GOOS = 'windows'
$env:GOARCH = 'amd64'
$env:CGO_ENABLED = '0'
$env:GOFLAGS = '-tags=nomsgpack'
Push-Location $source
try {
  go test . ./controller ./model -run 'Test(ReadManagedBootstrap|ManagedListener|ManagedBootstrapRequiresInheritedPipe|ManagedSetup|ManagedModeRejectsAnonymousSetupRoute|ManagedRetryPolicy)' -count=1
  if ($LASTEXITCODE -ne 0) { throw 'Pinned NewAPI managed regression tests failed.' }
  go vet . ./controller ./model
  if ($LASTEXITCODE -ne 0) { throw 'Pinned NewAPI go vet failed.' }
  go build -trimpath -o $exe .
  if ($LASTEXITCODE -ne 0) { throw 'Pinned Windows x64 NewAPI build failed.' }
} finally {
  Pop-Location
}

# Deliver the exact checked-out source and its first-party license notices.
# The separately shipped patch turns that pinned source into the executable.
tar.exe -czf $archive --exclude=.git --exclude=web/node_modules -C $source .
if ($LASTEXITCODE -ne 0) { throw 'Could not archive corresponding NewAPI source.' }

node (Join-Path $workspace 'scripts/stage-managed-newapi.mjs') `
  --source-exe $exe `
  --source-archive $archive `
  --patch $patch `
  --output $output `
  --version $expectedVersion `
  --source-commit $expectedCommit `
  --license AGPL-3.0
if ($LASTEXITCODE -ne 0) { throw 'NewAPI resource staging failed.' }

Write-Output "Staged fixed NewAPI resources at $output; manifest acceptance remains staged_only."
