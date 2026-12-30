# Does Photon work on this Windows? Exits 0 only when every check passed; the results
# folder keeps each program's output and a picture of the window.
#
# The payload holds photon-iced.exe (built with the `fake` feature) and photon-decoder.exe,
# and may hold test programs in tests\ and the build without `fake` in shipped\.
$ErrorActionPreference = 'Stop'
$results = $env:PHOTON_RESULTS
$here = (Get-Location).Path
$failed = @()
Add-Type -AssemblyName System.Drawing

function Report([string]$check, [bool]$passed, [string]$detail) {
    $verdict = if ($passed) { 'pass' } else { 'FAIL' }
    Write-Output "check=$check result=$verdict $detail"
    if (-not $passed) { $script:failed += $check }
}

# How many different colours a grid over the window has: a window nothing was drawn in has
# one or two.
function Get-Colours([IntPtr]$window, [string]$picture) {
    $box = New-Object Photon.Win32+Rect
    if (-not [Photon.Win32]::GetWindowRect($window, [ref]$box)) { return 0 }
    $width = $box.Right - $box.Left
    $height = $box.Bottom - $box.Top
    if ($width -lt 100 -or $height -lt 100) { return 0 }
    $bitmap = New-Object System.Drawing.Bitmap $width, $height
    $graphics = [System.Drawing.Graphics]::FromImage($bitmap)
    $graphics.CopyFromScreen($box.Left, $box.Top, 0, 0, $bitmap.Size)
    $bitmap.Save($picture, [System.Drawing.Imaging.ImageFormat]::Png)
    $colours = @{}
    # Inside the title bar and the borders, which Windows draws.
    for ($x = 20; $x -lt $width - 20; $x += 7) {
        for ($y = 50; $y -lt $height - 20; $y += 7) {
            $colours[$bitmap.GetPixel($x, $y).ToArgb()] = $true
        }
    }
    $graphics.Dispose()
    $bitmap.Dispose()
    return $colours.Count
}

Add-Type -Namespace Photon -Name Win32 -MemberDefinition @'
[DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr window, out Rect box);
[DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
[DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr window, out uint process);
[DllImport("user32.dll")] public static extern IntPtr SendMessageW(IntPtr window, uint message, IntPtr wide, IntPtr extra);
[DllImport("shell32.dll", CharSet = CharSet.Unicode)] public static extern uint ExtractIconExW(string file, int index, IntPtr large, IntPtr small, uint count);
public struct Rect { public int Left; public int Top; public int Right; public int Bottom; }
'@

# Counts the icons inside a program, which is what Explorer and shortcuts show.
function Test-ProgramIcon([string]$name, [string]$program) {
    $icons = [Photon.Win32]::ExtractIconExW($program, -1, [IntPtr]::Zero, [IntPtr]::Zero, 0)
    Report "$name-program-icon" ($icons -eq 1) "icons=$icons"
}

# Asks a window for its title bar icon (0) and its Alt+Tab icon (1).
function Test-WindowIcon([string]$name, [IntPtr]$window) {
    $getIcon = 0x7F
    $small = [Photon.Win32]::SendMessageW($window, $getIcon, [IntPtr]0, [IntPtr]::Zero)
    $big = [Photon.Win32]::SendMessageW($window, $getIcon, [IntPtr]1, [IntPtr]::Zero)
    $both = $small -ne [IntPtr]::Zero -and $big -ne [IntPtr]::Zero
    Report "$name-window-icon" $both "small=$small big=$big"
}

# Starts the app, wants a drawn window, and wants it to close itself without an error.
function Test-Window([string]$name, [string]$program, [string[]]$arguments) {
    $app = Start-Process $program -PassThru -ArgumentList ($arguments + @('--exit-after', '40')) `
        -RedirectStandardOutput "$results\$name.log" -RedirectStandardError "$results\$name.err"
    # Without this read, PowerShell forgets the exit code.
    $null = $app.Handle
    $clock = [System.Diagnostics.Stopwatch]::StartNew()
    $colours = 0
    $seen = 'never'
    while ($clock.Elapsed.TotalSeconds -lt 35 -and -not $app.HasExited) {
        Start-Sleep -Milliseconds 500
        $app.Refresh()
        if ($app.MainWindowHandle -eq [IntPtr]::Zero) { continue }
        $colours = Get-Colours $app.MainWindowHandle "$results\$name.png"
        if ($colours -gt 8) {
            $seen = [math]::Round($clock.Elapsed.TotalSeconds, 1)
            # While a window fades in, the desktop behind it lends it colours.
            Start-Sleep -Seconds 2
            $app.Refresh()
            $colours = Get-Colours $app.MainWindowHandle "$results\$name.png"
            if ($colours -gt 8) { break }
        }
    }
    Report "$name-window" ($colours -gt 8) "colours=$colours after_seconds=$seen"
    Test-WindowIcon $name $app.MainWindowHandle
    # The app counts its 40 seconds from its first frame, which a busy host delays.
    if (-not $app.WaitForExit(120000)) {
        $app.Kill()
        Report "$name-exit" $false 'exit=never'
        return
    }
    Report "$name-exit" ($app.ExitCode -eq 0) "exit=$($app.ExitCode)"
}

# Windows can hold a closed program's file locks a moment longer, so one start proves nothing.
function Test-Reopen([string]$program, [int]$times) {
    $codes = foreach ($time in 1..$times) {
        $app = Start-Process $program -PassThru -ArgumentList @('--exit-after', '1') `
            -RedirectStandardOutput "$results\reopen-$time.log" -RedirectStandardError "$results\reopen-$time.err"
        $null = $app.Handle
        if ($app.WaitForExit(60000)) { $app.ExitCode } else { $app.Kill(); 'never' }
    }
    Report 'reopen' (-not ($codes | Where-Object { $_ -ne 0 })) "exits=$($codes -join ',')"
}

