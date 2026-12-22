# Packages the Windows CLI the way a release ships it: poo-<target>.zip holding poo.exe,
# README.md and LICENSE. Used by release.yml, and by ci.yml as its dry run.
#   scripts/package-windows.ps1 -Version 1.2.3 [-Target x86_64-pc-windows-msvc] [-Out dist]
# Build first: cargo build --release --target <target>, with RUSTFLAGS=-C target-feature=+crt-static
# so poo.exe needs no Visual C++ runtime.
param(
    [Parameter(Mandatory)][string]$Version,
    [string]$Target = 'x86_64-pc-windows-msvc',
    [string]$Out = '.'
)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$exe = Join-Path $root "target\$Target\release\poo.exe"
$said = & $exe --version
if ($said -ne "poo $Version") { throw "$exe says '$said', not 'poo $Version'" }
# Linked statically: no import of the Visual C++ runtime (vcruntime140.dll).
if ([Text.Encoding]::ASCII.GetString([IO.File]::ReadAllBytes($exe)) -match 'VCRUNTIME140\.dll') {
    throw "$exe needs the Visual C++ runtime: build with RUSTFLAGS=-C target-feature=+crt-static"
}
$stage = Join-Path ([IO.Path]::GetTempPath()) "poo-package-$PID"
Remove-Item -Recurse -Force $stage -ErrorAction SilentlyContinue
New-Item -ItemType Directory "$stage\poo" | Out-Null
Copy-Item $exe, (Join-Path $root 'README.md'), (Join-Path $root 'LICENSE') "$stage\poo"
New-Item -ItemType Directory -Force $Out | Out-Null
$zip = Join-Path (Resolve-Path $Out) "poo-$Target.zip"
Remove-Item -Force $zip -ErrorAction SilentlyContinue
Compress-Archive -Path "$stage\poo" -DestinationPath $zip
Remove-Item -Recurse -Force $stage
Write-Output $zip
