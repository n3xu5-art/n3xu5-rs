<#
.SYNOPSIS
  Build the Windows download: dist\n3xu5-windows-setup.exe, an installer for this user only.
.DESCRIPTION
  It is made for x64, which Windows 11 on ARM runs too. It has no signature, because one costs money and needs a
  legal name, so Windows asks its owner before it runs the installer.
.EXAMPLE
  pwsh packaging/desktop/windows.ps1 2026.12.30
#>
param([Parameter(Mandatory)] [string] $Version)
$ErrorActionPreference = 'Stop'
$Root = (Resolve-Path (Join-Path $PSScriptRoot '..\..')).Path
Set-Location $Root
$env:N3XU5_APP_VERSION = $Version
# The C runtime goes inside, so a clean Windows needs nothing more.
$env:CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUSTFLAGS = '-C target-feature=+crt-static'
cargo build --release --locked -p n3xu5-app --target x86_64-pc-windows-msvc
if ($LASTEXITCODE -ne 0) { throw 'the build failed' }
python "$PSScriptRoot\licences.py" "$Root\target\LICENSES.txt"
if ($LASTEXITCODE -ne 0) { throw 'the licence texts were not written' }
$Iscc = (Get-Command iscc -ErrorAction SilentlyContinue).Source
if (-not $Iscc) { $Iscc = "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe" }
& $Iscc "/DVersion=$Version" "/DProgram=$Root\target\x86_64-pc-windows-msvc\release\n3xu5-app.exe" "/DDist=$Root\dist" "$PSScriptRoot\windows.iss"
if ($LASTEXITCODE -ne 0) { throw 'the installer was not made' }
Get-ChildItem dist
