[CmdletBinding()]
param(
    [ValidateSet('self-test', 'loopback-test', 'run', 'watchdog', 'client')]
    [string] $Action = 'self-test',
    [switch] $EnableLive,
    [switch] $ConfirmDisposableProfile,
    [string] $Url,
    [int] $ExpectedProxyPort = 0,
    [string] $StatePath,
    [int] $OwnerPid = 0,
    [int] $TimeoutSeconds = 45
)

# Local P0-4 WinINet proxy probe. Default self-test is registry and network free.
$ErrorActionPreference = 'Stop'
$script:SettingsPath = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Internet Settings'
$script:Names = @('ProxyEnable', 'ProxyServer', 'ProxyOverride', 'AutoConfigURL', 'AutoDetect')

function Test-SameValue([AllowNull()] $Left, [AllowNull()] $Right) {
    return (ConvertTo-Json -InputObject $Left -Compress -Depth 12) -ceq (ConvertTo-Json -InputObject $Right -Compress -Depth 12)
}
function Resolve-RestoreDecision([AllowNull()] $Current, $Original, $Target) {
    if (Test-SameValue $Current $Original) { return 'already_original' }
    if (Test-SameValue $Current $Target) { return 'restore' }
    return 'conflict'
}
function ConvertTo-RedactedEvidence([string] $Text) {
    $Text = $Text -replace '(?i)(https?://)[^/@\s]+:[^/@\s]+@', '$1[redacted]@'
    $Text = $Text -replace '(?i)(ProxyServer|ProxyOverride|AutoConfigURL)\s*[=:]\s*[^\s,;]+', '$1=[redacted]'
    return $Text -replace '(?i)(\b(token|key|password|secret)=)[^&\s]+', '$1[redacted]'
}
function Assert-LoopbackUrl([string] $Text) {
    $uri = $null
    if (-not [Uri]::TryCreate($Text, [UriKind]::Absolute, [ref]$uri) -or $uri.Scheme -cne 'http' -or
        $uri.Host -cne '127.0.0.1' -or $uri.UserInfo -or $uri.Query -or $uri.Fragment) {
        throw 'Only plain HTTP URLs on 127.0.0.1 are accepted.'
    }
    return $uri
}
function Get-RegistrySnapshot([string] $Name) {
    $key = Get-Item -LiteralPath $script:SettingsPath
    if (@($key.GetValueNames()) -cnotcontains $Name) { return [pscustomobject]@{ exists=$false; kind=$null; value=$null } }
    return [pscustomobject]@{ exists=$true; kind=$key.GetValueKind($Name).ToString(); value=$key.GetValue($Name, $null, [Microsoft.Win32.RegistryValueOptions]::DoNotExpandEnvironmentNames) }
}
function Set-RegistrySnapshot([string] $Name, $Snapshot) {
    if (-not $Snapshot.exists) { Remove-ItemProperty -LiteralPath $script:SettingsPath -Name $Name -ErrorAction SilentlyContinue; return }
    $kind = [Microsoft.Win32.RegistryValueKind][Enum]::Parse([Microsoft.Win32.RegistryValueKind], [string]$Snapshot.kind)
    $value = $Snapshot.value
    if ($kind -eq [Microsoft.Win32.RegistryValueKind]::DWord) { $value = [int]$value }
    elseif ($kind -eq [Microsoft.Win32.RegistryValueKind]::QWord) { $value = [long]$value }
    elseif ($kind -in @([Microsoft.Win32.RegistryValueKind]::String, [Microsoft.Win32.RegistryValueKind]::ExpandString)) { $value = [string]$value }
    elseif ($kind -eq [Microsoft.Win32.RegistryValueKind]::MultiString) { $value = [string[]]$value }
    elseif ($kind -eq [Microsoft.Win32.RegistryValueKind]::Binary) { $value = [byte[]]$value }
    # Get-Item returns a read-only provider key in Windows PowerShell 5.1, so `.SetValue` on it throws
    # "cannot write to the registry key". Open the subkey explicitly with write access instead.
    $subKey = $script:SettingsPath -replace '^HKCU:\\', ''
    $key = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey($subKey, $true)
    if ($null -eq $key) { throw "Cannot open HKCU:\\$subKey for writing." }
    try { $key.SetValue($Name, $value, $kind) } finally { $key.Dispose() }
}
function Notify-WinInet {
    [void][WinInetNotify]::InternetSetOption([IntPtr]::Zero, 39, [IntPtr]::Zero, 0)
    [void][WinInetNotify]::InternetSetOption([IntPtr]::Zero, 37, [IntPtr]::Zero, 0)
}
function Initialize-WinInet {
    if ('WinInetNotify' -as [type]) { return }
    Add-Type -TypeDefinition 'using System; using System.Runtime.InteropServices; public static class WinInetNotify { [DllImport("wininet.dll")] public static extern bool InternetSetOption(IntPtr hInternet, int dwOption, IntPtr lpBuffer, int dwBufferLength); }'
}
function Get-StateValue($Object, [string] $Name) {
    if ($Object -is [Collections.IDictionary]) { return $Object[$Name] }
    return $Object.PSObject.Properties[$Name].Value
}
function Assert-ExactProperties($Object, [string[]] $Expected, [string] $Description) {
    if ($null -eq $Object) { throw "Invalid watchdog state: missing $Description." }
    if ($Object -is [Collections.IDictionary]) {
        $actual = @($Object.Keys | ForEach-Object { [string]$_ })
    } else {
        $actual = @($Object.PSObject.Properties | ForEach-Object { $_.Name })
    }
    $difference = @(Compare-Object ($actual | Sort-Object -CaseSensitive) ($Expected | Sort-Object -CaseSensitive) -CaseSensitive)
    if ($difference.Count -gt 0) { throw "Invalid watchdog state: unexpected $Description fields." }
}
function Assert-StateSnapshot($Snapshot, [string] $Name) {
    Assert-ExactProperties $Snapshot @('exists','kind','value') "$Name snapshot"
    if ($Snapshot.exists -isnot [bool]) { throw "Invalid watchdog state: $Name exists must be boolean." }
    if (-not $Snapshot.exists) {
        if ($null -ne $Snapshot.kind -or $null -ne $Snapshot.value) { throw "Invalid watchdog state: absent $Name must have null kind and value." }
        return
    }
    $expectedKind = if ($Name -in @('ProxyEnable','AutoDetect')) { 'DWord' } else { 'String' }
    if ($Snapshot.kind -isnot [string] -or $Snapshot.kind -cne $expectedKind) { throw "Invalid watchdog state: unsupported registry type for $Name." }
    if ($expectedKind -eq 'DWord') {
        $number = 0L
        if ($Snapshot.value -is [bool] -or -not [long]::TryParse([string]$Snapshot.value, [ref]$number) -or $number -notin @(0,1)) {
            throw "Invalid watchdog state: invalid DWORD value for $Name."
        }
    } elseif ($Snapshot.value -isnot [string]) {
        throw "Invalid watchdog state: $Name must be a string."
    }
}
function Assert-WatchdogState($State) {
    Assert-ExactProperties $State @('schema','original','target') 'root'
    if (($State.schema -isnot [int] -and $State.schema -isnot [long]) -or $State.schema -ne 1) { throw 'Invalid watchdog state: unsupported schema.' }
    Assert-ExactProperties $State.original $script:Names 'original registry map'
    Assert-ExactProperties $State.target $script:Names 'target registry map'
    foreach ($name in $script:Names) { Assert-StateSnapshot (Get-StateValue $State.original $name) $name }

    $expectedKinds = @{ ProxyEnable='DWord'; ProxyServer='String'; ProxyOverride='String'; AutoConfigURL='String'; AutoDetect='DWord' }
    foreach ($name in $script:Names) {
        $target = Get-StateValue $State.target $name
        Assert-StateSnapshot $target $name
        if (-not $target.exists -or $target.kind -cne $expectedKinds[$name]) { throw "Invalid watchdog state: unsupported probe target for $name." }
    }
    $proxyPort = 0
    $proxyServer = (Get-StateValue $State.target 'ProxyServer').value
    if ((Get-StateValue $State.target 'ProxyEnable').value -ne 1 -or
        $proxyServer -cnotmatch '^http=127\.0\.0\.1:(?<port>[1-9][0-9]{0,4});https=127\.0\.0\.1:\k<port>$' -or
        -not [int]::TryParse($Matches.port, [ref]$proxyPort) -or $proxyPort -gt 65535 -or
        (Get-StateValue $State.target 'ProxyOverride').value -cne '' -or
        (Get-StateValue $State.target 'AutoConfigURL').value -cne '' -or
        (Get-StateValue $State.target 'AutoDetect').value -ne 0) {
        throw 'Invalid watchdog state: probe target must be the exact loopback-only WinINet configuration.'
    }
}
function Restore-State($State) {
    Assert-WatchdogState $State
    $conflicts = [Collections.Generic.List[string]]::new()
    $restored = 0
    foreach ($name in $script:Names) {
        $current = Get-RegistrySnapshot $name
        $saved = Get-StateValue $State.original $name
        $target = Get-StateValue $State.target $name
        $decision = Resolve-RestoreDecision $current $saved $target
        if ($decision -eq 'already_original') { continue }
        if ($decision -eq 'conflict') { $conflicts.Add($name); continue }
        try {
            Set-RegistrySnapshot $name $saved
            if (-not (Test-SameValue (Get-RegistrySnapshot $name) $saved)) { throw 'Restore readback failed.' }
            $restored++
        }
        catch { $conflicts.Add($name) }
    }
    # Only refresh WinINet when something was actually restored. The watchdog runs this function a
    # second time after the run process exits; notifying again would make WinINet write its cached
    # target values back over the already-restored ones.
    if ($restored -gt 0) {
        Notify-WinInet
        # Refreshing WinINet makes it write its cached configuration back into HKCU, which can undo
        # part of the restore (observed: ProxyEnable/ProxyServer reappear right after the refresh).
        # Re-verify after the refresh and re-apply anything that came back; this pass is not followed
        # by another refresh, so the restored values stay in place.
        foreach ($name in $script:Names) {
            if ($conflicts -contains $name) { continue }
            $saved = Get-StateValue $State.original $name
            if (Test-SameValue (Get-RegistrySnapshot $name) $saved) { continue }
            try {
                Set-RegistrySnapshot $name $saved
                if (-not (Test-SameValue (Get-RegistrySnapshot $name) $saved)) { $conflicts.Add($name) }
            }
            catch { $conflicts.Add($name) }
        }
    }
    if ($conflicts.Count -gt 0) { throw ('Restore conflict or failure for values: ' + ($conflicts -join ', ') + '; external values were preserved where detected.') }
}
function Test-ProcessAlive([int] $Id) {
    try { $null = Get-Process -Id $Id -ErrorAction Stop; return $true } catch { return $false }
}
function Invoke-Watchdog {
    if ([string]::IsNullOrWhiteSpace($StatePath) -or !(Test-Path -LiteralPath $StatePath -PathType Leaf)) { exit 3 }
    $state = Get-Content -LiteralPath $StatePath -Raw | ConvertFrom-Json
    Assert-WatchdogState $state
    Initialize-WinInet
    $deadline = (Get-Date).AddSeconds([math]::Max(10, $TimeoutSeconds))
    while ((Get-Date) -lt $deadline -and (Test-ProcessAlive $OwnerPid)) { Start-Sleep -Seconds 1 }
    try {
        Restore-State $state
        Remove-Item -LiteralPath $StatePath -Force -ErrorAction SilentlyContinue
        exit 0
    } catch { [Console]::Error.WriteLine((ConvertTo-RedactedEvidence $_.Exception.Message)); exit 4 }
}
function Get-FreePort {
    $listener = [Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback, 0); $listener.Start()
    try { return ([Net.IPEndPoint]$listener.LocalEndpoint).Port } finally { $listener.Stop() }
}
function Initialize-LocalProxyHost {
    if ('LocalProxyProbeHost' -as [type]) { return }
    $source = @'
using System;
using System.IO;
using System.Net;
using System.Net.Sockets;
using System.Text;
using System.Threading;
public static class LocalProxyProbeHost {
    static TcpListener proxy, origin;
    static Thread proxyThread, originThread;
    static Exception failure;
    static int proxyHits, originHits;
    static string nonce, path;
    static int originPort;
    public static void Start(int proxyPort, int targetPort, string token) {
        nonce = token; path = "/probe/" + token; originPort = targetPort;
        proxyHits = 0; originHits = 0; failure = null;
        origin = new TcpListener(IPAddress.Loopback, targetPort);
        proxy = new TcpListener(IPAddress.Loopback, proxyPort);
        origin.Start(); proxy.Start();
        originThread = new Thread(ServeOrigin); originThread.IsBackground = true; originThread.Start();
        proxyThread = new Thread(ServeProxy); proxyThread.IsBackground = true; proxyThread.Start();
    }
    static void ServeOrigin() {
        try {
            using (TcpClient client = origin.AcceptTcpClient())
            using (NetworkStream stream = client.GetStream()) {
                StreamReader reader = new StreamReader(stream, Encoding.ASCII, false, 4096, true);
                string line = reader.ReadLine();
                while (!String.IsNullOrEmpty(reader.ReadLine())) { }
                if (line != "GET " + path + " HTTP/1.1") throw new InvalidOperationException("Origin received an unexpected path.");
                byte[] body = Encoding.UTF8.GetBytes(nonce);
                byte[] headers = Encoding.ASCII.GetBytes("HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: " + body.Length + "\r\nConnection: close\r\n\r\n");
                stream.Write(headers, 0, headers.Length); stream.Write(body, 0, body.Length); originHits++;
            }
        } catch (Exception e) { failure = e; }
    }
    static void ServeProxy() {
        try {
            using (TcpClient client = proxy.AcceptTcpClient())
            using (NetworkStream downstream = client.GetStream()) {
                StreamReader reader = new StreamReader(downstream, Encoding.ASCII, false, 4096, true);
                string line = reader.ReadLine(); string expected = "GET http://probe.invalid:" + originPort + path + " HTTP/1.1";
                string host = null; string header;
                while (!String.IsNullOrEmpty(header = reader.ReadLine())) if (header.StartsWith("Host:", StringComparison.OrdinalIgnoreCase)) host = header.Substring(5).Trim();
                if (line != expected || host != "probe.invalid:" + originPort) throw new InvalidOperationException("Proxy received an unexpected target.");
                using (TcpClient upstream = new TcpClient(AddressFamily.InterNetwork)) {
                    upstream.Connect(IPAddress.Loopback, originPort);
                    using (NetworkStream up = upstream.GetStream()) {
                        byte[] request = Encoding.ASCII.GetBytes("GET " + path + " HTTP/1.1\r\nHost: 127.0.0.1:" + originPort + "\r\nConnection: close\r\n\r\n");
                        up.Write(request, 0, request.Length); up.CopyTo(downstream); proxyHits++;
                    }
                }
            }
        } catch (Exception e) { failure = e; }
    }
    public static string Finish(int timeoutMilliseconds) {
        bool p = proxyThread.Join(timeoutMilliseconds), o = originThread.Join(timeoutMilliseconds);
        if (!p || !o) throw new TimeoutException("Loopback proxy/origin did not finish in time.");
        if (failure != null) throw new InvalidOperationException("Loopback proxy/origin rejected the request.", failure);
        return proxyHits + "," + originHits;
    }
    public static void Stop() {
        try { if (proxy != null) proxy.Stop(); } catch { }
        try { if (origin != null) origin.Stop(); } catch { }
    }
}
'@
    Add-Type -TypeDefinition $source -Language CSharp
}
function Invoke-LocalRoundTrip([int] $ProxyPort, [int] $OriginPort, [string] $Nonce, [switch] $ExplicitProxy) {
    Initialize-LocalProxyHost
    $tmp=[IO.Path]::GetTempFileName(); $err=$tmp+'.err'
    try {
        [LocalProxyProbeHost]::Start($ProxyPort,$OriginPort,$Nonce)
        # The reserved .invalid host guarantees proxy use without DNS or external traffic.
        $uri="http://probe.invalid:$OriginPort/probe/$Nonce"
        if ($ExplicitProxy) {
            $request=[Net.HttpWebRequest]::Create($uri)
            $request.Proxy=[Net.WebProxy]::new("http://127.0.0.1:$ProxyPort")
            $request.Timeout=8000
            $request.ReadWriteTimeout=8000
            $request.AllowAutoRedirect=$false
            $response=$request.GetResponse()
            try {
                $reader=[IO.StreamReader]::new($response.GetResponseStream())
                try { $body=$reader.ReadToEnd() } finally { $reader.Dispose() }
            } finally { $response.Dispose() }
        } else {
            $powershell=Join-Path $PSHOME 'powershell.exe'
            $arguments=@('-NoProfile','-NonInteractive','-ExecutionPolicy','Bypass','-File',('"{0}"' -f $PSCommandPath),'-Action','client','-EnableLive','-ConfirmDisposableProfile','-Url',('"{0}"' -f $uri),'-ExpectedProxyPort',$ProxyPort)
            $client=Start-Process -FilePath $powershell -ArgumentList $arguments -Wait -PassThru -WindowStyle Hidden -RedirectStandardOutput $tmp -RedirectStandardError $err
            if ($client.ExitCode -ne 0) { throw 'Fresh Windows PowerShell default proxy client failed.' }
            $body=Get-Content -LiteralPath $tmp -Raw
        }
        if ($body -cne $Nonce) { throw 'Origin nonce response did not match.' }
        $counts=[LocalProxyProbeHost]::Finish(8000).Split(',')
        if ($counts.Count -ne 2 -or $counts[0] -ne '1' -or $counts[1] -ne '1') { throw 'Proxy/origin request count was not exactly one.' }
        return [pscustomobject]@{ proxy_hits=[int]$counts[0]; origin_hits=[int]$counts[1]; nonce_match=$true }
    } finally { [LocalProxyProbeHost]::Stop(); Remove-Item -LiteralPath $tmp,$err -Force -ErrorAction SilentlyContinue }
}
function Invoke-SelfTest {
    Initialize-LocalProxyHost
    if (-not ('LocalProxyProbeHost' -as [type])) { throw 'offline C# loopback helper compilation failed' }
    $saved=[pscustomobject]@{exists=$true;kind='String';value='old'}; $target=[pscustomobject]@{exists=$true;kind='String';value='temporary'}
    if ((Resolve-RestoreDecision $saved $saved $target) -ne 'already_original') { throw 'already-restored case failed' }
    if ((Resolve-RestoreDecision $target $saved $target) -ne 'restore') { throw 'owned-target restore case failed' }
    $external=[pscustomobject]@{exists=$true;kind='String';value='external'}
    if ((Resolve-RestoreDecision $external $saved $target) -ne 'conflict') { throw 'external edit conflict case failed' }
    $validWatchdogState = [pscustomobject]@{
        schema=1
        original=[pscustomobject]@{
            ProxyEnable=[pscustomobject]@{exists=$true;kind='DWord';value=0}
            ProxyServer=[pscustomobject]@{exists=$false;kind=$null;value=$null}
            ProxyOverride=[pscustomobject]@{exists=$true;kind='String';value=''}
            AutoConfigURL=[pscustomobject]@{exists=$false;kind=$null;value=$null}
            AutoDetect=[pscustomobject]@{exists=$true;kind='DWord';value=0}
        }
        target=[pscustomobject]@{
            ProxyEnable=[pscustomobject]@{exists=$true;kind='DWord';value=1}
            ProxyServer=[pscustomobject]@{exists=$true;kind='String';value='http=127.0.0.1:49152;https=127.0.0.1:49152'}
            ProxyOverride=[pscustomobject]@{exists=$true;kind='String';value=''}
            AutoConfigURL=[pscustomobject]@{exists=$true;kind='String';value=''}
            AutoDetect=[pscustomobject]@{exists=$true;kind='DWord';value=0}
        }
    }
    $validWatchdogState = $validWatchdogState | ConvertTo-Json -Depth 8 | ConvertFrom-Json
    Assert-WatchdogState $validWatchdogState
    $badTargetState = $validWatchdogState | ConvertTo-Json -Depth 8 | ConvertFrom-Json
    $badTargetState.target.ProxyServer.value='http=attacker.invalid:49152;https=attacker.invalid:49152'
    $badTargetRejected=$false; try { Assert-WatchdogState $badTargetState } catch { $badTargetRejected=$true }
    if (-not $badTargetRejected) { throw 'watchdog accepted a non-loopback restore target' }
    $badSchemaState = $validWatchdogState | ConvertTo-Json -Depth 8 | ConvertFrom-Json
    $badSchemaState | Add-Member -NotePropertyName unexpected -NotePropertyValue $true
    $badSchemaRejected=$false; try { Assert-WatchdogState $badSchemaState } catch { $badSchemaRejected=$true }
    if (-not $badSchemaRejected) { throw 'watchdog accepted an extra state field' }
    $badSchemaState = $validWatchdogState | ConvertTo-Json -Depth 8 | ConvertFrom-Json
    $badSchemaState.schema = '1'
    $badSchemaRejected=$false; try { Assert-WatchdogState $badSchemaState } catch { $badSchemaRejected=$true }
    if (-not $badSchemaRejected) { throw 'watchdog accepted a string schema version' }
    $clean=ConvertTo-RedactedEvidence 'ProxyServer=http://alice:secret@host:80 token=abcdef'
    if ($clean -match 'alice|secret|abcdef') { throw 'redaction failed' }
    $blocked=$false; try { [void](Assert-LoopbackUrl 'http://example.org/path') } catch { $blocked=$true }
    if (-not $blocked) { throw 'non-loopback endpoint accepted' }
    $out=[IO.Path]::GetTempFileName(); $err=$out+'.err'
    try {
        $exe=[Diagnostics.Process]::GetCurrentProcess().MainModule.FileName
        $childArgs=@('-NoProfile','-NonInteractive','-ExecutionPolicy','Bypass','-File',('"{0}"' -f $PSCommandPath),'-Action','client','-Url','"http://probe.invalid:49152/probe/offline"')
        $child=Start-Process -FilePath $exe -ArgumentList $childArgs -Wait -PassThru -WindowStyle Hidden -RedirectStandardOutput $out -RedirectStandardError $err
        $message=Get-Content -LiteralPath $err -Raw
        $expectedGuard = if ($PSVersionTable.PSEdition -ne 'Desktop' -or [Environment]::OSVersion.Platform -ne [PlatformID]::Win32NT) { 'requires Windows PowerShell 5.1 on Windows' } else { 'Client requires explicit live opt-in' }
        if ($child.ExitCode -eq 0 -or $message -notmatch [regex]::Escape($expectedGuard)) { throw 'client action did not bind and fail at its offline precondition guard' }
    } finally { Remove-Item -LiteralPath $out,$err -Force -ErrorAction SilentlyContinue }
    [pscustomobject]@{status='self_test_pass';cases=10;registry_accessed=$false;network_accessed=$false} | ConvertTo-Json -Compress
}

