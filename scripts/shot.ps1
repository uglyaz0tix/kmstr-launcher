# Headless Edge screenshot of a preview URL.
#   powershell -File scripts/shot.ps1 -Name ready -Query "mock=ready" [-Width 1120] [-Height 700]
param(
    [Parameter(Mandatory = $true)][string]$Name,
    [string]$Query = 'mock=ready',
    [int]$Width = 1120,
    [int]$Height = 700,
    [int]$Scale = 1,
    [string]$Base = 'http://127.0.0.1:4780/index.html'
)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$shots = Join-Path $root 'build\shots'
New-Item -ItemType Directory -Force -Path $shots | Out-Null
$out = Join-Path $shots ($Name + '.png')
$edge = 'C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe'
$profile = Join-Path $env:TEMP ('kmstr-shot-' + $Name)
$url = "$Base`?$Query"
$ErrorActionPreference = 'Continue'
& $edge --headless=new --disable-gpu --no-first-run --hide-scrollbars --force-device-scale-factor=$Scale `
    --user-data-dir="$profile" --window-size="$Width,$Height" --virtual-time-budget=4000 `
    --screenshot="$out" $url 2>$null | Out-Null
$ErrorActionPreference = 'Stop'
if (-not (Test-Path $out)) { throw "no screenshot produced for $Name" }
Get-Item $out | Select-Object Name, Length
