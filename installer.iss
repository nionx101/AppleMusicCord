; Inno Setup script - builds a single AppleMusicCord-Setup.exe
; Compile with: iscc installer.iss   (after build_exe.bat has made dist\AppleMusicCord)

#define AppName "AppleMusicCord"
#define AppVersion "1.0"
#define AppPublisher "nionx101"
#define AppExe "AppleMusicCord.exe"

[Setup]
AppName={#AppName}
AppVersion={#AppVersion}
AppPublisher={#AppPublisher}
DefaultDirName={localappdata}\{#AppName}
DisableDirPage=yes
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
OutputDir=dist
OutputBaseFilename=AppleMusicCord_Setup_v{#AppVersion}
SetupIconFile=icon_installer.ico
UninstallDisplayIcon={app}\{#AppExe}
UninstallDisplayName={#AppName}
WizardStyle=modern
Compression=lzma2
SolidCompression=yes
ArchitecturesInstallIn64BitMode=x64

[Files]
Source: "dist\AppleMusicCord\*"; DestDir: "{app}"; Flags: recursesubdirs ignoreversion

[Registry]
; auto-start the background watcher with Windows
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; \
    ValueType: string; ValueName: "AppleMusicCord"; \
    ValueData: """{app}\{#AppExe}"" --run"; Flags: uninsdeletevalue

[Run]
; start it right after installing
Filename: "{app}\{#AppExe}"; Parameters: "--run"; \
    Flags: nowait runhidden postinstall; Description: "Start AppleMusicCord now"

[UninstallRun]
; stop the watcher before removing files
Filename: "{cmd}"; Parameters: "/C taskkill /F /IM {#AppExe}"; \
    Flags: runhidden; RunOnceId: "StopAMC"

[UninstallDelete]
; remove the separate data / cache folder too, for a fully clean uninstall
Type: filesandordirs; Name: "{localappdata}\{#AppName}.data"
