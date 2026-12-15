[Setup]
AppId=org.sondle.innertube
AppName=Sondle InnerTube
AppVersion={#Version}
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
WelcomeLabel2=Experimental build. Some YouTube tracks may not play.%n%nThis installs separately and shares your existing Sondle library. Close the other player before opening this build.
[Tasks]
Name: "desktop"; Description: "Create a desktop shortcut"; Flags: unchecked
[Files]
Source: "{#Payload}\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs
[Icons]
Name: "{userprograms}\Sondle InnerTube"; Filename: "{app}\sondle.exe"; IconFilename: "{app}\sondle.exe"
Name: "{userdesktop}\Sondle InnerTube"; Filename: "{app}\sondle.exe"; IconFilename: "{app}\sondle.exe"; Tasks: desktop
[Run]
Filename: "{app}\sondle.exe"; Description: "Open Sondle InnerTube"; Flags: nowait postinstall skipifsilent
