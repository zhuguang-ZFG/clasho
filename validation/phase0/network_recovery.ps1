[CmdletBinding()]
param(
    [Parameter(Mandatory = $true)]
    [string] $Action,

    [string] $StatePath,
    [string] $TargetsPath,
    [string] $AllowlistPath,
    [string] $OperationId,
    [int] $HoldSeconds = 0,
    [string] $StopAfter = '',
    [int] $TimeoutSeconds = 120
)

$ErrorActionPreference = 'Stop'
try { [Console]::OutputEncoding = [Text.UTF8Encoding]::new($false) } catch { }
$script:SchemaVersion = 1
$script:KnownActions = @('self-test', 'inspect', 'recover', 'apply', 'watchdog', 'install-logon')
if ($Action -notin $script:KnownActions) {
    [Console]::Error.WriteLine('Unknown action; expected one of: ' + ($script:KnownActions -join ', '))
    exit 2
}
$script:AllowedTransitions = @{
    prepared = @('written', 'pending')
    written = @('verified', 'restored', 'conflict', 'pending')
    verified = @('restored', 'conflict', 'pending')
    pending = @('restored', 'conflict', 'pending')
    restored = @()
    conflict = @()
}

function ConvertTo-CanonicalJson {
    param([AllowNull()] $Value)
    return ConvertTo-Json -InputObject $Value -Depth 32 -Compress
}

function Test-SameValue {
    param([AllowNull()] $Left, [AllowNull()] $Right)
    return (ConvertTo-CanonicalJson $Left) -ceq (ConvertTo-CanonicalJson $Right)
}

function Test-IPv4Address {
    param([AllowNull()] $Value)
    if ($Value -isnot [string]) { return $false }
    $parsed = $null
    return [Net.IPAddress]::TryParse($Value, [ref]$parsed) -and
        $parsed.AddressFamily -eq [Net.Sockets.AddressFamily]::InterNetwork -and
        $parsed.ToString() -ceq $Value
}

function Resolve-RestoreDecision {
    param(
        [AllowNull()] $Current,
        [Parameter(Mandatory = $true)][AllowNull()] $Original,
        [Parameter(Mandatory = $true)][AllowNull()] $Target,
        [bool] $WriteSucceeded = $true
    )

    if (-not $WriteSucceeded) {
        return [pscustomobject]@{ status = 'pending'; should_write = $false }
    }
    if (Test-SameValue $Current $Original) {
        return [pscustomobject]@{ status = 'restored'; should_write = $false }
    }
    if (Test-SameValue $Current $Target) {
        return [pscustomobject]@{ status = 'restore'; should_write = $true }
    }
    return [pscustomobject]@{ status = 'conflict'; should_write = $false }
}

function Assert-ValidJournal {
    param([Parameter(Mandatory = $true)] $Journal)
    if ($Journal.schema_version -ne $script:SchemaVersion -or
        $Journal.PSObject.Properties.Name -notcontains 'entries' -or
        $Journal.entries -isnot [array]) {
        throw 'Invalid or unsupported recovery journal.'
    }
    $allowedProxyIds = @('ProxyEnable', 'ProxyServer', 'AutoConfigURL')
    $allowedStatuses = @('prepared', 'written', 'verified', 'restored', 'conflict', 'pending')
    $seenResources = [Collections.Generic.HashSet[string]]::new([StringComparer]::OrdinalIgnoreCase)
    $seenOperations = [Collections.Generic.HashSet[string]]::new([StringComparer]::OrdinalIgnoreCase)
    foreach ($entry in $Journal.entries) {
        $expectedFields = @('kind', 'resource_id', 'original', 'target', 'status',
                            'interface_index', 'owner_pid', 'operation_id')
        $entryFields = @($entry.PSObject.Properties.Name)
        if (@($entryFields | Where-Object { $_ -notin $expectedFields }).Count -gt 0 -or
            @($expectedFields | Where-Object { $_ -notin $entryFields }).Count -gt 0 -or
            $entry.kind -notin @('proxy', 'dns', 'route') -or
            $entry.PSObject.Properties.Name -notcontains 'resource_id' -or
            $entry.PSObject.Properties.Name -notcontains 'original' -or
            $entry.PSObject.Properties.Name -notcontains 'target' -or
            $entry.PSObject.Properties.Name -notcontains 'status' -or
            $entry.PSObject.Properties.Name -notcontains 'interface_index' -or
            $entry.PSObject.Properties.Name -notcontains 'owner_pid' -or
            $entry.PSObject.Properties.Name -notcontains 'operation_id' -or
            $entry.interface_index -isnot [int] -or $entry.interface_index -le 0 -or
            $entry.owner_pid -isnot [int] -or $entry.owner_pid -le 0 -or
            $entry.operation_id -notmatch '\A[A-Za-z0-9][A-Za-z0-9_-]{0,63}\z' -or
            $entry.status -notin $allowedStatuses) {
            throw 'Invalid recovery journal entry.'
        }
        if (($entry.kind -eq 'proxy' -and $entry.resource_id -notin $allowedProxyIds) -or
            ($entry.kind -eq 'dns' -and $entry.resource_id -cne "if:$($entry.interface_index)") -or
            ($entry.kind -eq 'route' -and $entry.resource_id -notmatch "\Aif:$($entry.interface_index)\|([0-9.]+)/(?:[1-9]|[12][0-9]|3[0-2])\z") -or
            -not $seenResources.Add("$($entry.kind):$($entry.resource_id)") -or
            -not $seenOperations.Add($entry.operation_id)) {
            throw 'Recovery journal resource is outside the phase-0 allowlist.'
        }
        if ($entry.kind -eq 'proxy' -and $entry.resource_id -eq 'ProxyEnable' -and
            (($null -ne $entry.original -and ($entry.original -isnot [int] -or $entry.original -notin @(0, 1))) -or
             ($entry.target -isnot [int] -or $entry.target -notin @(0, 1)))) {
            throw 'ProxyEnable values must be null or the integer 0/1.'
        }
        if ($entry.kind -eq 'proxy' -and $entry.resource_id -ne 'ProxyEnable' -and
            (($null -ne $entry.original -and $entry.original -isnot [string]) -or
             ($null -ne $entry.target -and $entry.target -isnot [string]))) {
            throw 'Proxy string values must be strings or null.'
        }
        if ($entry.kind -eq 'dns') {
            foreach ($list in @($entry.original, $entry.target)) {
                if ($null -ne $list -and ($list -isnot [array] -or
                    @($list | Where-Object { -not (Test-IPv4Address $_) }).Count -gt 0)) {
                    throw 'DNS snapshots must be IPv4 address arrays or null.'
                }
            }
        }
        if ($entry.kind -eq 'route') {
            $routeParts = $entry.resource_id -split '\|', 2
            $prefixParts = $routeParts[1] -split '/', 2
            $networkAddress = $null
            $prefix = 0
            if (-not (Test-IPv4Address $prefixParts[0]) -or
                -not [int]::TryParse($prefixParts[1], [ref]$prefix) -or $prefix -lt 1 -or $prefix -gt 32 -or
                -not (Test-IPv4Address $entry.target) -or
                ($null -ne $entry.original -and -not (Test-IPv4Address $entry.original))) {
                throw 'Route snapshot has an invalid IPv4 prefix or gateway.'
            }
            $addressBytes = ([Net.IPAddress]::Parse($prefixParts[0])).GetAddressBytes()
            for ($bit = $prefix; $bit -lt 32; $bit++) {
                $byteIndex = [int][math]::Floor($bit / 8)
                $addressBytes[$byteIndex] = $addressBytes[$byteIndex] -band (-bnot (1 -shl (7 - ($bit % 8))))
            }
            $networkAddress = ([Net.IPAddress]::new($addressBytes)).ToString()
        if ($networkAddress -cne $prefixParts[0] -or $prefix -lt 24) {
            throw 'Route prefix must be canonical and at least /24; default or broad routes are forbidden.'
        }
        }
        if ($entry.status -cne 'prepared') {
            throw 'Only a durable prepared intent is accepted by this offline journal schema.'
        }
    }
}

