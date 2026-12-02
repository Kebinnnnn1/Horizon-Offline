; Horizon Offline Launcher — Windows Installer (Inno Setup 6)
;
; Standalone launcher installer:
;   cargo build --release
;   ISCC.exe /DAppVersion=0.1.0 installer\Horizon-Offline.iss
;
; All-in-one installer bundling the Horizon Rust engine (horizon-client.exe,
; horizon-prepare.exe, exporters, horizon-wasm-std.wasm, LGPL licenses):
;   ISCC.exe /DAppVersion=0.1.0 /DPayloadDir=installer\payload\horizon installer\Horizon-Offline.iss

#ifndef AppVersion
  #define AppVersion "0.1.0"
#endif

#ifndef LauncherExe
  #define LauncherExe "..\target\release\HorizonOffline.exe"
#endif

#define AppName "Horizon Offline"
#define AppExeName "HorizonOffline.exe"
#define AppPublisher "Kebinnnnn1"
#define AppURL "https://github.com/Kebinnnnn1/Horizon-Offline"

[Setup]
AppId={{7B6E8C2A-9D41-4F2A-B8E4-6C21A94D0E51}
AppName={#AppName}
AppVersion={#AppVersion}
AppVerName={#AppName} {#AppVersion}
AppPublisher={#AppPublisher}
AppPublisherURL={#AppURL}
AppSupportURL={#AppURL}/issues
AppUpdatesURL={#AppURL}/releases
DefaultDirName={localappdata}\Programs\Horizon-Offline
DefaultGroupName={#AppName}
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
LicenseFile=..\LICENSE
OutputDir=Output
OutputBaseFilename=Horizon-Offline-Setup-{#AppVersion}
SetupIconFile=..\assets\horizon.ico
UninstallDisplayName={#AppName}
UninstallDisplayIcon={app}\horizon.ico

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "Create a &Desktop shortcut"; GroupDescription: "Additional shortcuts:"
Name: "lanfirewall"; Description: "Allow Horizon LAN multiplayer in Windows &Firewall (recommended)"; GroupDescription: "Networking:"

[Files]
Source: "{#LauncherExe}"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\assets\horizon.ico"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\scripts\fetch-minecraft.ps1"; DestDir: "{app}\scripts"; Flags: ignoreversion
Source: "..\scripts\setup-offline.ps1"; DestDir: "{app}\scripts"; Flags: ignoreversion
Source: "..\scripts\build-local-sdk.ps1"; DestDir: "{app}\scripts"; Flags: ignoreversion
Source: "..\scripts\launch-offline.ps1"; DestDir: "{app}\scripts"; Flags: ignoreversion
Source: "..\scripts\allow-lan-firewall.ps1"; DestDir: "{app}\scripts"; Flags: ignoreversion
Source: "..\README.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\LICENSE"; DestDir: "{app}"; Flags: ignoreversion
#ifdef PayloadDir
Source: "{#PayloadDir}\*"; DestDir: "{app}\horizon"; Flags: ignoreversion recursesubdirs createallsubdirs skipifsourcedoesntexist
#endif

[Icons]
Name: "{group}\{#AppName}"; Filename: "{app}\{#AppExeName}"; WorkingDir: "{app}"; IconFilename: "{app}\horizon.ico"
Name: "{group}\Uninstall {#AppName}"; Filename: "{uninstallexe}"
Name: "{autodesktop}\{#AppName}"; Filename: "{app}\{#AppExeName}"; WorkingDir: "{app}"; IconFilename: "{app}\horizon.ico"; Tasks: desktopicon

[Run]
Filename: "powershell.exe"; Parameters: "-NoProfile -ExecutionPolicy Bypass -WindowStyle Hidden -File ""{app}\scripts\allow-lan-firewall.ps1"" -AppDir ""{app}"""; StatusMsg: "Allowing Horizon LAN multiplayer in Windows Firewall..."; Flags: runhidden waituntilterminated skipifsilent; Tasks: lanfirewall
Filename: "{app}\{#AppExeName}"; Description: "Launch {#AppName}"; Flags: nowait postinstall skipifsilent
