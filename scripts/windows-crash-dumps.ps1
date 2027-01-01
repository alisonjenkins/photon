# Runs a command, and keeps what is needed to study any program that crashes under it.
#
#   scripts/windows-crash-dumps.ps1 -Folder <new folder> { cargo test ... }
#
# For each crash the folder gets a small dump (every thread's stack, not the program's memory),
# the program and its symbols. Needs an administrator, which GitHub's machines are.
# Exits with the command's own code.
param(
    [Parameter(Mandatory)] [string] $Folder,
    [Parameter(Mandatory, Position = 0)] [scriptblock] $Command
)
$ErrorActionPreference = 'Stop'

$dumps = (New-Item -ItemType Directory -Force $Folder).FullName
$key = 'HKLM:\SOFTWARE\Microsoft\Windows\Windows Error Reporting\LocalDumps'
New-Item -Force $key | Out-Null
Set-ItemProperty $key DumpFolder $dumps -Type ExpandString
Set-ItemProperty $key DumpType 1 -Type DWord
Set-ItemProperty $key DumpCount 10 -Type DWord

# GitHub's runner turns crash reports off, and every program it starts inherits that.
Add-Type -Namespace Photon -Name ErrorMode -MemberDefinition '[DllImport("kernel32.dll")] public static extern uint SetErrorMode(uint mode);'
[Photon.ErrorMode]::SetErrorMode(0) | Out-Null

"processor: $((Get-CimInstance Win32_Processor | Select-Object -First 1).Name)"

$ErrorActionPreference = 'Continue'
& $Command
$code = $LASTEXITCODE
$ErrorActionPreference = 'Stop'

foreach ($dump in Get-ChildItem $dumps -Filter *.dmp) {
    "crash dump: $($dump.Name) $($dump.Length) bytes"
    # Windows names a dump <program>.exe.<process id>.dmp.
    $program = $dump.Name -replace '\.exe\.\d+\.dmp$', ''
    foreach ($name in "$program.exe", "$program.pdb", "$($program -replace '-', '_').pdb") {
        Get-ChildItem target -Recurse -File -Filter $name |
            Select-Object -First 1 |
            Copy-Item -Destination $dumps
    }
}
exit $code
