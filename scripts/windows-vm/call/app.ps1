# The app itself in a call, worked by its keyboard shortcuts: job.ps1 runs this and has the
# functions. Signs in at the app's own screen, finds the room, sends a file to it,
# joins its call, and shares the screen with sound. A client in the same call must decode what
# the app sends.
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
Add-Type -TypeDefinition (Get-Content "$here\desk.cs" -Raw) -ReferencedAssemblies System.Windows.Forms, System.Drawing

function Wait-Until([scriptblock]$test, [int]$seconds) {
    $watch = [Diagnostics.Stopwatch]::StartNew()
    while ($watch.Elapsed.TotalSeconds -lt $seconds) {
        if (& $test) { return $true }
        Start-Sleep -Milliseconds 250
    }
    return $false
}

function Get-Lines([string]$name, [string]$pattern) {
    return , @((Read-Lines "$results\$name.err") -like $pattern)
}

# One thing a person does, then what the app must log because of it. A step that fails stops
# the rest: the shortcuts are toggles, and later keys would land in the wrong place.
$script:step = 0
function Step([string]$check, [scriptblock]$keys, [scriptblock]$done, [int]$seconds = 30) {
    [Photon.Desk]::Front($window)
    & $keys
    $watch = [Diagnostics.Stopwatch]::StartNew()
    $passed = Wait-Until $done $seconds
    $script:step++
    [Photon.Desk]::Picture("$results\app-$($script:step)-$check.png")
    Report "app_$check" $passed "seconds=$([int]$watch.Elapsed.TotalSeconds) front=$([Photon.Desk]::FrontTitle())"
    if (-not $passed) { throw "the app did not get past $check" }
}

# What the client decoded of the app: pictures, and how many separate tracks. The app has no
# camera here, so every picture is the shared screen.
function Get-Decoded($client, [string]$user) {
    $lines = Get-Lines $client.Name '*own_key_index=*'
    $pictures = 0
    if ($lines.Count -gt 0 -and $lines[-1] -match 'media=video layers=\S+ children=\d+ crashes=\d+ packets=(\d+)') { $pictures = [int]$Matches[1] }
    return @{ Pictures = $pictures; Tracks = Get-TracksFrom $client $user }
}

