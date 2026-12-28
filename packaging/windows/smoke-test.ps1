# Install Pocketdesk with its setup.exe, check what it made, uninstall it,
# and check that all of it went (BH1). For a throwaway Windows machine or a
# CI runner, run as an administrator; never on a computer whose Pocketdesk
# you use, since it installs over it and uninstalls it.
#
#   pwsh packaging/windows/smoke-test.ps1 release/pocketdesk-<version>-windows-x86_64-setup.exe

param([Parameter(Mandatory)][string]$Setup)
$ErrorActionPreference = 'Stop'

$app = Join-Path $env:ProgramFiles 'Pocketdesk'
$shortcut = Join-Path $env:ProgramData 'Microsoft\Windows\Start Menu\Programs\Pocketdesk.lnk'
$uninstallKey = 'HKLM:\Software\Microsoft\Windows\CurrentVersion\Uninstall\{8D3F6C2E-5B1A-4E7C-9A2F-3C6D1E8B4A70}_is1'
$cameraClass = 'HKLM:\Software\Classes\CLSID\{A37F980D-BE6E-4863-8D7D-4CBE94F24B9D}'
$schtasks = Join-Path $env:SystemRoot 'System32\schtasks.exe'
$failures = @()

function Check([bool]$ok, [string]$what) {
    if ($ok) { Write-Output "ok    $what" } else { Write-Output "FAIL  $what"; $script:failures += $what }
}
function OnPath { ([Environment]::GetEnvironmentVariable('Path', 'Machine') -split ';') -contains $app }
function HasTask { & $schtasks /Query /TN Pocketdesk *> $null; $LASTEXITCODE -eq 0 }
function RuleCount { @(Get-NetFirewallRule -Group 'Pocketdesk' -ErrorAction SilentlyContinue).Count }

# Install, with the tasks that need no network (not FFmpeg).
$log = Join-Path $env:TEMP 'pocketdesk-setup.log'
$p = Start-Process $Setup -ArgumentList '/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART', '/TASKS=autostart,addtopath', "/LOG=$log" -Wait -PassThru
Check ($p.ExitCode -eq 0) "setup exited 0 (it exited $($p.ExitCode))"
foreach ($file in 'pocketdesk.exe', 'pocketdesk-app.exe', 'pocketdesk-tray.exe', 'pocketdesk.ico', 'unins000.exe') {
    Check (Test-Path (Join-Path $app $file)) "installed $file"
}
Check (Test-Path $shortcut) 'a Start menu entry'
$camera = Get-ItemProperty "$cameraClass\InprocServer32" -ErrorAction SilentlyContinue
$cameraDll = $camera.'(default)'
Check ($cameraDll -like (Join-Path $env:ProgramFiles 'Pocketdesk\camera\pocketdesk_camera-*.dll')) "the camera's class ($cameraDll)"
Check ($cameraDll -and (Test-Path $cameraDll)) "the camera's DLL is there"
Check ($camera.ThreadingModel -eq 'Both') "the camera's threading model"
# Made by COM as Windows' camera service makes it, in a process of its own:
# one that holds the DLL would keep the upgrade from replacing it.
$made = & (Get-Process -Id $PID).Path -NoProfile -Command {
    $class = [Type]::GetTypeFromCLSID([Guid]'A37F980D-BE6E-4863-8D7D-4CBE94F24B9D')
    try { [Activator]::CreateInstance($class).GetType().Name } catch { $_.Exception.GetBaseException().Message }
}
Check ($made -eq '__ComObject') "COM makes the camera's source ($made)"
Check (Test-Path $uninstallKey) 'an Apps & features entry'
Check (OnPath) 'Pocketdesk on the system PATH'
Check (HasTask) 'the logon task'
Check ((RuleCount) -gt 0) "the firewall rules ($(RuleCount))"
$version = & (Join-Path $app 'pocketdesk.exe') --version
Check ($LASTEXITCODE -eq 0) "pocketdesk --version runs ($version)"

