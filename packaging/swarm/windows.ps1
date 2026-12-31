<#
.SYNOPSIS
  Build the swarm add-on for Windows. It needs packaging\desktop\windows.ps1 first.
.DESCRIPTION
  dist-swarm\n3xu5-swarm-windows-setup.exe        the add-on
  dist-swarm\n3xu5-with-swarm-windows-setup.exe   it installs the app, then the add-on. Each of the two goes away alone
.EXAMPLE
  pwsh packaging/swarm/windows.ps1 2027.1.6
#>
param([Parameter(Mandatory)] [string] $Version)
$ErrorActionPreference = 'Stop'
$Root = (Resolve-Path (Join-Path $PSScriptRoot '..\..')).Path
Set-Location $Root
if (-not (Test-Path 'dist\n3xu5-windows-setup.exe')) { throw 'run packaging\desktop\windows.ps1 first' }
$env:N3XU5_APP_VERSION = $Version
$env:CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUSTFLAGS = '-C target-feature=+crt-static'
cargo build --release --locked -p n3xu5-swarm -p n3xu5-swarm-window --target x86_64-pc-windows-msvc
if ($LASTEXITCODE -ne 0) { throw 'the build failed' }
$Work = (New-Item -ItemType Directory -Force 'target\swarm-package').FullName
python packaging\desktop\licences.py "$Work\LICENSES.txt" n3xu5-swarm n3xu5-swarm-window
if ($LASTEXITCODE -ne 0) { throw 'the licence texts were not written' }
$Paper = '{"interface":1,"id":"swarm","name":"swarm","version":"' + $Version + '","window":"n3xu5-swarm-window","helper":"n3xu5-swarm","file":"n3xu5-swarm-windows-setup.exe"}'
[IO.File]::WriteAllText("$Work\addon.json", $Paper)
$Iscc = (Get-Command iscc -ErrorAction SilentlyContinue).Source
if (-not $Iscc) { $Iscc = "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe" }
foreach ($Script in 'swarm.iss', 'with-swarm.iss') {
  & $Iscc "/DVersion=$Version" "/DPrograms=$Root\target\x86_64-pc-windows-msvc\release" "/DWork=$Work" "/DPlain=$Root\dist" "/DDist=$Root\dist-swarm" "$PSScriptRoot\$Script"
  if ($LASTEXITCODE -ne 0) { throw "$Script was not made" }
}
Get-ChildItem dist-swarm