function Write-AtomicJson {
    param([Parameter(Mandatory = $true)][string] $Path, [Parameter(Mandatory = $true)] $Value)
    $fullPath = [IO.Path]::GetFullPath($Path)
    $parent = [IO.Path]::GetDirectoryName($fullPath)
    if (-not (Test-Path -LiteralPath $parent -PathType Container)) {
        throw 'Recovery state directory does not exist.'
    }
    $tempPath = Join-Path $parent ('.recovery-' + [guid]::NewGuid().ToString('N') + '.tmp')
    $backupPath = Join-Path $parent ('.recovery-' + [guid]::NewGuid().ToString('N') + '.bak')
    $bytes = [Text.UTF8Encoding]::new($false).GetBytes((ConvertTo-Json -InputObject $Value -Depth 32) + "`n")
    $stream = $null
    try {
        $stream = [IO.File]::Open($tempPath, [IO.FileMode]::CreateNew, [IO.FileAccess]::Write, [IO.FileShare]::None)
        $stream.Write($bytes, 0, $bytes.Length)
        $stream.Flush($true)
        $stream.Dispose()
        $stream = $null
        if ([IO.File]::Exists($fullPath)) {
            [IO.File]::Replace($tempPath, $fullPath, $backupPath, $true)
            if ([IO.File]::Exists($backupPath)) { [IO.File]::Delete($backupPath) }
        }
        else {
            [IO.File]::Move($tempPath, $fullPath)
        }
    }
    finally {
        if ($null -ne $stream) { $stream.Dispose() }
        if ([IO.File]::Exists($tempPath)) { [IO.File]::Delete($tempPath) }
    }
}

function Invoke-SelfTest {
    $cases = 0
    $decision = Resolve-RestoreDecision -Current 'temporary' -Original 'original' -Target 'temporary'
    if ($decision.status -ne 'restore' -or -not $decision.should_write) { throw 'target value was not selected for restore' }
    $cases++

    $decision = Resolve-RestoreDecision -Current 'external' -Original 'original' -Target 'temporary'
    if ($decision.status -ne 'conflict' -or $decision.should_write) { throw 'external value was not preserved as a conflict' }
    $cases++

    $decision = Resolve-RestoreDecision -Current 'original' -Original 'original' -Target 'temporary'
    if ($decision.status -ne 'restored' -or $decision.should_write) { throw 'already-restored value was not recognized' }
    $cases++

    $decision = Resolve-RestoreDecision -Current 'temporary' -Original 'original' -Target 'temporary' -WriteSucceeded:$false
    if ($decision.status -ne 'pending' -or $decision.should_write) { throw 'failed write was not retained as pending' }
    $cases++

    $decision = Resolve-RestoreDecision -Current $null -Original $null -Target 'temporary'
    if ($decision.status -ne 'restored' -or $decision.should_write) { throw 'unset original value was not preserved' }
    $cases++

    $scratch = Join-Path ([IO.Path]::GetTempPath()) ('p0-recovery-selftest-' + [guid]::NewGuid().ToString('N'))
    [IO.Directory]::CreateDirectory($scratch) | Out-Null
    try {
        $journalPath = Join-Path $scratch 'state.json'
        $journal = [pscustomobject]@{ schema_version = 1; entries = @() }
        Write-AtomicJson -Path $journalPath -Value $journal
        $first = Get-Content -LiteralPath $journalPath -Raw | ConvertFrom-Json
        Assert-ValidJournal $first
        if ($first.schema_version -ne 1 -or $first.entries.Count -ne 0) { throw 'atomic journal creation did not round-trip' }
        $cases++

        $journal.entries = @([pscustomobject]@{
            kind = 'proxy'; resource_id = 'ProxyEnable'; interface_index = 7;
            owner_pid = $PID; operation_id = 'self-test'; original = $null;
            target = 1; status = 'prepared'
        })
        Write-AtomicJson -Path $journalPath -Value $journal
        $second = Get-Content -LiteralPath $journalPath -Raw | ConvertFrom-Json
        Assert-ValidJournal $second
        if ($second.entries.Count -ne 1 -or $second.entries[0].status -ne 'prepared') {
            throw 'atomic journal update did not round-trip'
        }
        $cases++

        $held = [IO.File]::Open($journalPath, [IO.FileMode]::Open, [IO.FileAccess]::Read, [IO.FileShare]::None)
        $replaceFailed = $false
        try {
            $journal.entries[0].status = 'written'
            try { Write-AtomicJson -Path $journalPath -Value $journal }
            catch { $replaceFailed = $true }
        }
        finally { $held.Dispose() }
        if (-not $replaceFailed) { throw 'locked journal replacement unexpectedly succeeded' }
        $afterFailure = Get-Content -LiteralPath $journalPath -Raw | ConvertFrom-Json
        if ($afterFailure.entries[0].status -ne 'prepared') { throw 'failed update damaged the previous journal' }
        $cases++
        if (@(Get-ChildItem -LiteralPath $scratch -Force).Count -ne 1) { throw 'temporary journal file was left behind' }
    }
    finally {
        Remove-Item -LiteralPath $scratch -Recurse -Force -ErrorAction SilentlyContinue
    }

    [pscustomobject]@{ status = 'self_test_passed'; cases = $cases; network_touched = $false } |
        ConvertTo-Json -Compress
}

