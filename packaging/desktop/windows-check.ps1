<#
.SYNOPSIS
  Try the Windows download as a person does, on a machine that did not build it: install it, open what is in the
  Start menu, and ask the window for its words through the interface that a screen reader uses.
.DESCRIPTION
  It does not try the warning about an app with no signature: only a person can press Run anyway.
.EXAMPLE
  pwsh packaging/desktop/windows-check.ps1 <folder of downloads> <folder for pictures>
#>
param([Parameter(Mandatory)] [string] $Downloads, [Parameter(Mandatory)] [string] $Pictures)
$ErrorActionPreference = 'Stop'
$Pictures = (New-Item -ItemType Directory -Force $Pictures).FullName
$env:N3XU5_KEEP = 'files'
$Setup = (Get-Item (Join-Path $Downloads 'n3xu5-*-windows-setup.exe')).FullName
$Done = Start-Process $Setup '/VERYSILENT', '/SUPPRESSMSGBOXES', '/CURRENTUSER' -Wait -PassThru
if ($Done.ExitCode -ne 0) { throw "the installer ended with $($Done.ExitCode)" }
$Shortcut = Join-Path ([Environment]::GetFolderPath('Programs')) 'n3xu5.lnk'
if (-not (Test-Path $Shortcut)) { throw 'n3xu5 is not in the Start menu' }
$App = Start-Process (New-Object -ComObject WScript.Shell).CreateShortcut($Shortcut).TargetPath -PassThru

Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes, System.Windows.Forms, System.Drawing
$Said = @()
foreach ($i in 1..30) {
  Start-Sleep 2
  $App.Refresh()
  if ($App.HasExited) { throw "n3xu5 stopped with $($App.ExitCode)" }
  if ($App.MainWindowHandle -eq 0) { continue }
  $Window = [System.Windows.Automation.AutomationElement]::FromHandle($App.MainWindowHandle)
  $All = $Window.FindAll('Descendants', [System.Windows.Automation.Condition]::TrueCondition)
  $Said = @($All | ForEach-Object { $_.Current.Name } | Where-Object { $_ })
  if ($Said -contains 'Sign in') { break }
}
$Screen = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
$Picture = [System.Drawing.Bitmap]::new($Screen.Width, $Screen.Height)
[System.Drawing.Graphics]::FromImage($Picture).CopyFromScreen(0, 0, 0, 0, $Picture.Size)
$Picture.Save((Join-Path $Pictures 'windows.png'))
Write-Output "The window says: $($Said -join ' | ')"
if ($Said -notcontains 'Sign in') { throw 'the window does not say Sign in' }
Stop-Process $App
Write-Output 'ok: n3xu5 installed and opened'
