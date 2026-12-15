[Setup]
AppId=org.sondle.desktop
AppName=Sondle
AppVersion={#Version}
AppPublisher=Sondle
SetupIconFile={#BrandIcon}
AppPublisherURL=https://github.com/anurag-05-cmd/sondle
DefaultDirName={localappdata}\Programs\Sondle
PrivilegesRequired=lowest
ArchitecturesAllowed=x64os
ArchitecturesInstallIn64BitMode=x64os
MinVersion=10.0
WizardStyle=modern
DisableProgramGroupPage=yes
DisableWelcomePage=no
DisableDirPage=yes
OutputBaseFilename=Sondle-Setup-x64
Compression=lzma2/max
SolidCompression=yes
CloseApplications=yes
RestartApplications=no
UninstallDisplayIcon={app}\sondle.exe
[Messages]
WelcomeLabel1=Welcome to Sondle
WelcomeLabel2=Your music, in one place.%n%nSetup installs the player and its audio tools for your Windows account. Your local library and settings stay in place when you upgrade.
[Tasks]
Name: "desktop"; Description: "Create a desktop shortcut"; Flags: unchecked
[Files]
Source: "{#Payload}\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs
[Icons]
Name: "{userprograms}\Sondle"; Filename: "{app}\sondle.exe"; IconFilename: "{app}\sondle.exe"
Name: "{userdesktop}\Sondle"; Filename: "{app}\sondle.exe"; IconFilename: "{app}\sondle.exe"; Tasks: desktop
[Run]
Filename: "{app}\sondle.exe"; Description: "Open Sondle"; Flags: nowait postinstall skipifsilent
[Code]
procedure CurUninstallStepChanged(Step: TUninstallStep);
var
  Data: String;
begin
  if Step <> usPostUninstall then exit;
  if UninstallSilent then exit;
  Data := ExpandConstant('{localappdata}\Sondle\');
  if MsgBox('Remove local Sondle library, preferences and session files too? This cannot be undone. Cloud data and your audio files are unaffected.', mbConfirmation, MB_YESNO or MB_DEFBUTTON2) = IDYES then begin
    DeleteFile(Data + 'library.json');
    DeleteFile(Data + 'session.json');
    DeleteFile(Data + 'sync.json');
    DeleteFile(Data + 'account.bin');
    DeleteFile(Data + 'updates.json');
    RemoveDir(Data);
  end;
end;
