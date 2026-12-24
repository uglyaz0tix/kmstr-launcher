# Builds the launcher (release) and drops the exe into dist\.
#   powershell -ExecutionPolicy Bypass -File scripts\build.ps1
#   powershell -ExecutionPolicy Bypass -File scripts\build.ps1 -Vendor   # rebuild embedded jars first
#   powershell -ExecutionPolicy Bypass -File scripts\build.ps1 -Vendor -SkipPayload
#
# -Vendor recompiles KmstrPatcher and, unless -SkipPayload is given, refreshes
# vendor\kmstr-payload.jar from the client's work\kmstr-official.jar.
#
# Toolchain: Rust (stable-x86_64-pc-windows-gnu) + MinGW bin on PATH. Override
# the locations with KMSTR_CARGO_BIN / KMSTR_MINGW_BIN when they live elsewhere.
param(
    [switch]$Vendor,
    [switch]$SkipPayload,
    [switch]$Debug
)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$cargoBin = if ($env:KMSTR_CARGO_BIN) { $env:KMSTR_CARGO_BIN } else { Join-Path $env:USERPROFILE '.cargo\bin' }
$mingwBin = if ($env:KMSTR_MINGW_BIN) { $env:KMSTR_MINGW_BIN } else { Join-Path $env:USERPROFILE 'scoop\apps\mingw\current\bin' }
$env:Path = "$cargoBin;$mingwBin;$env:Path"
$env:CARGO_TERM_COLOR = 'never'

if ($Vendor) {
    $args2 = @()
    if ($SkipPayload) { $args2 += '-SkipPayload' }
    & (Join-Path $PSScriptRoot 'build-vendor.ps1') @args2
    if ($LASTEXITCODE -ne 0) { throw 'vendor build failed' }
}

$crate = Join-Path $root 'src-tauri'
$log = Join-Path $root 'build\cargo-build.log'

Push-Location $crate
# cargo writes progress to stderr; with EAP=Stop PowerShell 5.1 would turn
# that into a terminating NativeCommandError, so relax it for the call and
# rely on $LASTEXITCODE instead.
$previousEap = $ErrorActionPreference
$ErrorActionPreference = 'Continue'
try {
    if ($Debug) {
        & cargo build 2>&1 | ForEach-Object { "$_" } | Tee-Object -FilePath $log | Out-Null
    } else {
        & cargo build --release 2>&1 | ForEach-Object { "$_" } | Tee-Object -FilePath $log | Out-Null
    }
    $code = $LASTEXITCODE
} finally {
    $ErrorActionPreference = $previousEap
    Pop-Location
}
if ($code -ne 0) {
    Get-Content $log -Tail 25
    throw "cargo build failed (full log: $log)"
}

$profileDir = if ($Debug) { 'debug' } else { 'release' }
$built = Join-Path $crate "target\$profileDir\kmstr-launcher.exe"
$dist = Join-Path $root 'dist'
New-Item -ItemType Directory -Force -Path $dist | Out-Null
$target = Join-Path $dist 'kamasutra.exe'
Copy-Item $built $target -Force
# WebView2Loader.dll is embedded in the exe (vendored webview2-com-sys unpacks
# it to %LOCALAPPDATA%\net.kmstr.launcher\runtime at first use), so no DLL
# needs to sit next to the exe any more. Drop a stale copy from older builds.
$oldLoader = Join-Path $dist 'WebView2Loader.dll'
if (Test-Path $oldLoader) { Remove-Item $oldLoader -Force }

$exe = Get-Item $target
"built {0}  ({1:N1} MB)  {2}" -f $exe.FullName, ($exe.Length / 1MB), $exe.LastWriteTime.ToString('yyyy-MM-dd HH:mm:ss')
