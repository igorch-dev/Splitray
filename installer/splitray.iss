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
; Use the Windows UI language and proceed directly to the interactive wizard.
ShowLanguageDialog=no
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
Filename: "{app}\{#MyAppExeName}"; Description: "{cm:LaunchProgram,Splitray}"; Flags: nowait postinstall skipifsilent; Check: CanOfferLaunch

[UninstallRun]
Filename: "{sys}\schtasks.exe"; Parameters: "/delete /tn ""Splitray"" /f"; Flags: runhidden; RunOnceId: "DeleteAutostartTask"
Filename: "{sys}\reg.exe"; Parameters: "delete ""HKCU\Software\Microsoft\Windows\CurrentVersion\Run"" /v ""Splitray"" /f"; Flags: runhidden; RunOnceId: "DeleteRunEntry"

[UninstallDelete]
Type: filesandordirs; Name: "{app}\config"

[CustomMessages]
russian.ReplaceExisting=Найдена установленная версия Splitray. Удалить её и продолжить установку? Настройки сохранятся.
english.ReplaceExisting=An installed copy of Splitray was found. Remove it and continue installing? Your settings will be kept.
russian.ReplaceDeclined=Установка отменена: предыдущая версия оставлена.
english.ReplaceDeclined=Installation cancelled: the previous version was kept.
russian.ReplaceRepair=Не удалось найти безопасный путь к удалению Splitray. Удалите старую версию через «Установленные приложения» Windows.
english.ReplaceRepair=Could not locate the Splitray uninstaller. Remove the old version in Windows Installed apps.
russian.ReplaceClose=Полностью закройте Splitray через меню в трее и снова запустите установщик.
english.ReplaceClose=Quit Splitray from its tray menu, then run Setup again.
russian.ReplaceConfig=Не удалось сохранить папку настроек. Установка остановлена.
english.ReplaceConfig=Could not preserve the settings directory. Setup was stopped.
russian.ReplaceRestore=Не удалось вернуть папку настроек. Сохранённая копия:
english.ReplaceRestore=Could not restore the settings directory. The preserved copy is at:
russian.ReplaceFailed=Предыдущая версия Splitray не была удалена. Установка остановлена.
english.ReplaceFailed=The previous version of Splitray was not removed. Setup was stopped.

[Code]
const
  UninstallKey = 'SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\{B6F3C1E2-7A4D-4E8B-9C1F-2D5A8E7B3C41}_is1';
  InvalidHandle = $FFFFFFFF;

function OpenForWrite(Name: String; Access, Share: LongWord; Attr: Integer;
  Creation, Flags: LongWord; Template: Integer): LongWord;
  external 'CreateFileW@kernel32.dll stdcall';
function CloseFileHandle(Handle: LongWord): Boolean;
  external 'CloseHandle@kernel32.dll stdcall';
function InitializeSetup: Boolean;
begin
  { A visible wizard is mandatory even for a fresh installation. Return
    before setup can register anything or start an existing uninstaller. }
  Result := not WizardSilent;
  if not Result then
    Log('Splitray: unattended installation refused');
end;

function IsFromApp: Boolean;
begin
  Result := CompareText(ExpandConstant('{param:SPLITRAYFROMAPP|0}'), '1') = 0;
end;

function CanOfferLaunch: Boolean;
begin
  Result := not IsFromApp;
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
var
  OldDir, OldExe, Uninstaller, UninstallerName, Config, Backup: String;
  ResultCode: Integer;
  Handle: LongWord;
  Removed: Boolean;
begin
  Result := '';
  if not RegKeyExists(HKLM64, UninstallKey) then
    Exit;

  if not RegQueryStringValue(HKLM64, UninstallKey, 'UninstallString', Uninstaller) then
  begin
    Result := CustomMessage('ReplaceRepair');
    Exit;
  end;
  { Existing Splitray installers register a quoted absolute Inno uninstaller path. }
  Uninstaller := Trim(Uninstaller);
  if (Length(Uninstaller) < 3) or (Uninstaller[1] <> '"') or
     (Uninstaller[Length(Uninstaller)] <> '"') then
  begin
    Result := CustomMessage('ReplaceRepair');
    Exit;
  end;
  Uninstaller := Copy(Uninstaller, 2, Length(Uninstaller) - 2);
  UninstallerName := Lowercase(ExtractFileName(Uninstaller));
  if (Pos('"', Uninstaller) <> 0) or (Pos('unins', UninstallerName) <> 1) or
     (ExtractFileExt(UninstallerName) <> '.exe') or not FileExists(Uninstaller) then
  begin
    Result := CustomMessage('ReplaceRepair');
    Exit;
  end;
  OldDir := ExtractFileDir(Uninstaller);
  OldExe := AddBackslash(OldDir) + '{#MyAppExeName}';
  if FileExists(OldExe) then
  begin
    { A running executable cannot be opened for write. Never kill its process. }
    Handle := OpenForWrite(OldExe, $40000000, 7, 0, 3, $80, 0);
    if Handle = InvalidHandle then
    begin
      Result := CustomMessage('ReplaceClose');
      Exit;
    end;
    CloseFileHandle(Handle);
  end;

  if MsgBox(CustomMessage('ReplaceExisting'), mbConfirmation, MB_YESNO or MB_DEFBUTTON2) <> IDYES then
  begin
    Result := CustomMessage('ReplaceDeclined');
    Exit;
  end;

  { %APPDATA% is untouched. Older uninstallers delete an install-local config
    folder. Rename it in place (same volume) before starting that uninstaller. }
  Config := AddBackslash(OldDir) + 'config';
  Backup := '';
  if DirExists(Config) then
  begin
    if CompareText(RemoveBackslashUnlessRoot(OldDir), RemoveBackslashUnlessRoot(WizardDirValue)) <> 0 then
    begin
      Result := CustomMessage('ReplaceConfig');
      Exit;
    end;
    Backup := AddBackslash(OldDir) + 'config.splitray-reinstall-backup';
    if FileExists(Backup) or DirExists(Backup) or not RenameFile(Config, Backup) then
    begin
      Result := CustomMessage('ReplaceConfig');
      Exit;
    end;
  end;

  { The user already approved removal. Show the uninstaller's progress,
    without requesting the same confirmation a second time. }
  Removed := Exec(Uninstaller, '/SILENT /SUPPRESSMSGBOXES /NORESTART',
    OldDir, SW_SHOWNORMAL, ewWaitUntilTerminated, ResultCode);
  Removed := Removed and (ResultCode = 0) and not RegKeyExists(HKLM64, UninstallKey)
    and not FileExists(OldExe);

  if (Backup <> '') and not RenameFile(Backup, Config) then
  begin
    Result := CustomMessage('ReplaceRestore') + ' ' + Backup;
    Exit;
  end;
  if not Removed then
    Result := CustomMessage('ReplaceFailed');
end;
