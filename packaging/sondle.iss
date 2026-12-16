[Setup]
AppId=org.sondle.desktop
AppName=Sondle
AppVersion={#Version}
AppVerName=Sondle {#Version}
AppUpdatesURL=https://github.com/anurag-05-cmd/sondle/releases/latest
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
WelcomeLabel2=This setup installs or updates Sondle {#Version}. Close both players before continuing.%n%nYour library and settings stay in place. If you used Sondle InnerTube, open Sondle after setup and check your library before uninstalling the separate InnerTube app.
[Tasks]
Name: "desktop"; Description: "Create a desktop shortcut"; Flags: unchecked
[InstallDelete]
Type: files; Name: "{app}\yt-dlp.exe"
Type: files; Name: "{app}\qjs.exe"
Type: files; Name: "{app}\QuickJS-LICENSE.txt"
Type: files; Name: "{app}\yt-dlp-THIRD_PARTY_LICENSES.txt"
[Files]
Source: "{#Payload}\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs
[Icons]
Name: "{userprograms}\Sondle"; Filename: "{app}\sondle.exe"; IconFilename: "{app}\sondle.exe"
Name: "{userdesktop}\Sondle"; Filename: "{app}\sondle.exe"; IconFilename: "{app}\sondle.exe"; Tasks: desktop
[Run]
Filename: "{app}\sondle.exe"; Description: "Open Sondle"; Flags: nowait postinstall skipifsilent
