# Empaquette Plume pour Windows x64 : dist/Plume-<version>-windows-x64.zip avec plume.exe (icône
# intégrée par build.rs), LICENSE, NOTICE et, s'il existe, THIRD_PARTY_LICENSES (généré par la CI).
# Usage (PowerShell, à la racine ou ailleurs) : scripts/package-windows.ps1
$ErrorActionPreference = 'Stop'
Set-Location (Join-Path $PSScriptRoot '..')

$version = (Select-String -Path Cargo.toml -Pattern '^version = "(.*)"' | Select-Object -First 1).Matches[0].Groups[1].Value
if (-not $version) { throw 'package-windows : version introuvable dans Cargo.toml' }

$target = 'x86_64-pc-windows-msvc'
cargo build --release --locked --target $target
if ($LASTEXITCODE -ne 0) { throw 'package-windows : cargo build a échoué' }

$stage = 'target/package/windows'
if (Test-Path $stage) { Remove-Item -Recurse -Force $stage }
New-Item -ItemType Directory -Force -Path $stage, 'dist' | Out-Null
Copy-Item "target/$target/release/plume.exe", LICENSE, NOTICE -Destination $stage
if (Test-Path THIRD_PARTY_LICENSES) {
    Copy-Item THIRD_PARTY_LICENSES -Destination $stage
} else {
    Write-Warning 'package-windows : THIRD_PARTY_LICENSES absent (généré par la CI avec cargo-about), non inclus'
}

$zip = "dist/Plume-$version-windows-x64.zip"
if (Test-Path $zip) { Remove-Item -Force $zip }
Compress-Archive -Path "$stage/*" -DestinationPath $zip
Write-Output $zip