function Read-JsonFile {
    param([string] $Path, [Parameter(Mandatory = $true)][string] $Label)
    if ([string]::IsNullOrWhiteSpace($Path) -or -not (Test-Path -LiteralPath $Path -PathType Leaf)) {
        throw "$Label file is missing."
    }
    if ((Get-Item -LiteralPath $Path).Length -gt 1048576) { throw "$Label file is too large." }
    return (Get-Content -LiteralPath $Path -Raw | ConvertFrom-Json)
}

function Get-CanonicalRoutePrefix {
    param([AllowNull()] $Value)
    if ($Value -isnot [string]) { return $null }
    if ($Value -notmatch '\A([0-9]{1,3}(\.[0-9]{1,3}){3})/([0-9]{1,2})\z') { return $null }
    $addressText = $Matches[1]
    $prefix = [int]$Matches[3]
    if (-not (Test-IPv4Address $addressText)) { return $null }
    if ($prefix -lt 1 -or $prefix -gt 32) { return $null }
    $addressBytes = ([Net.IPAddress]::Parse($addressText)).GetAddressBytes()
    for ($bit = $prefix; $bit -lt 32; $bit++) {
        $byteIndex = [int][math]::Floor($bit / 8)
        $addressBytes[$byteIndex] = $addressBytes[$byteIndex] -band (-bnot (1 -shl (7 - ($bit % 8))))
    }
    $networkAddress = ([Net.IPAddress]::new($addressBytes)).ToString()
    if ($networkAddress -cne $addressText) { return $null }
    return [pscustomobject]@{ prefix = $prefix; network = $networkAddress; value = "$networkAddress/$prefix" }
}

function Assert-ValidAllowlist {
    param([Parameter(Mandatory = $true)] $Allowlist)
    $fields = @($Allowlist.PSObject.Properties.Name)
    $expected = @('schema_version', 'interface_index', 'interface_name', 'route_prefixes', 'probe')
    if (@($fields | Where-Object { $_ -notin $expected }).Count -gt 0 -or
        @($expected | Where-Object { $_ -notin $fields }).Count -gt 0 -or
        $Allowlist.schema_version -ne 1 -or
        $Allowlist.interface_index -isnot [int] -or $Allowlist.interface_index -le 0 -or
        $Allowlist.interface_name -isnot [string] -or [string]::IsNullOrWhiteSpace($Allowlist.interface_name)) {
        throw 'Invalid isolation allowlist.'
    }
    $prefixes = @($Allowlist.route_prefixes)
    if ($prefixes.Count -eq 0) { throw 'Allowlist must contain at least one route prefix.' }
    $prefixSet = [Collections.Generic.HashSet[string]]::new([StringComparer]::Ordinal)
    foreach ($candidate in $prefixes) {
        $parsed = Get-CanonicalRoutePrefix $candidate
        if ($null -eq $parsed -or $parsed.prefix -lt 24) {
            throw 'Allowlist route prefixes must be canonical IPv4 prefixes of at least /24.'
        }
        if (-not $prefixSet.Add($parsed.value)) { throw 'Allowlist contains duplicate route prefixes.' }
    }
    $probe = $Allowlist.probe
    if ($null -eq $probe) { throw 'Allowlist probe is missing.' }
    $probeFields = @($probe.PSObject.Properties.Name)
    if (@($probeFields | Where-Object { $_ -notin @('host', 'port', 'name') }).Count -gt 0 -or
        @(@('host', 'port', 'name') | Where-Object { $_ -notin $probeFields }).Count -gt 0 -or
        $probe.host -isnot [string] -or $probe.host -notmatch '\A[A-Za-z0-9][A-Za-z0-9.-]{0,252}\z' -or
        $probe.name -isnot [string] -or $probe.name -notmatch '\A[A-Za-z0-9][A-Za-z0-9.-]{0,252}\z' -or
        $probe.port -isnot [int] -or $probe.port -lt 1 -or $probe.port -gt 65535) {
        throw 'Invalid allowlist probe.'
    }
    return [pscustomobject]@{
        interface_index = [int]$Allowlist.interface_index
        interface_name = $Allowlist.interface_name
        route_prefixes = $prefixSet
        probe = $probe
    }
}

