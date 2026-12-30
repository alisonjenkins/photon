# The first job: proves the runner works and records which Windows this is.
$ErrorActionPreference = 'Stop'
Get-ItemProperty 'HKLM:\Software\Microsoft\Windows NT\CurrentVersion' |
    Select-Object ProductName, EditionID, DisplayVersion, CurrentBuild, UBR | Format-List
Get-CimInstance Win32_VideoController | Select-Object Name, CurrentHorizontalResolution, CurrentVerticalResolution | Format-List
Get-CimInstance Win32_SoundDevice | Select-Object Name, Status | Format-List
# Windows goes on setting itself up after the first logon; let it settle into the base image.
Start-Sleep -Seconds 180
