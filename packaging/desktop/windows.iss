; The Windows installer (Inno Setup). For this user only, so it asks for no administrator.
; windows.ps1 gives Version, Program (the built app) and Dist.
[Setup]
AppId=art.n3xu5.desktop
AppName=n3xu5
AppVersion={#Version}
AppPublisher=n3xu5
AppPublisherURL=https://n3xu5.art
DefaultDirName={autopf}\n3xu5
DisableProgramGroupPage=yes
DisableDirPage=yes
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
SetupIconFile=icon.ico
UninstallDisplayIcon={app}\icon.ico
CloseApplications=yes
OutputDir={#Dist}
OutputBaseFilename=n3xu5-windows-setup

[Files]
Source: "{#Program}"; DestDir: "{app}"; DestName: "n3xu5.exe"; Flags: ignoreversion
Source: "icon.ico"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\LICENSE-MIT"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\LICENSE-APACHE"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\target\LICENSES.txt"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\n3xu5"; Filename: "{app}\n3xu5.exe"; IconFilename: "{app}\icon.ico"

[Run]
Filename: "{app}\n3xu5.exe"; Description: "Open n3xu5"; Flags: nowait postinstall skipifsilent