function Assert-ValidTargets {
    param([Parameter(Mandatory = $true)] $Targets, [Parameter(Mandatory = $true)] $Allowlist)
    $fields = @($Targets.PSObject.Properties.Name)
    if (@($fields | Where-Object { $_ -notin @('schema_version', 'interface_index', 'proxy', 'dns', 'route') }).Count -gt 0 -or
        $Targets.schema_version -ne 1 -or
        $Targets.interface_index -isnot [int] -or
        $Targets.interface_index -ne $Allowlist.interface_index) {
        throw 'Targets must address the allowlisted isolated interface.'
    }
    $hasIntent = $false
    if ($fields -contains 'proxy') {
        $hasIntent = $true
        $proxy = $Targets.proxy
        if ($null -eq $proxy -or $proxy -is [array]) { throw 'Proxy target must be an object.' }
        $proxyFields = @($proxy.PSObject.Properties.Name)
        if ($proxyFields.Count -eq 0 -or @($proxyFields | Where-Object { $_ -notin @('enable', 'server', 'pac_url') }).Count -gt 0) {
            throw 'Invalid proxy target.'
        }
        if ($proxyFields -contains 'enable' -and ($proxy.enable -isnot [int] -or $proxy.enable -notin @(0, 1))) {
            throw 'Proxy enable target must be 0 or 1.'
        }
        if ($proxyFields -contains 'server' -and $null -ne $proxy.server -and
            ($proxy.server -isnot [string] -or $proxy.server.Length -gt 512)) {
            throw 'Invalid proxy server target.'
        }
        if ($proxyFields -contains 'pac_url' -and $null -ne $proxy.pac_url -and
            ($proxy.pac_url -isnot [string] -or $proxy.pac_url.Length -gt 2048)) {
            throw 'Invalid proxy PAC target.'
        }
    }
    if ($fields -contains 'dns') {
        $hasIntent = $true
        $servers = @($Targets.dns)
        if ($servers.Count -eq 0 -or $servers.Count -gt 4 -or
            @($servers | Where-Object { -not (Test-IPv4Address $_) }).Count -gt 0) {
            throw 'DNS target must be 1-4 IPv4 addresses.'
        }
    }
    if ($fields -contains 'route') {
        $hasIntent = $true
        $route = $Targets.route
        if ($null -eq $route -or $route -is [array]) { throw 'Route target must be an object.' }
        $routeFields = @($route.PSObject.Properties.Name)
        if (@($routeFields | Where-Object { $_ -notin @('prefix', 'gateway') }).Count -gt 0 -or
            @(@('prefix', 'gateway') | Where-Object { $_ -notin $routeFields }).Count -gt 0) {
            throw 'Route target requires a prefix and a gateway.'
        }
        $parsed = Get-CanonicalRoutePrefix $route.prefix
        if ($null -eq $parsed -or $parsed.prefix -lt 24 -or -not $Allowlist.route_prefixes.Contains($parsed.value)) {
            throw 'Route target prefix is outside the allowlist.'
        }
        if (-not (Test-IPv4Address $route.gateway)) { throw 'Route target gateway must be an IPv4 address.' }
    }
    if (-not $hasIntent) { throw 'Targets file has no network intent.' }
    return $Targets
}

$script:ProxyKeyPath = 'Software\Microsoft\Windows\CurrentVersion\Internet Settings'

function Get-ProxyValue {
    param([Parameter(Mandatory = $true)][string] $Name)
    $key = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey($script:ProxyKeyPath, $false)
    if ($null -eq $key) { return $null }
    try {
        return $key.GetValue($Name, $null, [Microsoft.Win32.RegistryValueOptions]::DoNotExpandEnvironmentNames)
    }
    finally { $key.Dispose() }
}

function Set-ProxyValue {
    param([Parameter(Mandatory = $true)][string] $Name, [AllowNull()] $Value)
    $key = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey($script:ProxyKeyPath, $true)
    if ($null -eq $key) { throw 'Internet Settings registry key is unavailable.' }
    try {
        if ($null -eq $Value) { $key.DeleteValue($Name, $false); return }
        if ($Name -eq 'ProxyEnable') {
            $key.SetValue($Name, [int]$Value, [Microsoft.Win32.RegistryValueKind]::DWord)
        }
        else {
            $key.SetValue($Name, [string]$Value, [Microsoft.Win32.RegistryValueKind]::String)
        }
    }
    finally { $key.Dispose() }
}

function Get-DnsSnapshot {
    param([int] $InterfaceIndex)
    $item = Get-DnsClientServerAddress -InterfaceIndex $InterfaceIndex -AddressFamily IPv4 -ErrorAction Stop | Select-Object -First 1
    if ($null -eq $item) { return $null }
    $addresses = @($item.ServerAddresses | Where-Object { -not [string]::IsNullOrWhiteSpace($_) })
    if ($addresses.Count -eq 0) { return $null }
    return ,$addresses
}

function Set-DnsSnapshot {
    param([int] $InterfaceIndex, [AllowNull()] $Servers)
    if ($null -eq $Servers) {
        Set-DnsClientServerAddress -InterfaceIndex $InterfaceIndex -ResetServerAddresses -ErrorAction Stop
    }
    else {
        Set-DnsClientServerAddress -InterfaceIndex $InterfaceIndex -ServerAddresses @($Servers) -ErrorAction Stop
    }
}

function Get-RouteGateway {
    param([int] $InterfaceIndex, [Parameter(Mandatory = $true)][string] $DestinationPrefix)
    $routes = @(Get-NetRoute -InterfaceIndex $InterfaceIndex -DestinationPrefix $DestinationPrefix -ErrorAction SilentlyContinue)
    if ($routes.Count -eq 0) { return $null }
    $hops = @($routes | ForEach-Object { $_.NextHop } | Sort-Object -Unique)
    if ($hops.Count -ne 1) { throw 'Interface has an ambiguous route for the target prefix.' }
    return [string]$hops[0]
}

