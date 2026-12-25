#ifndef AppVersion
  #error Use scripts/build-installer.ps1 to supply the workspace version.
#endif
#define StageDir "..\..\dist\racc-connect-" + AppVersion + "-windows-x64"

[Setup]
AppId={{68B93016-5484-5EA1-A135-EC4E91799F95}
AppName=Racc Connect
AppVersion={#AppVersion}
AppPublisher=Racc Connect (unsigned personal build)
DefaultDirName={autopf}\Racc Connect
DefaultGroupName=Racc Connect
DisableProgramGroupPage=yes
PrivilegesRequired=admin
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
DisableDirPage=yes
UsePreviousAppDir=no
SetupIconFile=..\..\assets\icons\racc-connect.ico
OutputDir=..\..\dist
OutputBaseFilename=racc-connect-{#AppVersion}-setup-windows-x64
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
UninstallDisplayIcon={app}\racc-app.exe

[Tasks]
Name: "desktopicon"; Description: "Create a desktop shortcut"; GroupDescription: "Additional icons:"

[Files]
Source: "{#StageDir}\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs createallsubdirs

[Icons]
Name: "{group}\Racc Connect"; Filename: "{app}\racc-app.exe"
Name: "{autodesktop}\Racc Connect"; Filename: "{app}\racc-app.exe"; Tasks: desktopicon

[Run]
Filename: "{app}\racc-app.exe"; Description: "Launch Racc Connect"; Flags: postinstall nowait skipifsilent

[UninstallRun]
Filename: "{sys}\WindowsPowerShell\v1.0\powershell.exe"; Parameters: "-NoProfile -ExecutionPolicy Bypass -File ""{app}\scripts\firewall-rules-remove.ps1"""; RunOnceId: "firewall-rules-remove"; Flags: runhidden waituntilterminated
Filename: "{sys}\WindowsPowerShell\v1.0\powershell.exe"; Parameters: "-NoProfile -ExecutionPolicy Bypass -File ""{app}\scripts\uninstall-service.ps1"""; RunOnceId: "uninstall-service"; Flags: runhidden waituntilterminated
Filename: "{sys}\WindowsPowerShell\v1.0\powershell.exe"; Parameters: "-NoProfile -ExecutionPolicy Bypass -File ""{app}\scripts\remove-app-autostart.ps1"""; RunOnceId: "remove-app-autostart"; Flags: runhidden waituntilterminated

[Code]
procedure RunRequired(const Description, Parameters: String);
var
  ResultCode: Integer;
begin
  WizardForm.StatusLabel.Caption := Description;
  if not Exec(ExpandConstant('{sys}\WindowsPowerShell\v1.0\powershell.exe'),
      '-NoLogo -NoProfile -NonInteractive -ExecutionPolicy Bypass ' + Parameters,
      ExpandConstant('{app}'), SW_HIDE, ewWaitUntilTerminated, ResultCode) then
    RaiseException(Description + ' failed to start: ' + SysErrorMessage(ResultCode));
  if ResultCode <> 0 then
    RaiseException(Description + ' failed with exit code ' + IntToStr(ResultCode) + '.');
end;

procedure CurStepChanged(CurStep: TSetupStep);
begin
  if CurStep = ssPostInstall then begin
    RunRequired('Configuring Tailscale firewall rules',
      ExpandConstant('-File "{app}\scripts\firewall-rules.ps1" --agent-path "{app}\racc-host-agent.exe" --app-path "{app}\racc-app.exe"'));
    RunRequired('Registering the host service',
      ExpandConstant('-File "{app}\scripts\install-service.ps1" --binary-path "{app}\racc-host-agent.exe"'));
    RunRequired('Starting the host service',
      '-Command "Start-Service -Name RaccConnectHost -ErrorAction Stop"');
  end;
end;
