@echo off
rem Runs once as SYSTEM while Windows installs: leaves a machine that logs on by
rem itself, never sleeps, never updates, and runs the job on the stick it is given.
mkdir C:\photon
copy /y "%~dp0runner.ps1" C:\photon\runner.ps1
reg add HKLM\Software\Microsoft\Windows\CurrentVersion\Run /v PhotonRunner /t REG_SZ /d "powershell.exe -NoProfile -ExecutionPolicy Bypass -WindowStyle Hidden -File C:\photon\runner.ps1" /f
reg add HKLM\Software\Policies\Microsoft\Windows\WindowsUpdate\AU /v NoAutoUpdate /t REG_DWORD /d 1 /f
reg add HKLM\Software\Policies\Microsoft\Windows\OOBE /v DisablePrivacyExperience /t REG_DWORD /d 1 /f
reg add HKLM\Software\Microsoft\Windows\CurrentVersion\Policies\System /v EnableFirstLogonAnimation /t REG_DWORD /d 0 /f
powercfg /hibernate off
powercfg /change standby-timeout-ac 0
powercfg /change monitor-timeout-ac 0
net accounts /maxpwage:unlimited
exit /b 0