function Set-RouteGateway {
    param([int] $InterfaceIndex, [Parameter(Mandatory = $true)][string] $DestinationPrefix, [AllowNull()] $Gateway)
    $existing = @(Get-NetRoute -InterfaceIndex $InterfaceIndex -DestinationPrefix $DestinationPrefix -ErrorAction SilentlyContinue)
    foreach ($route in $existing) {
        Remove-NetRoute -InterfaceIndex $InterfaceIndex -DestinationPrefix $DestinationPrefix -NextHop $route.NextHop -Confirm:$false -ErrorAction Stop
    }
    if ($null -ne $Gateway) {
        New-NetRoute -InterfaceIndex $InterfaceIndex -DestinationPrefix $DestinationPrefix -NextHop ([string]$Gateway) -ErrorAction Stop | Out-Null
    }
}

function Read-JournalResource {
    param([Parameter(Mandatory = $true)] $Entry)
    switch ($Entry.kind) {
        'proxy' { return Get-ProxyValue ([string]$Entry.resource_id) }
        'dns' { return Get-DnsSnapshot ([int]$Entry.interface_index) }
        'route' {
            $prefix = ([string]$Entry.resource_id -split '\|', 2)[1]
            return Get-RouteGateway ([int]$Entry.interface_index) $prefix
        }
    }
    throw 'Unsupported journal resource kind.'
}

function Write-JournalResource {
    param([Parameter(Mandatory = $true)] $Entry, [AllowNull()] $Value)
    switch ($Entry.kind) {
        'proxy' { Set-ProxyValue ([string]$Entry.resource_id) $Value; return }
        'dns' { Set-DnsSnapshot ([int]$Entry.interface_index) $Value; return }
        'route' {
            $prefix = ([string]$Entry.resource_id -split '\|', 2)[1]
            Set-RouteGateway ([int]$Entry.interface_index) $prefix $Value
            return
        }
    }
    throw 'Unsupported journal resource kind.'
}

function Read-ProgressFile {
    param([Parameter(Mandatory = $true)][string] $Path)
    if (-not (Test-Path -LiteralPath $Path -PathType Leaf)) { return $null }
    return (Get-Content -LiteralPath $Path -Raw | ConvertFrom-Json)
}

function Save-ProgressFile {
    param([Parameter(Mandatory = $true)][string] $Path, [Parameter(Mandatory = $true)] $Progress)
    $Progress.updated_at = (Get-Date).ToUniversalTime().ToString('o')
    Write-AtomicJson -Path $Path -Value $Progress
}

function Enter-RecoveryLock {
    param([Parameter(Mandatory = $true)][string] $StatePath)
    $lockPath = $StatePath + '.lock'
    $deadline = (Get-Date).AddSeconds(10)
    while ((Get-Date) -lt $deadline) {
        try {
            return [IO.File]::Open($lockPath, [IO.FileMode]::OpenOrCreate, [IO.FileAccess]::ReadWrite, [IO.FileShare]::None)
        }
        catch {
            Start-Sleep -Milliseconds 200
        }
    }
    throw 'Recovery lock is held by another process.'
}

function Test-OwnerAlive {
    param($Progress)
    if ($null -eq $Progress -or $Progress.owner_pid -isnot [int] -or $Progress.owner_pid -le 0) { return $false }
    try { $process = Get-Process -Id $Progress.owner_pid -ErrorAction Stop } catch { return $false }
    try {
        return ($process.StartTime.ToUniversalTime().Ticks -eq [long]$Progress.owner_start_ticks)
    }
    catch { return $true }
}

function Invoke-ConnectivityChecks {
    param([Parameter(Mandatory = $true)] $Allowlist, [Parameter(Mandatory = $true)] $Journal)
    $results = New-Object Collections.Generic.List[object]
    $client = $null
    $tcpOk = $false
    $tcpDetail = ''
    try {
        $client = [Net.Sockets.TcpClient]::new()
        $task = $client.ConnectAsync([string]$Allowlist.probe.host, [int]$Allowlist.probe.port)
        if ($task.Wait(2000) -and $client.Connected) { $tcpOk = $true }
        else { $tcpDetail = 'connect timed out' }
    }
    catch { $tcpDetail = $_.Exception.Message }
    finally { if ($null -ne $client) { $client.Dispose() } }
    $results.Add([pscustomobject]@{ name = 'direct_tcp'; ok = $tcpOk; detail = $tcpDetail })

    $routeOk = $true
    $routeDetail = ''
    foreach ($entry in @($Journal.entries | Where-Object { $_.kind -eq 'route' })) {
        try {
            $prefix = ([string]$entry.resource_id -split '\|', 2)[1]
            $current = Get-RouteGateway ([int]$entry.interface_index) $prefix
            if (-not (Test-SameValue $current $entry.original)) {
                $routeOk = $false
                $routeDetail = "route $prefix was not restored"
            }
        }
        catch { $routeOk = $false; $routeDetail = $_.Exception.Message }
    }
    $results.Add([pscustomobject]@{ name = 'route_removed'; ok = $routeOk; detail = $routeDetail })

    $dnsOk = $false
    $dnsDetail = ''
    try {
        $answer = Resolve-DnsName -Name ([string]$Allowlist.probe.name) -Type A -DnsOnly -ErrorAction Stop
        $dnsOk = @($answer | Where-Object { $_.IPAddress }).Count -gt 0
        if (-not $dnsOk) { $dnsDetail = 'no A record returned' }
    }
    catch { $dnsDetail = $_.Exception.Message }
    $results.Add([pscustomobject]@{ name = 'dns_resolution'; ok = $dnsOk; detail = $dnsDetail })
    return ,$results
}

