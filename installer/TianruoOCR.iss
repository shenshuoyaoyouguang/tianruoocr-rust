#ifndef AppVersion
  #define AppVersion "0.1.0"
#endif
#ifndef StageDir
  #define StageDir "..\target\release"
#endif

[Setup]
AppId={{7C5CB892-7FC5-4E81-9E37-7ED9A42E68BA}
AppName=TianruoOCR
AppVersion={#AppVersion}
DefaultDirName={localappdata}\Programs\TianruoOCR
DefaultGroupName=TianruoOCR
PrivilegesRequired=lowest
OutputBaseFilename=setup
Compression=lzma
SolidCompression=yes
CloseApplications=yes
RestartApplications=no
Uninstallable=yes

[Files]
Source: "{#StageDir}\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs createallsubdirs
