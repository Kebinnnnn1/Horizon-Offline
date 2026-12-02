; Horizon-Offline Windows Installer (Inno Setup 6)
; Build via GitHub Actions or locally with:
;   ISCC.exe /DAppVersion=0.1.0 installer\Horizon-Offline.iss
; Optional bundled payload (e.g., horizon-launcher.exe):
;   ISCC.exe /DAppVersion=0.1.0 /DPayloadDir=installer\payload installer\Horizon-Offline.iss

#ifndef AppVersion
  #define AppVersion "0.1.0"
#endif

#define AppName "Horizon Offline"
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
UninstallDisplayName={#AppName}

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "Create a &Desktop shortcut"; GroupDescription: "Additional shortcuts:"
Name: "configureoffline"; Description: "Enable Horizon &offline mode now (dev_offline: true)"; GroupDescription: "Setup:"

[Files]
Source: "..\scripts\setup-offline.ps1"; DestDir: "{app}\scripts"; Flags: ignoreversion
Source: "..\scripts\build-local-sdk.ps1"; DestDir: "{app}\scripts"; Flags: ignoreversion
Source: "..\scripts\launch-offline.ps1"; DestDir: "{app}\scripts"; Flags: ignoreversion
Source: "..\scripts\fetch-minecraft.ps1"; DestDir: "{app}\scripts"; Flags: ignoreversion
Source: "..\README.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\LICENSE"; DestDir: "{app}"; Flags: ignoreversion
#ifdef PayloadDir
Source: "{#PayloadDir}\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs createallsubdirs skipifsourcedoesntexist
#endif

[Icons]
Name: "{group}\Horizon Offline"; Filename: "powershell.exe"; Parameters: "-NoProfile -WindowStyle Hidden -ExecutionPolicy Bypass -File ""{app}\scripts\launch-offline.ps1"""; WorkingDir: "{app}"
Name: "{group}\Configure Horizon Offline"; Filename: "powershell.exe"; Parameters: "-NoProfile -ExecutionPolicy Bypass -File ""{app}\scripts\setup-offline.ps1"""; WorkingDir: "{app}"
Name: "{group}\Uninstall {#AppName}"; Filename: "{uninstallexe}"
Name: "{autodesktop}\Horizon Offline"; Filename: "powershell.exe"; Parameters: "-NoProfile -WindowStyle Hidden -ExecutionPolicy Bypass -File ""{app}\scripts\launch-offline.ps1"""; WorkingDir: "{app}"; Tasks: desktopicon

[Run]
Filename: "powershell.exe"; Parameters: "-NoProfile -WindowStyle Hidden -ExecutionPolicy Bypass -File ""{app}\scripts\setup-offline.ps1"" -Silent"; Flags: runhidden waituntilterminated; Tasks: configureoffline
Filename: "powershell.exe"; Parameters: "-NoProfile -WindowStyle Hidden -ExecutionPolicy Bypass -File ""{app}\scripts\launch-offline.ps1"""; Description: "Launch Horizon Offline"; Flags: nowait postinstall skipifsilent unchecked