function Invoke-LiveApply {
    param(
        [Parameter(Mandatory = $true)][string] $StatePath,
        [Parameter(Mandatory = $true)][string] $TargetsPath,
        [Parameter(Mandatory = $true)][string] $AllowlistPath,
        [Parameter(Mandatory = $true)][string] $OperationId,
        [int] $HoldSeconds = 0
    )
    if ($OperationId -notmatch '\A[A-Za-z0-9][A-Za-z0-9_-]{0,63}\z') { throw 'Operation id is invalid.' }
    if ($HoldSeconds -lt 0 -or $HoldSeconds -gt 3600) { throw 'Hold seconds is out of range.' }
    if ($StopAfter -notin @('', 'journal', 'write')) { throw 'Stop point is invalid.' }
    $allowlist = Assert-ValidAllowlist (Read-JsonFile -Path $AllowlistPath -Label 'Isolation allowlist')
    $targets = Assert-ValidTargets (Read-JsonFile -Path $TargetsPath -Label 'Targets') $allowlist
    $adapter = Get-NetAdapter -InterfaceIndex $allowlist.interface_index -ErrorAction Stop
    if ($adapter.Name -cne $allowlist.interface_name) { throw 'Allowlist interface name does not match the adapter.' }
    if (Test-Path -LiteralPath $StatePath) { throw 'Recovery state already exists; use a fresh state path per run.' }

    $lock = Enter-RecoveryLock $StatePath
    try {
        $entries = New-Object Collections.Generic.List[object]
        $baseId = $OperationId
        if ($baseId.Length -gt 48) { $baseId = $baseId.Substring(0, 48) }

        if ($targets.PSObject.Properties.Name -contains 'proxy') {
            $proxy = $targets.proxy
            $specs = @(
                [pscustomobject]@{ Registry = 'ProxyEnable'; Field = 'enable'; Tag = 'proxy-enable' },
                [pscustomobject]@{ Registry = 'ProxyServer'; Field = 'server'; Tag = 'proxy-server' },
                [pscustomobject]@{ Registry = 'AutoConfigURL'; Field = 'pac_url'; Tag = 'proxy-pac' }
            )
            foreach ($spec in $specs) {
                if ($proxy.PSObject.Properties.Name -notcontains $spec.Field) { continue }
                $original = Get-ProxyValue $spec.Registry
                $wanted = $proxy.($spec.Field)
                if ($spec.Registry -eq 'ProxyEnable') { $wanted = [int]$wanted }
                elseif ($null -ne $wanted) { $wanted = [string]$wanted }
                if (Test-SameValue $original $wanted) { continue }
                $entries.Add([pscustomobject]@{
                    kind = 'proxy'; resource_id = $spec.Registry; original = $original; target = $wanted
                    status = 'prepared'; interface_index = [int]$allowlist.interface_index
                    owner_pid = $PID; operation_id = "$baseId-$($spec.Tag)"
                })
            }
        }

        if ($targets.PSObject.Properties.Name -contains 'dns') {
            $original = Get-DnsSnapshot ([int]$allowlist.interface_index)
            $wanted = @($targets.dns)
            if (-not (Test-SameValue $original $wanted)) {
                $entries.Add([pscustomobject]@{
                    kind = 'dns'; resource_id = "if:$($allowlist.interface_index)"; original = $original
                    target = $wanted; status = 'prepared'; interface_index = [int]$allowlist.interface_index
                    owner_pid = $PID; operation_id = "$baseId-dns"
                })
            }
        }

        if ($targets.PSObject.Properties.Name -contains 'route') {
            $prefix = (Get-CanonicalRoutePrefix $targets.route.prefix).value
            $original = Get-RouteGateway ([int]$allowlist.interface_index) $prefix
            $wanted = [string]$targets.route.gateway
            if (-not (Test-SameValue $original $wanted)) {
                $entries.Add([pscustomobject]@{
                    kind = 'route'; resource_id = "if:$($allowlist.interface_index)|$prefix"; original = $original
                    target = $wanted; status = 'prepared'; interface_index = [int]$allowlist.interface_index
                    owner_pid = $PID; operation_id = "$baseId-route"
                })
            }
        }

        $journal = [pscustomobject]@{ schema_version = 1; entries = $entries.ToArray() }
        Assert-ValidJournal $journal

        $progressPath = $StatePath + '.progress.json'
        $startTicks = [long]((Get-Process -Id $PID).StartTime.ToUniversalTime().Ticks)
        $progress = [pscustomobject]@{
            schema_version = 1
            operation_id = $OperationId
            owner_pid = $PID
            owner_start_ticks = $startTicks
            status = 'active'
            started_at = (Get-Date).ToUniversalTime().ToString('o')
            updated_at = ''
            entries = @($entries.ToArray() | ForEach-Object {
                [pscustomobject]@{ kind = $_.kind; resource_id = $_.resource_id; phase = 'prepared'; detail = ''; observed = $null }
            })
            checks = @()
        }

        Write-AtomicJson -Path $StatePath -Value $journal
        Save-ProgressFile -Path $progressPath -Progress $progress

        if ($StopAfter -eq 'journal') {
            # Experiment stop point: intent is durable, no system write happened.
            if ($HoldSeconds -gt 0) { Start-Sleep -Seconds $HoldSeconds }
            return [pscustomobject]@{ exit_code = 0; status = 'stopped_before_write'; entries = $progress.entries }
        }

        if ($StopAfter -eq 'write') {
            # Experiment stop point: write every target, deliberately skip the
            # readback confirmation, then hold so the caller can kill the owner.
            $writeFailed = $false
            $writeFailure = ''
            for ($windex = 0; $windex -lt $entries.Count; $windex++) {
                $wentry = $entries[$windex]
                if ($writeFailed) {
                    $progress.entries[$windex].phase = 'pending'
                    $progress.entries[$windex].detail = 'not attempted after an earlier failure'
                    Save-ProgressFile -Path $progressPath -Progress $progress
                    continue
                }
                try {
                    Write-JournalResource -Entry $wentry -Value $wentry.target
                    $progress.entries[$windex].phase = 'written'
                }
                catch {
                    $writeFailed = $true
                    $writeFailure = $_.Exception.Message
                    $progress.entries[$windex].phase = 'pending'
                }
                $progress.entries[$windex].detail = $writeFailure
                Save-ProgressFile -Path $progressPath -Progress $progress
            }
            $progress.status = if ($writeFailed) { 'pending' } else { 'active' }
            Save-ProgressFile -Path $progressPath -Progress $progress
            if ($writeFailed) {
                return [pscustomobject]@{ exit_code = 6; status = 'pending'; message = $writeFailure; entries = $progress.entries }
            }
            if ($HoldSeconds -gt 0) { Start-Sleep -Seconds $HoldSeconds }
            return [pscustomobject]@{ exit_code = 0; status = 'stopped_after_write'; entries = $progress.entries }
        }

        $failed = $false
        $failure = ''
        for ($index = 0; $index -lt $entries.Count; $index++) {
            $entry = $entries[$index]
            if ($failed) {
                $progress.entries[$index].phase = 'pending'
                $progress.entries[$index].detail = 'not attempted after an earlier failure'
                Save-ProgressFile -Path $progressPath -Progress $progress
                continue
            }
            $phase = 'pending'
            try {
                Write-JournalResource -Entry $entry -Value $entry.target
                $observed = Read-JournalResource -Entry $entry
                $progress.entries[$index].observed = $observed
                if (Test-SameValue $observed $entry.target) {
                    $phase = 'verified'
                }
                else {
                    $failed = $true
                    $failure = "readback mismatch for $($entry.kind):$($entry.resource_id)"
                }
            }
            catch {
                $failed = $true
                $failure = $_.Exception.Message
            }
            $progress.entries[$index].phase = $phase
            $progress.entries[$index].detail = $failure
            Save-ProgressFile -Path $progressPath -Progress $progress
        }

        if ($failed) {
            $progress.status = 'pending'
            Save-ProgressFile -Path $progressPath -Progress $progress
            return [pscustomobject]@{ exit_code = 6; status = 'pending'; message = $failure; entries = $progress.entries }
        }

        $progress.status = 'active'
        Save-ProgressFile -Path $progressPath -Progress $progress
        if ($HoldSeconds -gt 0) { Start-Sleep -Seconds $HoldSeconds }
        return [pscustomobject]@{ exit_code = 0; status = 'verified'; entries = $progress.entries }
    }
    finally { $lock.Dispose() }
}