function Test-App($person, $other, $room) {
    # The app is started as a person would, without what the test clients are told.
    $client = Start-Client 'app' $other $room.id
    Get-ChildItem env: | Where-Object { $_.Name -like 'PHOTON_*' -and $_.Name -ne 'PHOTON_RESULTS' } | Remove-Item
    $env:NO_COLOR = '1'
    [Photon.Desk]::KeepMoving()
    # A size no other file here has, so the log names this one.
    $attachedBytes = 4321
    $attached = Join-Path $env:TEMP 'photon attached file.bin'
    [IO.File]::WriteAllBytes($attached, (New-Object byte[] $attachedBytes))
    $tone = New-Object System.Media.SoundPlayer "$here\tone-440.wav"
    $tone.PlayLooping()
    $script:app = Start-Process "$here\photon-iced.exe" -PassThru `
        -RedirectStandardOutput "$results\app.out" -RedirectStandardError "$results\app.err"
    $null = $app.Handle
    try {
        if (-not (Wait-Until { ($script:window = [Photon.Desk]::Titled('Photon (iced)')) -ne [IntPtr]::Zero } 60)) { throw 'the app opened no window' }
        Start-Sleep 5
        Step 'finds_server' {
            [Photon.Desk]::Named('Tab')
            [Photon.Desk]::Text($call.homeserver)
            [Photon.Desk]::Named('Return')
        } { (Get-Lines 'app' '*homeserver answered password_sign_in=true*').Count -gt 0 }
        Step 'signs_in' {
            [Photon.Desk]::Text($person.user)
            [Photon.Desk]::Named('Tab')
            [Photon.Desk]::Text($person.password)
            [Photon.Desk]::Named('Return')
        } { (Get-Lines 'app' '*photon_iced::shell: signed in*').Count -gt 0 } 60
        Step 'lists_rooms' { } { (Get-Lines 'app' '*room list rows changed*').Count -gt 0 } 60
        Start-Sleep 5
        Step 'opens_room' {
            [Photon.Desk]::WithControl('K')
            Start-Sleep 1
            [Photon.Desk]::Text($room.name)
            Start-Sleep 1
            [Photon.Desk]::Named('Return')
        } { (Get-Lines 'app' '*room switched*').Count -gt 0 }
        Start-Sleep 3
        # The dialog is a window of its own, in front of the app's.
        Step 'chooses_file' {
            [Photon.Desk]::WithControlShift('U')
            $script:dialog = Wait-Until { [Photon.Desk]::FrontTitle() -eq "'Attach files'" } 20
            if ($dialog) {
                Start-Sleep 1
                [Photon.Desk]::Text($attached)
                [Photon.Desk]::Named('Return')
            }
        } { $dialog -and [Photon.Desk]::FrontTitle() -eq "'Photon (iced)'" }
        Start-Sleep 2
        # No field of the card has the keyboard until Tab gives it to the file's name.
        Step 'sends_file' {
            [Photon.Desk]::Named('Tab')
            [Photon.Desk]::Named('Return')
        } {
            (Get-Lines 'app' "*sending a file bytes=$attachedBytes*").Count -gt 0 -and (Get-Lines 'app' '*file sent*').Count -gt 0
        }
        Start-Sleep 2
        # The app shows the camera and the microphone before a call; this machine has no camera.
        Step 'checks_devices' { [Photon.Desk]::WithControlShift('H') } { (Get-Lines 'app' '*device check: the camera did not open*').Count -gt 0 }
        # Past its microphone and camera buttons, to the one that joins.
        Step 'joins_call' {
            foreach ($button in 1..3) { [Photon.Desk]::Named('Tab') }
            [Photon.Desk]::Named('Return')
        } {
            (Get-CallState $client) -eq 'connected participants=2' -and (Get-Lines 'app' '*state=connected participants=2*').Count -gt 0
        } 60
        Start-Sleep 12
        $before = Get-Decoded $client $person.user
        Report 'app_sends_no_picture_yet' ($before.Pictures -eq 0) "pictures=$($before.Pictures) tracks=$($before.Tracks)"
        Step 'offers_screens' { [Photon.Desk]::WithControlShift('E') } { Start-Sleep 3; $true }
        Step 'shares_screen' {
            [Photon.Desk]::Named('Tab')
            [Photon.Desk]::Named('Return')
        } { (Get-Decoded $client $person.user).Pictures -ge 25 } 60
        # Each program logs its call every 10 s, on its own clock.
        $received = Wait-Until { (Get-Decoded $client $person.user).Tracks -ge $before.Tracks + 2 } 30
        $sent = Wait-Until { (Get-Lines 'app' '*source=screen_audio*').Count -gt 0 } 30
        $after = Get-Decoded $client $person.user
        Report 'app_shares_sound' ($received -and $sent) "tracks_before=$($before.Tracks) tracks=$($after.Tracks) sends_screen_audio=$sent"
        Step 'leaves_call' { [Photon.Desk]::WithControlShift('H') } { (Get-CallState $client) -eq 'connected participants=1' }
        [Photon.Desk]::Front($window)
        [Photon.Desk]::CloseFront()
        $closed = $app.WaitForExit(20000)
        $code = if ($closed) { $app.ExitCode } else { 'none' }
        Report 'app_closes' ($closed -and $code -eq 0) "exit=$code"
    } catch {
        [Photon.Desk]::Picture("$results\app-stopped.png")
        Report 'app_run' $false "stopped='$($_.Exception.Message)' exited=$($app.HasExited)"
    } finally {
        $tone.Stop()
        Stop-Clients @($client, @{ Process = $app })
    }
}
