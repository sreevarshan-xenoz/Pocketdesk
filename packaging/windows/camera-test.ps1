# The phone's camera on Windows 11 for real, without a phone: register the
# DLL, let the server make the camera with a picture of one colour, and open
# it from another program, through Windows' own list and camera service. For
# a throwaway Windows machine or a CI runner, run as an administrator after
# `cargo test --workspace --no-run` and `cargo build -p pocketdesk-camera`;
# never on a computer whose Pocketdesk you use.
#
#   pwsh packaging/windows/camera-test.ps1

param([string]$Dll = 'target/debug/pocketdesk_camera.dll')
$ErrorActionPreference = 'Stop'

$build = [Environment]::OSVersion.Version.Build
if ($build -lt 22000) { Write-Output "Windows build $build has no virtual cameras"; exit 0 }

# Where the camera service's account may read it, as setup.exe puts it.
$folder = Join-Path $env:ProgramFiles 'Pocketdesk camera test'
$class = 'HKLM:\Software\Classes\CLSID\{A37F980D-BE6E-4863-8D7D-4CBE94F24B9D}'
if (Test-Path $class) { throw 'Pocketdesk is installed here' }
$log = Join-Path $env:TEMP 'pocketdesk-camera-test.log'
try {
    New-Item -ItemType Directory -Force $folder | Out-Null
    Copy-Item $Dll (Join-Path $folder 'pocketdesk_camera.dll')
    New-Item -Force "$class\InprocServer32" -Value (Join-Path $folder 'pocketdesk_camera.dll') | Out-Null
    New-ItemProperty "$class\InprocServer32" -Name ThreadingModel -Value Both | Out-Null

    $env:PD_CAMERA_SECONDS = '45'
    $server = Start-Process cargo -ArgumentList 'test', '-p', 'pocketdesk-server', '--lib', '--', '--ignored', '--nocapture', '--exact', 'phone_camera::node::tests::a_camera_of_one_colour_for_a_while' -PassThru -NoNewWindow -RedirectStandardOutput $log -RedirectStandardError "$log.err"
    $null = $server.Handle # or its exit code is not kept
    cargo test -p pocketdesk-camera -- --ignored --nocapture a_program_finds_the_camera_in_windows_own_list
    $seen = $LASTEXITCODE
    $server.WaitForExit()
    Get-Content $log, "$log.err" -Tail 30
    if ($seen -ne 0 -or $server.ExitCode -ne 0) {
        Write-Output "the program exited $seen, the server $($server.ExitCode)"
        exit 1
    }
    Write-Output 'A program sees the camera, and its picture.'
    exit 0
} finally {
    Remove-Item -Recurse -Force $class -ErrorAction SilentlyContinue
    Remove-Item -Recurse -Force $folder -ErrorAction SilentlyContinue
}