if ($Action -eq 'self-test') { Invoke-SelfTest; exit 0 }
if ($PSVersionTable.PSEdition -ne 'Desktop' -or $PSVersionTable.PSVersion.Major -ne 5 -or $PSVersionTable.PSVersion.Minor -ne 1 -or [Environment]::OSVersion.Platform -ne [PlatformID]::Win32NT) {
    throw 'Live probe actions require Windows PowerShell 5.1 on Windows; no registry operation was attempted.'
}
if ($Action -eq 'loopback-test') {
    $proxyPort=Get-FreePort
    do { $originPort=Get-FreePort } while ($originPort -eq $proxyPort)
    $result=Invoke-LocalRoundTrip -ProxyPort $proxyPort -OriginPort $originPort -Nonce ([guid]::NewGuid().ToString('N')) -ExplicitProxy
    [pscustomobject]@{ mode='explicit_loopback'; system_proxy_verified=$false; result=$result } | ConvertTo-Json -Compress
    exit 0
}
if ($Action -eq 'watchdog') {
    if (-not $EnableLive -or -not $ConfirmDisposableProfile) { throw 'Watchdog requires explicit live and disposable-profile opt-ins.' }
    Invoke-Watchdog; exit
}
if ($Action -eq 'client') {
    try {
        if (-not $EnableLive -or -not $ConfirmDisposableProfile -or $ExpectedProxyPort -lt 1) { throw 'Client requires explicit live opt-in and expected loopback proxy port.' }
        $uri=$null
        if (-not [Uri]::TryCreate($Url,[UriKind]::Absolute,[ref]$uri) -or $uri.Scheme -cne 'http' -or
            $uri.Host -cne 'probe.invalid' -or $uri.UserInfo -or $uri.Query -or $uri.Fragment -or $uri.Port -lt 1) {
            throw 'Only the reserved probe.invalid HTTP probe URL is accepted.'
        }
        $enabled=Get-RegistrySnapshot 'ProxyEnable'
        $configured=Get-RegistrySnapshot 'ProxyServer'
        $expectedServer="http=127.0.0.1:$ExpectedProxyPort;https=127.0.0.1:$ExpectedProxyPort"
        if (-not $enabled.exists -or $enabled.value -ne 1 -or -not $configured.exists -or $configured.value -cne $expectedServer) {
            throw 'System proxy is not the expected loopback-only endpoint.'
        }
        $proxy=[Net.WebRequest]::DefaultWebProxy
        if ($null -eq $proxy -or $proxy.IsBypassed($uri)) { throw 'System default proxy is absent or bypasses the probe target.' }
        $request=[Net.HttpWebRequest]::Create($uri); $request.Proxy=$proxy; $request.Timeout=8000
        $response=$request.GetResponse()
        try { $reader=[IO.StreamReader]::new($response.GetResponseStream()); [Console]::Out.Write($reader.ReadToEnd()) }
        finally { $response.Dispose() }
        exit 0
    } catch { [Console]::Error.WriteLine((ConvertTo-RedactedEvidence $_.Exception.Message)); exit 6 }
}
if (-not $EnableLive) { throw 'Live mode requires explicit -EnableLive.' }
if (-not $ConfirmDisposableProfile) { throw 'Live mode requires -ConfirmDisposableProfile; use a dedicated disposable Windows profile.' }
try {
    Initialize-WinInet
    $proxyPort=Get-FreePort; $originPort=Get-FreePort
    while ($originPort -eq $proxyPort) { $originPort=Get-FreePort }
    $stateFile=Join-Path ([IO.Path]::GetTempPath()) ('clasho-local-proxy-'+[guid]::NewGuid().ToString('N')+'.json')
    if (Test-Path -LiteralPath $stateFile) { throw 'State file already exists.' }
    $original=@{}
    $expectedKinds=@{ ProxyEnable='DWord'; ProxyServer='String'; ProxyOverride='String'; AutoConfigURL='String'; AutoDetect='DWord' }
    foreach ($name in $script:Names) {
        $original[$name]=Get-RegistrySnapshot $name
        if ($original[$name].exists -and $original[$name].kind -cne $expectedKinds[$name]) { throw "Unsupported existing registry type for $name; values were not changed." }
    }
    $target=@{
        ProxyEnable=[pscustomobject]@{exists=$true;kind='DWord';value=1}
        ProxyServer=[pscustomobject]@{exists=$true;kind='String';value="http=127.0.0.1:$proxyPort;https=127.0.0.1:$proxyPort"}
        ProxyOverride=[pscustomobject]@{exists=$true;kind='String';value=''}
        AutoConfigURL=[pscustomobject]@{exists=$true;kind='String';value=''}
        AutoDetect=[pscustomobject]@{exists=$true;kind='DWord';value=0}
    }
    $state=[pscustomobject]@{schema=1;original=$original;target=$target}
    $state | ConvertTo-Json -Depth 12 | Set-Content -LiteralPath $stateFile -Encoding UTF8
    $fileAcl=Get-Acl -LiteralPath $stateFile
    $fileAcl.SetAccessRuleProtection($true,$false)
    $fileAcl.Access | ForEach-Object { [void]$fileAcl.RemoveAccessRule($_) }
    $currentSid=[Security.Principal.WindowsIdentity]::GetCurrent().User
    $systemSid=[Security.Principal.SecurityIdentifier]::new('S-1-5-18')
    $full=[Security.AccessControl.FileSystemRights]::FullControl
    $allow=[Security.AccessControl.AccessControlType]::Allow
    $inherit=[Security.AccessControl.InheritanceFlags]::None
    $propagate=[Security.AccessControl.PropagationFlags]::None
    $fileAcl.AddAccessRule([Security.AccessControl.FileSystemAccessRule]::new($currentSid,$full,$inherit,$propagate,$allow))
    $fileAcl.AddAccessRule([Security.AccessControl.FileSystemAccessRule]::new($systemSid,$full,$inherit,$propagate,$allow))
    Set-Acl -LiteralPath $stateFile -AclObject $fileAcl
    $powershell=Join-Path $PSHOME 'powershell.exe'
    $args=@('-NoProfile','-NonInteractive','-ExecutionPolicy','Bypass','-WindowStyle','Hidden','-File',('"{0}"' -f $PSCommandPath),'-Action','watchdog','-EnableLive','-ConfirmDisposableProfile','-StatePath',('"{0}"' -f $stateFile),'-OwnerPid',$PID,'-TimeoutSeconds',$TimeoutSeconds)
    $watchdog=Start-Process -FilePath $powershell -ArgumentList $args -WindowStyle Hidden -PassThru
    Start-Sleep -Milliseconds 300
    if (-not (Test-ProcessAlive $watchdog.Id)) { throw 'Watchdog did not remain alive; registry values were not changed.' }
    try {
        foreach ($name in $script:Names) { Set-RegistrySnapshot $name $target[$name]; if (-not (Test-SameValue (Get-RegistrySnapshot $name) $target[$name])) { throw "Registry readback failed for $name." } }
        Notify-WinInet
        $nonce=[guid]::NewGuid().ToString('N')
        Invoke-LocalRoundTrip -ProxyPort $proxyPort -OriginPort $originPort -Nonce $nonce | ConvertTo-Json -Compress
    } finally {
        try { Restore-State $state; Remove-Item -LiteralPath $stateFile -Force -ErrorAction SilentlyContinue }
        catch { [Console]::Error.WriteLine((ConvertTo-RedactedEvidence $_.Exception.Message)); throw }
    }
} catch { [Console]::Error.WriteLine((ConvertTo-RedactedEvidence $_.Exception.Message)); exit 5 }
