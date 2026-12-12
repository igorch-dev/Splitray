#ifndef MyAppVersion
  #define MyAppVersion "0.0.0"
#endif

#define MyAppName "Splitray"
#define MyAppPublisher "Igor Evgenievich Chebotar"
#define MyAppURL "https://github.com/igorch-dev/Splitray"
#define MyAppExeName "Splitray.exe"

[Setup]
AppId={{B6F3C1E2-7A4D-4E8B-9C1F-2D5A8E7B3C41}
AppName={#MyAppName}
AppVersion={#MyAppVersion}
AppVerName={#MyAppName} {#MyAppVersion}
AppPublisher={#MyAppPublisher}
AppPublisherURL={#MyAppURL}
AppSupportURL={#MyAppURL}
AppUpdatesURL={#MyAppURL}/releases
DefaultDirName={autopf}\{#MyAppName}
DefaultGroupName={#MyAppName}
DisableProgramGroupPage=yes
LicenseFile=..\LICENSE
OutputDir=..\dist
OutputBaseFilename=Splitray-{#MyAppVersion}-setup
SetupIconFile=..\assets\splitray.ico
UninstallDisplayIcon={app}\splitray.ico
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
PrivilegesRequired=admin
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
VersionInfoVersion={#MyAppVersion}
VersionInfoProductName={#MyAppName}
VersionInfoProductVersion={#MyAppVersion}

[Languages]
Name: "russian"; MessagesFile: "compiler:Languages\Russian.isl"
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[Files]
Source: "..\build\Splitray\{#MyAppExeName}"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\build\Splitray\app\*"; DestDir: "{app}\app"; Flags: ignoreversion recursesubdirs createallsubdirs
Source: "..\build\Splitray\README.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\build\Splitray\LICENSE"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\build\Splitray\Noto-OFL.txt"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\build\Splitray\splitray.ico"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"; IconFilename: "{app}\splitray.ico"
Name: "{autodesktop}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"; IconFilename: "{app}\splitray.ico"; Tasks: desktopicon

[Run]
Filename: "{app}\{#MyAppExeName}"; Parameters: "--install-task"; Flags: runhidden waituntilterminated
Filename: "{app}\{#MyAppExeName}"; Description: "{cm:LaunchProgram,Splitray}"; Flags: nowait postinstall skipifsilent

[UninstallRun]
Filename: "{sys}\schtasks.exe"; Parameters: "/delete /tn ""Splitray"" /f"; Flags: runhidden; RunOnceId: "DeleteAutostartTask"
Filename: "{sys}\reg.exe"; Parameters: "delete ""HKCU\Software\Microsoft\Windows\CurrentVersion\Run"" /v ""Splitray"" /f"; Flags: runhidden; RunOnceId: "DeleteRunEntry"

[UninstallDelete]
Type: filesandordirs; Name: "{app}\config"
