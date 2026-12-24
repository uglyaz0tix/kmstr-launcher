# Rebuilds src-tauri/vendor/kmstr-patcher.jar:
#   tiny-remapper fat jar (carries ASM) + the compiled KmstrPatcher.
# The payload jar (vendor/kmstr-payload.jar, the remapped client classes and
# UI resources) is refreshed from the client build at the same time whenever
# work\kmstr-official.jar exists. Pass -SkipPayload to rebuild only the patcher.
#   powershell -File scripts\build-vendor.ps1 [-SkipPayload]
# Client dir:  KMSTR_CLIENT_DIR  (default %USERPROFILE%\kmstr-client)
# JDK:         KMSTR_JDK         (default: newest Eclipse Adoptium / Java / Microsoft JDK found)
param([switch]$SkipPayload)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$client = if ($env:KMSTR_CLIENT_DIR) { $env:KMSTR_CLIENT_DIR } else { Join-Path $env:USERPROFILE 'kmstr-client' }

function Find-Jdk {
    if ($env:KMSTR_JDK) { return $env:KMSTR_JDK }
    $roots = @(
        'C:\Program Files\Eclipse Adoptium',
        'C:\Program Files\Java',
        'C:\Program Files\Microsoft',
        'C:\Program Files\Zulu',
        'C:\Program Files\BellSoft',
        (Join-Path $env:USERPROFILE 'scoop\apps\openjdk\current')
    )
    foreach ($r in $roots) {
        if (-not (Test-Path $r)) { continue }
        $hit = Get-ChildItem $r -Directory -ErrorAction SilentlyContinue |
            Where-Object { Test-Path (Join-Path $_.FullName 'bin\javac.exe') } |
            Sort-Object Name -Descending | Select-Object -First 1
        if ($hit) { return $hit.FullName }
        if (Test-Path (Join-Path $r 'bin\javac.exe')) { return $r }
    }
    return $null
}

$jdk = Find-Jdk
if (-not $jdk) { throw 'JDK not found: set KMSTR_JDK to a JDK 17+ folder' }
$javac = Join-Path $jdk 'bin\javac.exe'
$jar = Join-Path $jdk 'bin\jar.exe'
$tr = Join-Path $client 'libs\tiny-remapper-0.10.4-fat.jar'
$out = Join-Path $root 'build\patcher'
$vendor = Join-Path $root 'src-tauri\vendor'

if (-not (Test-Path $javac)) { throw "javac not found: $javac" }
if (-not (Test-Path $tr)) { throw "tiny-remapper not found: $tr" }

Remove-Item -Recurse -Force $out -ErrorAction SilentlyContinue
New-Item -ItemType Directory -Force -Path $out, $vendor | Out-Null

& $javac -encoding UTF-8 -nowarn -cp $tr -d $out (Join-Path $root 'tools\java\KmstrPatcher.java')
if ($LASTEXITCODE -ne 0) { throw 'patcher compile failed' }

Copy-Item $tr (Join-Path $vendor 'kmstr-patcher.jar') -Force
& $jar uf (Join-Path $vendor 'kmstr-patcher.jar') -C $out .
if ($LASTEXITCODE -ne 0) { throw 'patcher packaging failed' }

if (-not $SkipPayload) {
    $official = Join-Path $client 'work\kmstr-official.jar'
    if (Test-Path $official) {
        $src = Get-Item $official
        $dst = Join-Path $vendor 'kmstr-payload.jar'
        $same = (Test-Path $dst) -and ((Get-FileHash $official -Algorithm SHA1).Hash -eq (Get-FileHash $dst -Algorithm SHA1).Hash)
        Copy-Item $official $dst -Force
        if ($same) { "payload unchanged ({0:N0} bytes, {1})" -f $src.Length, $src.LastWriteTime.ToString('HH:mm') }
        else { "payload updated from {0} ({1:N0} bytes, {2})" -f $src.FullName, $src.Length, $src.LastWriteTime.ToString('HH:mm') }
        "note: at runtime the launcher prefers the client build (clientDir\work\kmstr-official.jar) over this embedded fallback copy"
    } else {
        "payload not found at $official - keeping the current vendor\kmstr-payload.jar"
    }
}

Get-ChildItem $vendor | Select-Object Name, Length