function Invoke-LiveRecovery {
    param([Parameter(Mandatory = $true)][string] $StatePath, [Parameter(Mandatory = $true)][string] $AllowlistPath)
    $allowlist = Assert-ValidAllowlist (Read-JsonFile -Path $AllowlistPath -Label 'Isolation allowlist')
    if (-not (Test-Path -LiteralPath $StatePath -PathType Leaf)) { throw 'Recovery journal is missing.' }
    $journal = Get-Content -LiteralPath $StatePath -Raw | ConvertFrom-Json
    Assert-ValidJournal $journal
    try { $lock = Enter-RecoveryLock $StatePath }
    catch { return [pscustomobject]@{ exit_code = 4; status = 'busy'; message = 'Recovery lock is held by another process.' } }
    try {
        $progressPath = $StatePath + '.progress.json'
        $progress = Read-ProgressFile -Path $progressPath
        if ($null -ne $progress -and $progress.status -eq 'active' -and (Test-OwnerAlive $progress)) {
            return [pscustomobject]@{
                exit_code = 4; status = 'owner_active'
                message = "Owner process $($progress.owner_pid) is still alive; refuse to restore."
            }
        }
        if ($null -eq $progress) {
            $progress = [pscustomobject]@{
                schema_version = 1; operation_id = 'unknown'; owner_pid = 0; owner_start_ticks = 0
                status = 'recovering'; started_at = ''; updated_at = ''
                entries = @(); checks = @()
            }
        }
        $progress.status = 'recovering'
        $phaseByKey = @{}
        foreach ($item in @($progress.entries)) { $phaseByKey["$($item.kind):$($item.resource_id)"] = $item }

        $results = New-Object Collections.Generic.List[object]
        $unresolved = $false
        foreach ($entry in @($journal.entries)) {
            $key = "$($entry.kind):$($entry.resource_id)"
            $phase = $phaseByKey[$key]
            if ($null -eq $phase) {
                $phase = [pscustomobject]@{ kind = $entry.kind; resource_id = $entry.resource_id; phase = 'prepared'; detail = ''; observed = $null }
                $phaseByKey[$key] = $phase
            }
            $status = 'pending'
            $detail = ''
            $current = $null
            try {
                $current = Read-JournalResource -Entry $entry
                $phase.observed = $current
                if (Test-SameValue $current $entry.original) {
                    $status = 'restored'
                }
                elseif (Test-SameValue $current $entry.target) {
                    Write-JournalResource -Entry $entry -Value $entry.original
                    $observed = Read-JournalResource -Entry $entry
                    if (Test-SameValue $observed $entry.original) { $status = 'restored' }
                    else { $status = 'pending'; $detail = 'restore readback did not match the recorded original' }
                }
                else {
                    $status = 'conflict'
                    $detail = 'external value differs from both recorded states'
                }
            }
            catch {
                $status = 'pending'
                $detail = $_.Exception.Message
            }
            if ($status -ne 'restored') { $unresolved = $true }
            $phase.phase = $status
            $phase.detail = $detail
            $results.Add([pscustomobject]@{ kind = $entry.kind; resource_id = $entry.resource_id; status = $status; detail = $detail })
        }

        $progress.entries = @($phaseByKey.Values)
        $checks = Invoke-ConnectivityChecks -Allowlist $allowlist -Journal $journal
        $progress.checks = @($checks)
        $progress.status = if ($unresolved) { 'incomplete' } else { 'complete' }
        Save-ProgressFile -Path $progressPath -Progress $progress
        $exitCode = 0
        if ($unresolved) { $exitCode = 7 }
        return [pscustomobject]@{
            exit_code = $exitCode
            status = $progress.status
            entries = $results
            checks = $checks
        }
    }
    finally { $lock.Dispose() }
}

