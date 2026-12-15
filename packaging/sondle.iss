[Setup]
AppId=org.sondle.innertube
AppName=Sondle InnerTube
AppVersion={#Version}
AppVerName=Sondle InnerTube {#Version}
AppUpdatesURL=https://github.com/anurag-05-cmd/sondle/releases?q=innertube
AppPublisher=Sondle
SetupIconFile={#BrandIcon}
AppPublisherURL=https://github.com/anurag-05-cmd/sondle
DefaultDirName={localappdata}\Programs\Sondle InnerTube
PrivilegesRequired=lowest
ArchitecturesAllowed=x64os
ArchitecturesInstallIn64BitMode=x64os
MinVersion=10.0
WizardStyle=modern
DisableProgramGroupPage=yes
DisableWelcomePage=no
DisableDirPage=yes
OutputBaseFilename=Sondle-InnerTube-Setup-x64
Compression=lzma2/max
SolidCompression=yes
CloseApplications=yes
RestartApplications=no
UninstallDisplayIcon={app}\sondle.exe
[Messages]
WelcomeLabel1=Welcome to Sondle InnerTube
WelcomeLabel2=This setup installs or updates Sondle InnerTube {#Version}. Close both players before continuing.%n%nThe experimental player installs separately from Sondle and shares your existing library. Some YouTube tracks may not play.
[Tasks]
Name: "desktop"; Description: "Create a desktop shortcut"; Flags: unchecked
[Files]
Source: "{#Payload}\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs
[Icons]
Name: "{userprograms}\Sondle InnerTube"; Filename: "{app}\sondle.exe"; IconFilename: "{app}\sondle.exe"
Name: "{userdesktop}\Sondle InnerTube"; Filename: "{app}\sondle.exe"; IconFilename: "{app}\sondle.exe"; Tasks: desktop
[Run]
Filename: "{app}\sondle.exe"; Description: "Open Sondle InnerTube"; Flags: nowait postinstall skipifsilent