# Pocketdesk's processes running from the install folder, for the log.
function ShowProcesses([string]$when) {
    $running = @(Get-Process -ErrorAction SilentlyContinue | Where-Object { $_.Path -and $_.Path.StartsWith($app, [StringComparison]::OrdinalIgnoreCase) })
    Write-Output "      $when`: $($running.Count) Pocketdesk process(es) running from $app"
    foreach ($proc in $running) { Write-Output "        $($proc.Name) (pid $($proc.Id), started $($proc.StartTime.ToString('HH:mm:ss')))" }
}
ShowProcesses 'before upgrading'

# Upgrade: the same setup again, over the running server the logon task
# started. Every file must be replaced now, none left for a restart.
$upgradeLog = Join-Path $env:TEMP 'pocketdesk-upgrade.log'
$p = Start-Process $Setup -ArgumentList '/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART', '/TASKS=autostart,addtopath', "/LOG=$upgradeLog" -Wait -PassThru
Check ($p.ExitCode -eq 0) "upgrade exited 0 (it exited $($p.ExitCode))"
$upgradeText = if (Test-Path $upgradeLog) { Get-Content $upgradeLog -Raw } else { '' }
$inUse = @(Select-String -Path $upgradeLog -Pattern 'in use|replace on restart|RestartReplace' -ErrorAction SilentlyContinue)
Check ($inUse.Count -eq 0) "upgrade replaced every file at once ($($inUse.Count) left for a restart)"
foreach ($line in $inUse) { Write-Output "      | $($line.Line)" }
Check ($upgradeText -match 'Need to restart Windows\? No') 'upgrade needs no restart'
$version = & (Join-Path $app 'pocketdesk.exe') --version
Check ($LASTEXITCODE -eq 0) "pocketdesk --version runs after the upgrade ($version)"

# The camera's DLL has a new name each time; the old one goes.
$newDll = (Get-ItemProperty "$cameraClass\InprocServer32" -ErrorAction SilentlyContinue).'(default)'
Check ($newDll -ne $cameraDll -and (Test-Path $newDll)) "a new camera DLL ($newDll)"
Check (-not (Test-Path $cameraDll)) 'removed the old camera DLL'

ShowProcesses 'before uninstalling'

# Uninstall. The uninstaller copies itself to TEMP and exits at once, so wait
# for its work (the folder's files) to go, for up to two minutes.
$uninstallLog = Join-Path $env:TEMP 'pocketdesk-uninstall.log'
Start-Process (Join-Path $app 'unins000.exe') -ArgumentList '/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART', "/LOG=$uninstallLog" -Wait
$deadline = (Get-Date).AddMinutes(2)
while ((Test-Path (Join-Path $app 'pocketdesk.exe')) -and (Get-Date) -lt $deadline) { Start-Sleep -Seconds 2 }
while ((Test-Path $uninstallKey) -and (Get-Date) -lt $deadline) { Start-Sleep -Seconds 2 }
$filesGone = -not (Test-Path (Join-Path $app 'pocketdesk.exe'))
Check $filesGone 'uninstalled the files'
if (-not $filesGone) {
    ShowProcesses 'after uninstalling'
    Write-Output "      left in $app`: $((Get-ChildItem $app -ErrorAction SilentlyContinue).Name -join ', ')"
    if (Test-Path $uninstallLog) { Get-Content $uninstallLog -Tail 40 | ForEach-Object { "      | $_" } }
}
Check (-not (Test-Path $shortcut)) 'removed the Start menu entry'
Check (-not (Test-Path $uninstallKey)) 'removed the Apps & features entry'
Check (-not (Test-Path $cameraClass)) "removed the camera's class"
Check (-not (Test-Path $newDll)) "removed the camera's DLL"
Check (-not (OnPath)) 'took Pocketdesk off PATH'
Check (-not (HasTask)) 'removed the logon task'
Check ((RuleCount) -eq 0) 'removed the firewall rules'

if ($failures.Count -gt 0) {
    Write-Output "--- setup log ---"
    if (Test-Path $log) { Get-Content $log -Tail 80 }
    Write-Output "$($failures.Count) check(s) failed"
    exit 1
}
Write-Output 'The installer installs and uninstalls cleanly.'
# Exit with our own verdict: the last native command (schtasks /Query, for a
# task that is rightly gone) leaves LASTEXITCODE at 1, and the CI step would
# report that.
exit 0