function Invoke-Watchdog {
    param([Parameter(Mandatory = $true)][string] $StatePath, [Parameter(Mandatory = $true)][string] $AllowlistPath, [int] $TimeoutSeconds = 120)
    $deadline = (Get-Date).AddSeconds([math]::Max(5, $TimeoutSeconds))
    $progressPath = $StatePath + '.progress.json'
    while ((Get-Date) -lt $deadline) {
        if (-not (Test-Path -LiteralPath $StatePath -PathType Leaf)) {
            Start-Sleep -Seconds 1
            continue
        }
        $progress = Read-ProgressFile -Path $progressPath
        if ($null -ne $progress -and $progress.status -in @('complete', 'incomplete')) {
            return [pscustomobject]@{ exit_code = 0; status = 'already_finished' }
        }
        if ($null -ne $progress -and (Test-OwnerAlive $progress)) {
            Start-Sleep -Seconds 2
            continue
        }
        if ($null -eq $progress) { Start-Sleep -Seconds 2 }
        $result = Invoke-LiveRecovery -StatePath $StatePath -AllowlistPath $AllowlistPath
        if ($result.status -eq 'busy') { Start-Sleep -Seconds 2; continue }
        return $result
    }
    return [pscustomobject]@{ exit_code = 4; status = 'timeout'; message = 'Watchdog deadline expired before recovery completed.' }
}

function Install-LogonRecovery {
    param([Parameter(Mandatory = $true)][string] $StatePath, [Parameter(Mandatory = $true)][string] $AllowlistPath)
    $scriptPath = $PSCommandPath
    $stableScript = Join-Path (Split-Path -Parent $StatePath) 'recovery.ps1'
    Copy-Item -LiteralPath $scriptPath -Destination $stableScript -Force
    $arguments = '-NoProfile -NonInteractive -ExecutionPolicy Bypass -WindowStyle Hidden -File "{0}" -Action watchdog -StatePath "{1}" -AllowlistPath "{2}" -TimeoutSeconds 86400' -f $stableScript, $StatePath, $AllowlistPath
    $taskAction = New-ScheduledTaskAction -Execute 'powershell.exe' -Argument $arguments
    $trigger = New-ScheduledTaskTrigger -AtLogOn -User $env:USERNAME
    $settings = New-ScheduledTaskSettingsSet -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries -ExecutionTimeLimit ([TimeSpan]::Zero)
    Register-ScheduledTask -TaskName 'ClashoP0Recovery' -Action $taskAction -Trigger $trigger -Settings $settings -Force | Out-Null
    return [pscustomobject]@{ status = 'installed'; task = 'ClashoP0Recovery' }
}

switch ($Action) {
    'self-test' {
        Invoke-SelfTest
        exit 0
    }
    'inspect' {
        if ([string]::IsNullOrWhiteSpace($StatePath) -or -not (Test-Path -LiteralPath $StatePath -PathType Leaf)) {
            [Console]::Error.WriteLine('Recovery journal is missing.')
            exit 2
        }
        $journal = Get-Content -LiteralPath $StatePath -Raw | ConvertFrom-Json
        Assert-ValidJournal $journal
        $journal | ConvertTo-Json -Depth 32
        exit 0
    }
    'recover' {
        if ([string]::IsNullOrWhiteSpace($StatePath) -or [string]::IsNullOrWhiteSpace($AllowlistPath)) {
            [Console]::Error.WriteLine('Live recovery is disabled without a state path and an isolated adapter allowlist.')
            exit 3
        }
        try { $result = Invoke-LiveRecovery -StatePath $StatePath -AllowlistPath $AllowlistPath }
        catch {
            [Console]::Error.WriteLine($_.Exception.Message)
            exit 5
        }
        $result | ConvertTo-Json -Depth 8 -Compress
        exit $result.exit_code
    }
    'apply' {
        if ([string]::IsNullOrWhiteSpace($StatePath) -or [string]::IsNullOrWhiteSpace($TargetsPath) -or
            [string]::IsNullOrWhiteSpace($AllowlistPath) -or [string]::IsNullOrWhiteSpace($OperationId)) {
            [Console]::Error.WriteLine('Live apply is disabled without state, targets, allowlist and operation id.')
            exit 3
        }
        try { $result = Invoke-LiveApply -StatePath $StatePath -TargetsPath $TargetsPath -AllowlistPath $AllowlistPath -OperationId $OperationId -HoldSeconds $HoldSeconds -StopAfter $StopAfter }
        catch {
            [Console]::Error.WriteLine($_.Exception.Message)
            exit 5
        }
        $result | ConvertTo-Json -Depth 8 -Compress
        exit $result.exit_code
    }
    'watchdog' {
        if ([string]::IsNullOrWhiteSpace($StatePath) -or [string]::IsNullOrWhiteSpace($AllowlistPath)) {
            [Console]::Error.WriteLine('Live watchdog is disabled without a state path and an isolated adapter allowlist.')
            exit 3
        }
        try { $result = Invoke-Watchdog -StatePath $StatePath -AllowlistPath $AllowlistPath -TimeoutSeconds $TimeoutSeconds }
        catch {
            [Console]::Error.WriteLine($_.Exception.Message)
            exit 5
        }
        $result | ConvertTo-Json -Depth 8 -Compress
        exit $result.exit_code
    }
    'install-logon' {
        if ([string]::IsNullOrWhiteSpace($StatePath) -or [string]::IsNullOrWhiteSpace($AllowlistPath)) {
            [Console]::Error.WriteLine('Logon recovery installation is disabled without a state path and an isolated adapter allowlist.')
            exit 3
        }
        try { $result = Install-LogonRecovery -StatePath $StatePath -AllowlistPath $AllowlistPath }
        catch {
            [Console]::Error.WriteLine($_.Exception.Message)
            exit 5
        }
        $result | ConvertTo-Json -Compress
        exit 0
    }
}
