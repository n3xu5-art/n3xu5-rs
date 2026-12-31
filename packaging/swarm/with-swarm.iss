; "n3xu5 with swarm" for Windows: it carries the two installers, and runs one after the other. So Windows shows two
; programs in its settings, and a person can remove swarm and keep the app.
; windows.ps1 gives Version, Programs, Work, Plain and Dist.
[Setup]
AppId=art.n3xu5.with-swarm
AppName=n3xu5 with swarm
AppVersion={#Version}
AppPublisher=n3xu5
AppPublisherURL=https://n3xu5.art
CreateAppDir=no
Uninstallable=no
InfoBeforeFile=about.txt
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
SetupIconFile=..\desktop\icon.ico
OutputDir={#Dist}
OutputBaseFilename=n3xu5-with-swarm-windows-setup

[Files]
Source: "{#Plain}\n3xu5-windows-setup.exe"; DestDir: "{tmp}"; Flags: ignoreversion deleteafterinstall
Source: "{#Dist}\n3xu5-swarm-windows-setup.exe"; DestDir: "{tmp}"; Flags: ignoreversion deleteafterinstall

[Run]
Filename: "{autopf}\n3xu5\n3xu5.exe"; Description: "Open n3xu5"; Flags: nowait postinstall skipifsilent

[Code]
procedure Install(Name: String);
var
  Code: Integer;
begin
  if not Exec(ExpandConstant('{tmp}\') + Name, '/VERYSILENT /SUPPRESSMSGBOXES /CURRENTUSER', '', SW_HIDE, ewWaitUntilTerminated, Code) or (Code <> 0) then
    RaiseException(Name + ' ended with ' + IntToStr(Code) + '. Close n3xu5, then try again.');
end;

procedure CurStepChanged(Step: TSetupStep);
begin
  if Step = ssPostInstall then
  begin
    Install('n3xu5-windows-setup.exe');
    Install('n3xu5-swarm-windows-setup.exe');
  end;
end;
