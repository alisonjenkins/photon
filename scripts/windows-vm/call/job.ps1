# Can two people hold a call on this Windows? Exits 0 only when every check passed; the
# results folder keeps what each client said.
#
# Two real clients sign in, join the same room, and must each decode the other's microphone
# and camera, which are made-up signals here. Then app.ps1 puts the app itself in a call with
# one of them. Last, two more clients join with the media
# packets dropped, and must decode nothing: that shows the other results came over the
# network. The payload is laid out by `scripts/windows-payload.sh <dir> call`; call.json
# comes from scripts/windows-call-test.sh.
$ErrorActionPreference = 'Stop'
$results = $env:PHOTON_RESULTS
$here = (Get-Location).Path
$failed = @()
$call = Get-Content "$here\call.json" -Raw | ConvertFrom-Json
Add-Type -TypeDefinition (Get-Content "$here\relay.cs" -Raw)

function Report([string]$check, [bool]$passed, [string]$detail) {
    $verdict = if ($passed) { 'pass' } else { 'FAIL' }
    Write-Output "check=$check result=$verdict $detail"
    if (-not $passed) { $script:failed += $check }
}

# The client still has the file open for writing.
function Read-Lines([string]$path) {
    $file = New-Object IO.FileStream $path, 'Open', 'Read', 'ReadWrite'
    $reader = New-Object IO.StreamReader $file
    try { return , ($reader.ReadToEnd() -split "`r?`n") } finally { $reader.Close() }
}

function Start-Client([string]$phase, $person, [string]$room) {
    $name = "$phase-$($person.user)"
    $data = Join-Path $env:TEMP "photon-call\$name"
    New-Item -ItemType Directory -Force $data | Out-Null
    $env:PHOTON_TEST_HOMESERVER = $call.homeserver
    $env:PHOTON_TEST_USER = $person.user
    $env:PHOTON_TEST_PASSWORD = $person.password
    $env:PHOTON_TEST_SECRET_PASSPHRASE = 'windows-call-test'
    $env:PHOTON_TEST_DATA_DIR = $data
    $env:PHOTON_TEST_SYNTHETIC_MEDIA = '1'
    $env:PHOTON_FAKE_MIC = "$here\tone-440.wav"
    $env:NO_COLOR = '1'
    $process = Start-Process "$here\photon-headless.exe" -ArgumentList '--watch-shares', '--join', $room -PassThru -WindowStyle Hidden `
        -RedirectStandardOutput "$results\$name.out" -RedirectStandardError "$results\$name.err"
    # Without this read, PowerShell forgets the exit code.
    $null = $process.Handle
    return @{ Name = $name; User = $person.user; Process = $process }
}

# The call as the client last said it is: `connected participants=2`.
function Get-CallState($client) {
    $lines = @((Read-Lines "$results\$($client.Name).out") -like 'call *')
    if ($lines.Count -eq 0) { return 'none' }
    return $lines[-1].Substring(5)
}

# How many tracks of `$user` the newest report says were decoded, each at least a second of
# video or about as much sound.
function Get-TracksFrom($client, [string]$user) {
    $lines = @((Read-Lines "$results\$($client.Name).err") -like '*own_key_index=*')
    if ($lines.Count -eq 0) { return 0 }
    $count = 0
    foreach ($part in ($lines[-1] -split ' \| ')) {
        if ($part.Contains("in participant=@${user}:") -and $part -match 'frames_decoded=(\d+)' -and [int]$Matches[1] -ge 25) { $count++ }
    }
    return $count
}

# Follows both clients for up to `$seconds`, and stops early once each decodes both tracks of
# the other or one has exited.
function Watch-Call($clients, [int]$seconds) {
    $watch = [Diagnostics.Stopwatch]::StartNew()
    do {
        Start-Sleep -Milliseconds 500
        $seen = @()
        for ($i = 0; $i -lt 2; $i++) {
            $seen += @{
                State  = Get-CallState $clients[$i]
                Tracks = Get-TracksFrom $clients[$i] $clients[1 - $i].User
                Exited = $clients[$i].Process.HasExited
            }
        }
        $good = @($seen | Where-Object { $_.State -eq 'connected participants=2' -and $_.Tracks -eq 2 }).Count -eq 2
        $gone = @($seen | Where-Object { $_.Exited }).Count -gt 0
    } while (-not $good -and -not $gone -and $watch.Elapsed.TotalSeconds -lt $seconds)
    return @{ Seen = $seen; Good = $good; Gone = $gone; Seconds = [int]$watch.Elapsed.TotalSeconds }
}

function Format-Seen($outcome) {
    $each = $outcome.Seen | ForEach-Object { "state='$($_.State)' tracks=$($_.Tracks) exited=$($_.Exited)" }
    return "seconds=$($outcome.Seconds) $($each -join ' ; ')"
}

function Stop-Clients($clients) {
    foreach ($client in $clients) {
        if (-not $client.Process.HasExited) { $client.Process.Kill() }
        $client.Process.WaitForExit()
    }
}

# The relay's sockets and the network card both take a moment after signing in to Windows.
foreach ($port in $call.tcp) { [Photon.Relay]::Tcp($port) }
[Photon.Relay]::Udp($call.udp)
$answer = $null
$problem = 'none'
$watch = [Diagnostics.Stopwatch]::StartNew()
while (-not $answer -and $watch.Elapsed.TotalSeconds -lt 90) {
    try {
        $answer = Invoke-WebRequest "$($call.homeserver)/_matrix/client/versions" -UseBasicParsing -TimeoutSec 5
    } catch {
        $problem = $_.Exception.Message
        Start-Sleep 1
    }
}
Report 'homeserver' ($null -ne $answer) "seconds=$([int]$watch.Elapsed.TotalSeconds) last_problem='$problem'"

if ($answer) {
    # A wrong clock makes the call service refuse its own tokens, which reads as a call fault.
    $theirs = [DateTimeOffset]::Parse($answer.Headers['Date'], [Globalization.CultureInfo]::InvariantCulture)
    $skew = [Math]::Abs(([DateTimeOffset]::UtcNow - $theirs).TotalSeconds)
    Report 'clock' ($skew -lt 30) "skew_seconds=$([int]$skew)"

    $clients = @($call.people | ForEach-Object { Start-Client 'call' $_ $call.room })
    $outcome = Watch-Call $clients 120
    Report 'call' $outcome.Good "$(Format-Seen $outcome) udp_out=$([Photon.Relay]::UdpToHost) udp_in=$([Photon.Relay]::UdpToGuest)"
    Stop-Clients $clients

    . "$here\app.ps1"
    Test-App $call.people[0] $call.people[1] $call.app_room

    [Photon.Relay]::UdpOpen = $false
    $before = [Photon.Relay]::TcpConnections($call.signalling)
    $clients = @($call.people | ForEach-Object { Start-Client 'nomedia' $_ $call.silent_room })
    $outcome = Watch-Call $clients 45
    $joined = [Photon.Relay]::TcpConnections($call.signalling) - $before
    $heard = ($outcome.Seen | ForEach-Object { $_.Tracks } | Measure-Object -Sum).Sum
    Report 'no_media_without_udp' ($joined -ge 2 -and $heard -eq 0 -and -not $outcome.Gone) "$(Format-Seen $outcome) signalling_connections=$joined"
    Stop-Clients $clients
}

Write-Output "failed=$($failed.Count) $($failed -join ',')"
exit [int]($failed.Count -gt 0)
