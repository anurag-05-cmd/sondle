[Setup]
AppId=org.sondle.audio-v2.experimental
AppName=Sondle Audio V2 Experimental
AppVersion={#Version}
AppPublisher=Sondle
SetupIconFile={#BrandIcon}
DefaultDirName={localappdata}\Programs\Sondle Audio V2 Experimental
DisableDirPage=yes
PrivilegesRequired=lowest
UsePreviousAppDir=no
ArchitecturesAllowed=x64os
ArchitecturesInstallIn64BitMode=x64os
MinVersion=10.0
OutputBaseFilename=Sondle-Audio-V2-Setup-x64
UninstallDisplayIcon={app}\Sondle-Audio-V2-Experimental.exe
Compression=lzma2
SolidCompression=yes
[Files]
Source: "{#Payload}\*"; DestDir: "{app}"; Flags: ignoreversion
[Icons]
Name: "{userprograms}\Sondle Audio V2 Experimental"; Filename: "{app}\Sondle-Audio-V2-Experimental.exe"