# Whether a window of this program is the one in front, within so many seconds.
function Wait-InFront($program, [int]$seconds) {
    $clock = [System.Diagnostics.Stopwatch]::StartNew()
    while ($clock.Elapsed.TotalSeconds -lt $seconds) {
        $front = [uint32]0
        $null = [Photon.Win32]::GetWindowThreadProcessId([Photon.Win32]::GetForegroundWindow(), [ref]$front)
        if ($front -eq $program.Id) { return $true }
        Start-Sleep -Milliseconds 200
    }
    return $false
}

# Starting the app again must end the second one and bring the first one's window forward.
function Test-SecondStart([string]$program) {
    $first = Start-Process $program -PassThru -ArgumentList @('--exit-after', '120') `
        -RedirectStandardOutput "$results\first.log" -RedirectStandardError "$results\first.err"
    $null = $first.Handle
    $opened = Wait-InFront $first 60
    $cover = Start-Process notepad.exe -PassThru -WindowStyle Maximized
    $covered = Wait-InFront $cover 30
    $second = Start-Process $program -PassThru -ArgumentList @('--exit-after', '120') `
        -RedirectStandardOutput "$results\second.log" -RedirectStandardError "$results\second.err"
    $null = $second.Handle
    $left = $second.WaitForExit(30000)
    $code = if ($left) { $second.ExitCode } else { 'never' }
    $said = Select-String -Quiet -Path "$results\second.log" -Pattern 'already running'
    Report 'second-start-leaves' ($opened -and $covered -and $code -eq 0 -and $said) `
        "first_opened=$opened covered=$covered exit=$code said_so=$said"
    Report 'second-start-shows-first' ($covered -and (Wait-InFront $first 15)) "first_running=$(-not $first.HasExited)"
    foreach ($started in $second, $cover, $first) {
        if (-not $started.HasExited) { $started.Kill(); $started.WaitForExit() }
    }
}

Test-ProgramIcon 'fake' "$here\photon-iced.exe"
Test-Window 'fake' "$here\photon-iced.exe" @('--fake')
if (Test-Path "$here\shipped\photon-iced.exe") {
    Test-ProgramIcon 'shipped' "$here\shipped\photon-iced.exe"
    Test-Window 'shipped' "$here\shipped\photon-iced.exe" @()
    Test-Reopen "$here\shipped\photon-iced.exe" 10
    Test-SecondStart "$here\shipped\photon-iced.exe"
}

# Cargo sets this for the tests it runs itself.
${env:CARGO_BIN_EXE_photon-iced} = "$here\photon-iced.exe"
# This machine's sound card goes nowhere.
$env:PHOTON_TEST_PLAYS_SOUND = '1'
foreach ($test in Get-ChildItem "$here\tests\*.exe" -ErrorAction SilentlyContinue) {
    $name = $test.BaseName
    $run = Start-Process $test.FullName -PassThru -NoNewWindow `
        -RedirectStandardOutput "$results\$name.log" -RedirectStandardError "$results\$name.err"
    $null = $run.Handle
    if (-not $run.WaitForExit(30000)) {
        "slow=$name after_seconds=30, busiest programs since the start:"
        Get-Process | Sort-Object CPU -Descending | Select-Object -First 6 |
            ForEach-Object { '  {0} cpu_seconds={1:n0} threads={2}' -f $_.Name, $_.CPU, $_.Threads.Count }
    }
    if (-not $run.WaitForExit(270000)) {
        $run.Kill()
        Report $name $false 'exit=never'
        Get-Content "$results\$name.log", "$results\$name.err" -Tail 20
        continue
    }
    $summary = (Select-String -Path "$results\$name.log" -Pattern '^test result:' | Select-Object -Last 1).Line
    if ($run.ExitCode -eq 0 -and $summary -match ' 0 passed; 0 failed; 0 ignored;') {
        "check=$name result=none it holds no tests for Windows"
        continue
    }
    Report $name ($run.ExitCode -eq 0) "exit=$($run.ExitCode) $summary"
}

# A machine that loses disk reads freezes programs, which looks like a fault of the app.
Get-WinEvent -FilterHashtable @{ LogName = 'System'; ProviderName = 'disk', 'stornvme' } -ErrorAction SilentlyContinue |
    ForEach-Object { 'disk_trouble={0:o} {1}' -f $_.TimeCreated.ToUniversalTime(), $_.Message }

Write-Output "failed=$($failed.Count) $($failed -join ',')"
exit [int]($failed.Count -gt 0)
