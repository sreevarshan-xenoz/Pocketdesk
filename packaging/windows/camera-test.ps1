# The phone's camera on Windows 11 for real, without a phone: register the
# DLL, let the server make the camera with a picture of one colour, and open
# it from another program, through Windows' own list and camera service. For
# a throwaway Windows machine or a CI runner, run as an administrator; never
# on a computer you use: it turns the camera on for desktop apps, and leaves
# it on.
#
#   pwsh packaging/windows/camera-test.ps1

$ErrorActionPreference = 'Stop'

$build = [Environment]::OSVersion.Version.Build
Write-Output "Windows build $build"
if ($build -lt 22000) { Write-Output 'It has no virtual cameras'; exit 0 }
$class = 'HKLM:\Software\Classes\CLSID\{A37F980D-BE6E-4863-8D7D-4CBE94F24B9D}'
if (Test-Path $class) { throw 'Pocketdesk is installed here' }

# Built in one go, so that nothing is built twice; then the two programs.
$said = cargo test -p pocketdesk-camera -p pocketdesk-server --lib --no-run 2>&1 | ForEach-Object { "$_" }
if ($LASTEXITCODE -ne 0) { $said; exit 1 }
cargo build -p pocketdesk-camera -p pocketdesk-server --lib
if ($LASTEXITCODE -ne 0) { exit 1 }
function Program([string]$name) {
    $found = $said | Select-String "\((.*$name-[0-9a-f]+\.exe)\)" | Select-Object -First 1
    if (-not $found) { $said; throw "no $name among the tests" }
    (Resolve-Path $found.Matches[0].Groups[1].Value).Path
}
$server = Program 'pocketdesk_server'
$viewer = Program 'pocketdesk_camera'

# Windows Server keeps the camera from everyone until told otherwise:
# Settings, Privacy & security, Camera, and "Let desktop apps...".
foreach ($root in 'HKLM:', 'HKCU:') {
    $consent = "$root\SOFTWARE\Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore\webcam"
    foreach ($key in $consent, "$consent\NonPackaged") {
        if (-not (Test-Path $key)) { New-Item -Force $key | Out-Null }
        Write-Output "$key was '$((Get-ItemProperty $key).Value)'"
        Set-ItemProperty $key -Name Value -Value Allow
    }
}
Get-Service FrameServer, FrameServerMonitor, camsvc -ErrorAction SilentlyContinue | Format-Table Name, Status, StartType | Out-String | Write-Output

# Where the camera service's account may read it, as setup.exe puts it.
$folder = Join-Path $env:ProgramFiles 'Pocketdesk camera test'
$log = Join-Path $env:TEMP 'pocketdesk-camera-test.log'
$began = Get-Date
try {
    New-Item -ItemType Directory -Force $folder | Out-Null
    Copy-Item target/debug/pocketdesk_camera.dll $folder
    New-Item -Force "$class\InprocServer32" -Value (Join-Path $folder 'pocketdesk_camera.dll') | Out-Null
    New-ItemProperty "$class\InprocServer32" -Name ThreadingModel -Value Both | Out-Null

    $env:PD_CAMERA_SECONDS = '40'
    $test = 'phone_camera::node::tests::a_camera_of_one_colour_for_a_while'
    $made = Start-Process $server -ArgumentList '--ignored', '--nocapture', '--exact', $test -PassThru -NoNewWindow -RedirectStandardOutput $log -RedirectStandardError "$log.err"
    $null = $made.Handle # or its exit code is not kept
    & $viewer --ignored --nocapture a_program_finds_the_camera_in_windows_own_list
    $seen = $LASTEXITCODE
    $made.WaitForExit()
    Get-Content $log, "$log.err"
    if ($seen -eq 0 -and $made.ExitCode -eq 0) {
        Write-Output 'A program sees the camera, and its picture.'
        exit 0
    }
    Write-Output "the program exited $seen, the server $($made.ExitCode)"
    Get-WinEvent -ListLog '*FrameServer*', '*MF-FrameServer*' -ErrorAction SilentlyContinue | ForEach-Object {
        Get-WinEvent -FilterHashtable @{ LogName = $_.LogName; StartTime = $began } -MaxEvents 20 -ErrorAction SilentlyContinue
    } | Format-List TimeCreated, Message | Out-String | Write-Output
    exit 1
} finally {
    Remove-Item -Recurse -Force $class -ErrorAction SilentlyContinue
    Remove-Item -Recurse -Force $folder -ErrorAction SilentlyContinue
}
