; The Windows installer of the swarm add-on (Inno Setup). For this user only, as the app.
; windows.ps1 gives Version, Programs, Work, Plain and Dist.
[Setup]
AppId=art.n3xu5.swarm
AppName=n3xu5 swarm
AppVersion={#Version}
AppPublisher=n3xu5
AppPublisherURL=https://n3xu5.art
; The app looks here, beside its own folder.
DefaultDirName={autopf}\n3xu5 swarm
UsePreviousAppDir=no
DisableProgramGroupPage=yes
DisableDirPage=yes
InfoBeforeFile=about.txt
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
SetupIconFile=..\desktop\icon.ico
UninstallDisplayIcon={app}\icon.ico
OutputDir={#Dist}
OutputBaseFilename=n3xu5-swarm-windows-setup

[Files]
Source: "{#Programs}\n3xu5-swarm.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Programs}\n3xu5-swarm.exe"; DestDir: "{app}"; DestName: "n3xu5-swarm-work.exe"; Flags: ignoreversion
Source: "{#Programs}\n3xu5-swarm-window.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Work}\addon.json"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Work}\LICENSES.txt"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\desktop\icon.ico"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\LICENSE-MIT"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\LICENSE-APACHE"; DestDir: "{app}"; Flags: ignoreversion

[Run]
; Windows gives this one fewer rights because of the label. Without the label, it refuses to start.
Filename: "{sys}\icacls.exe"; Parameters: """{app}\n3xu5-swarm-work.exe"" /setintegritylevel low"; Flags: runhidden

[UninstallRun]
Filename: "{sys}\taskkill.exe"; Parameters: "/F /IM n3xu5-swarm-window.exe /IM n3xu5-swarm.exe /IM n3xu5-swarm-work.exe"; Flags: runhidden; RunOnceId: "stop"

[UninstallDelete]
Type: filesandordirs; Name: "{localappdata}\n3xu5-swarm"

[Code]
// An app keeps the helper open, so its file is in use. The app starts it again later.
function PrepareToInstall(var NeedsRestart: Boolean): String;
var
  Code: Integer;
begin
  Exec(ExpandConstant('{sys}\taskkill.exe'), '/F /IM n3xu5-swarm-window.exe /IM n3xu5-swarm.exe /IM n3xu5-swarm-work.exe', '', SW_HIDE, ewWaitUntilTerminated, Code);
  Result := '';
end;
