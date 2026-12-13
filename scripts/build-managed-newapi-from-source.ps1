param(
  [string]$OutputPath = (Join-Path $PSScriptRoot 'new-api.exe')
)

$ErrorActionPreference = 'Stop'
$version = 'v1.0.0-rc.52'
$expectedGo = 'go1.26.10'
$expectedBun = '1.4.4'
$actualGo = (& go version | Out-String).Trim()
if ($LASTEXITCODE -ne 0 -or $actualGo -notmatch "\b$([regex]::Escape($expectedGo))\b") {
  throw "Build requires Go $expectedGo; found '$actualGo'."
}
$actualBun = (& bun --version | Out-String).Trim()
if ($LASTEXITCODE -ne 0 -or $actualBun -ne $expectedBun) {
  throw "Build requires Bun $expectedBun; found '$actualBun'."
}

$env:VITE_REACT_APP_VERSION = $version
Push-Location (Join-Path $PSScriptRoot 'web')
try {
  & bun install --frozen-lockfile
  if ($LASTEXITCODE -ne 0) { throw 'Bun dependency installation failed.' }
  & bun run build
  if ($LASTEXITCODE -ne 0) { throw 'NewAPI web frontend build failed.' }
} finally {
  Pop-Location
}

$env:GOOS = 'windows'
$env:GOARCH = 'amd64'
$env:CGO_ENABLED = '0'
$env:GOFLAGS = '-tags=nomsgpack'
Push-Location $PSScriptRoot
try {
  & go test . ./controller ./model ./router -run 'Test(ReadManagedBootstrap|ManagedListener|ManagedBootstrapRequiresInheritedPipe|ManagedSetup|ManagedModeRejectsAnonymousSetupRoute|ManagedProbe|ManagedChannel|ManagedRetryPolicy|AccessTokenRouteRulesCoverEveryDashboardRoute)' -count=1
  if ($LASTEXITCODE -ne 0) { throw 'Pinned NewAPI managed regression tests failed.' }
  & go vet . ./controller ./model ./router
  if ($LASTEXITCODE -ne 0) { throw 'Pinned NewAPI go vet failed.' }
  & go build -trimpath -o $OutputPath .
  if ($LASTEXITCODE -ne 0) { throw 'Pinned Windows x64 NewAPI build failed.' }
} finally {
  Pop-Location
}

Write-Output "Built $version for Windows x64 at $OutputPath."
