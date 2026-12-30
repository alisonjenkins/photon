# Runs at every logon, on the real desktop: does the job on the stick labelled
# PHOTONJOB, writes what happened to its results folder, and turns the machine off.
$ErrorActionPreference = 'Stop'
$stick = $null
foreach ($try in 1..60) {
    $stick = Get-Volume -FileSystemLabel PHOTONJOB -ErrorAction SilentlyContinue | Where-Object DriveLetter
    if ($stick) { break }
    Start-Sleep -Seconds 1
}
# No job: somebody is looking around, so leave the machine on.
if (-not $stick) { exit 0 }

$root = "$($stick.DriveLetter):"
$results = "$root\results"
New-Item -ItemType Directory -Force $results | Out-Null
$env:PHOTON_RESULTS = $results
$job = Start-Process powershell.exe -PassThru -Wait -WindowStyle Hidden -WorkingDirectory "$root\" `
    -ArgumentList '-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', "$root\job.ps1" `
    -RedirectStandardOutput "$results\job.log" -RedirectStandardError "$results\job.err"
Set-Content -Path "$results\exit" -Value $job.ExitCode -NoNewline
Write-VolumeCache -DriveLetter $stick.DriveLetter -ErrorAction SilentlyContinue
if (-not (Test-Path "$root\stay-on")) { shutdown.exe /s /t 0 }
