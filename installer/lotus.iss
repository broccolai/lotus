#define MyAppName "lotus"
#define MyAppPublisher "lotus contributors"
#define MyAppExeName "lotus.exe"
#define MyAppVersion GetEnv("LOTUS_VERSION")
#define MyVersionInfoVersion GetEnv("LOTUS_VERSION_INFO")

[Setup]
AppId={{EB208C8B-11C0-4B22-93A9-8113140647AA}
AppName={#MyAppName}
AppVersion={#MyAppVersion}
AppPublisher={#MyAppPublisher}
DefaultDirName={localappdata}\Programs\Lotus
DefaultGroupName=lotus
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
DisableDirPage=yes
DisableReadyPage=yes
DisableWelcomePage=yes
UsePreviousAppDir=no
SetupIconFile=..\crates\lotus-app\assets\lotus.ico
UninstallDisplayIcon={app}\{#MyAppExeName}
CloseApplications=no
RestartApplications=no
OutputDir=..\dist
OutputBaseFilename=lotus-v{#MyAppVersion}-windows-x86_64-setup
VersionInfoVersion={#MyVersionInfoVersion}
VersionInfoProductName={#MyAppName}
VersionInfoProductVersion={#MyVersionInfoVersion}

[Files]
Source: "..\target\release\lotus-settings.exe"; DestDir: "{code:PayloadDir}"; Flags: ignoreversion
Source: "..\target\release\lotus.exe"; DestDir: "{code:PayloadDir}"; Flags: ignoreversion
Source: "..\target\release\lotus-shell.exe"; DestDir: "{code:PayloadDir}"; Flags: ignoreversion
Source: "..\LICENSE"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\THIRD_PARTY_NOTICES.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\vendor\lotus-framework\crates\core\assets\fonts\InstrumentSans-OFL.txt"; DestDir: "{app}\licenses"; Flags: ignoreversion
Source: "..\vendor\lotus-framework\crates\ui\assets\lucide\LICENSE"; DestDir: "{app}\licenses"; DestName: "Lucide.txt"; Flags: ignoreversion
Source: "..\vendor\lotus-framework\crates\ui\assets\tabler\LICENSE"; DestDir: "{app}\licenses"; DestName: "Tabler.txt"; Flags: ignoreversion
Source: "..\vendor\lotus-framework\crates\ui\assets\phosphor\LICENSE"; DestDir: "{app}\licenses"; DestName: "Phosphor.txt"; Flags: ignoreversion
Source: "..\licenses\*.txt"; DestDir: "{app}\licenses"; Flags: ignoreversion
Source: "..\README.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "standalone-setup.txt"; DestDir: "{app}"; DestName: "Lotus setup and recovery.txt"; Flags: ignoreversion
Source: "..\docs\standalone-shell.md"; DestDir: "{app}\docs"; Flags: ignoreversion
#define FrameworkHealthMarker GetEnv("LOTUS_FRAMEWORK_HEALTH_MARKER")
Source: "{#FrameworkHealthMarker}"; DestDir: "{code:PayloadDir}"; Flags: ignoreversion

[InstallDelete]
Type: files; Name: "{app}\lotus_shell_bridge.dll"
Type: files; Name: "{app}\lotus_explorer_bridge.dll"
Type: files; Name: "{group}\lotus.lnk"

Type: files; Name: "{app}\lotus-release.json"; Check: not IsPayloadUpdate

[UninstallDelete]
Type: files; Name: "{app}\lotus-release.json"
Type: files; Name: "{app}\lotus-first-run.pending"

[Run]
Filename: "{app}\lotus-shell.exe"; Parameters: "--choose-desktop"; Description: "Choose the desktop for future sign-ins (administrator approval required)"; Flags: postinstall skipifsilent runasoriginaluser nowait

[Icons]
Name: "{group}\Lotus desktop choice"; Filename: "{app}\lotus-shell.exe"; Parameters: "--choose-desktop"
Name: "{group}\Lotus setup and recovery"; Filename: "{app}\Lotus setup and recovery.txt"

[Code]

const
  ShellLeaseName = 'Local\Lotus.Standalone.Maintenance';
  WaitObject = 0;
  WaitAbandoned = $80;

function CreateMutex(Attributes: LongWord; InitialOwner: Boolean; Name: String): THandle;
  external 'CreateMutexW@kernel32.dll stdcall';
function WaitForSingleObject(Handle: THandle; Milliseconds: LongWord): LongWord;
  external 'WaitForSingleObject@kernel32.dll stdcall';
function CloseHandle(Handle: THandle): Boolean;
  external 'CloseHandle@kernel32.dll stdcall';

var
  ShellLease: THandle;

function AcquireShellLease(): Boolean;
var
  WaitResult: LongWord;
begin
  Result := False;
  ShellLease := CreateMutex(0, False, ShellLeaseName);
  if ShellLease = 0 then
    Exit;
  WaitResult := WaitForSingleObject(ShellLease, 0);
  Result := (WaitResult = WaitObject) or (WaitResult = WaitAbandoned);
  if not Result then
  begin
    CloseHandle(ShellLease);
    ShellLease := 0;
  end;
  { Keep the acquired handle until Setup or Uninstall exits. }
end;

function IsPayloadUpdate(): Boolean;
begin
  Result := WizardSilent and (ExpandConstant('{param:LOTUSUPDATE|}') = '{#MyAppVersion}');
end;

function PayloadDir(Param: String): String;
begin
  Result := ExpandConstant('{app}');
  if IsPayloadUpdate() then
    Result := Result + '\releases\{#MyAppVersion}';
end;

procedure RequireSymbols(Name, CacheKey, Digest: String);
var
  Folder, Path, Url: String;
begin
  Folder := ExpandConstant('{localappdata}\Lotus\native-symbols\') + Name + '\' + CacheKey;
  Path := Folder + '\' + Name;
  if FileExists(Path) then
    if CompareText(GetSHA256OfFile(Path), Digest) = 0 then Exit;
  Url := 'https://msdl.microsoft.com/download/symbols/' + Name + '/' + CacheKey + '/' + Name;
  DownloadTemporaryFile(Url, Name, Digest, nil);
  if not ForceDirectories(Folder) or not CopyFile(ExpandConstant('{tmp}\') + Name, Path, False) then
    RaiseException('Could not save the Windows symbols.');
  if CompareText(GetSHA256OfFile(Path), Digest) <> 0 then
    RaiseException('The Windows symbols did not match this release.');
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
var
  Status: Integer;
begin
  Result := 'The full Lotus desktop requires the supported Windows 11 26H2 build.';
  if CompareText(ExpandConstant('{app}'), ExpandConstant('{localappdata}\Programs\Lotus')) <> 0 then
  begin
    Result := 'Use the default per-user Lotus folder.';
    Exit;
  end;
  if IsPayloadUpdate() then
  begin
    if not FileExists(ExpandConstant('{app}\lotus-shell.exe')) or
       not FileExists(ExpandConstant('{app}\unins000.exe')) or
       DirExists(PayloadDir('')) then
    begin
      Result := 'Cannot stage this version beside the installed desktop.';
      Exit;
    end;
  end;
  try
    RequireSymbols('twinui.pcshell.pdb', '21EBF8C7535EEFCFFBA43869628C0C281',
      '4AD8DC221EEE815D5BC8AFB3AE02EFB6A24928245832DDE87ADBD82F762E2579');
    RequireSymbols('Windows.ImmersiveShell.ServiceProvider.pdb', '2A31853F6F12197771A606FD8E9F08571',
      '16312B262383EDC41C11234E84B94D730936DF6A483FD2646BBD84CBB4AA020D');
    ExtractTemporaryFile('lotus-shell.exe');
    if Exec(ExpandConstant('{tmp}\lotus-shell.exe'), '--verify-desktop',
            ExpandConstant('{tmp}'), SW_HIDE, ewWaitUntilTerminated, Status) then
      if Status = 0 then Result := '';
  except
    Result := 'Could not verify the Windows files. ' + GetExceptionMessage();
  end;
end;


function InitializeSetup(): Boolean;
var
  Answer: Integer;
begin
  if ExpandConstant('{param:RESTARTLOTUS|absent}') <> 'absent' then
  begin
    Log('Automatic Lotus updates are unsupported. Run Setup manually while Lotus is stopped.');
    SuppressibleMsgBox('Automatic Lotus updates are unsupported. Run Setup manually while Lotus is stopped.', mbError, MB_OK, IDOK);
    Result := False;
    Exit;
  end;
  Result := False;
  if IsPayloadUpdate() then
  begin
    Result := True;
    Exit;
  end;
  if CheckForMutexes('Local\Lotus.Dock.SingleInstance,Local\Lotus.Standalone.SingleInstance') then
  begin
    SuppressibleMsgBox('Quit the current Lotus dock before installing. Your preferences will be kept.', mbError, MB_OK, IDOK);
    Exit;
  end;
  if RegValueExists(HKCU, 'Software\Microsoft\Windows\CurrentVersion\Policies\System', 'Shell') then
  begin
    SuppressibleMsgBox('Restore Windows Explorer for sign-in before installing Lotus.', mbError, MB_OK, IDOK);
    Exit;
  end;
  Result := AcquireShellLease();
  if not Result then
  begin
    SuppressibleMsgBox('End the Lotus desktop session before running Setup.', mbError, MB_OK, IDOK);
    Exit;
  end;
  if WizardSilent then Exit;

  { Closing the prompt, a crash or a missing runtime must never authorize Install. }
  Result := False;
  ExtractTemporaryFile('lotus-settings.exe');
  if not Exec(ExpandConstant('{tmp}\lotus-settings.exe'), '--installer',
              ExpandConstant('{tmp}'), SW_SHOWNORMAL, ewWaitUntilTerminated, Answer) then
  begin
    MsgBox('could not open the installer.', mbError, MB_OK);
    Exit;
  end;
  Result := Answer = 73;
  if (not Result) and (Answer <> 0) then
    MsgBox('the installer closed unexpectedly.', mbError, MB_OK);
end;

function GetLongPathName(FileName: String; Buffer: String; Size: LongWord): LongWord;
  external 'GetLongPathNameW@kernel32.dll stdcall';

function SelectsLotusShell(): Boolean;
var
  PolicyKey, Target, LongPath, TargetName, InstallDir: String;
  LengthWritten: LongWord;
begin
  PolicyKey := 'Software\Microsoft\Windows\CurrentVersion\Policies\System';
  if not RegQueryStringValue(HKCU, PolicyKey, 'Shell', Target) then
  begin
    Result := RegValueExists(HKCU, PolicyKey, 'Shell');
    Exit;
  end;
  Target := Trim(Target);
  if Target = '' then
  begin
    Result := False;
    Exit;
  end;
  if (Target[1] = '"') and (Target[Length(Target)] = '"') then
    Target := Copy(Target, 2, Length(Target) - 2);
  StringChangeEx(Target, '/', '\', True);
  SetLength(LongPath, 32768);
  LengthWritten := GetLongPathName(Target, LongPath, Length(LongPath));
  if (LengthWritten > 0) and (LengthWritten < Length(LongPath)) then
    Target := Copy(LongPath, 1, LengthWritten);
  TargetName := ExtractFileName(Target);
  InstallDir := AddBackslash(ExpandConstant('{app}'));
  Result := (CompareText(TargetName, 'lotus-shell.exe') = 0)
    or (CompareText(Copy(ExpandFileName(Target), 1, Length(InstallDir)), InstallDir) = 0);
end;

function InitializeUninstall(): Boolean;
begin
  if SelectsLotusShell() then
  begin
    SuppressibleMsgBox('Restore the previous Windows shell policy and verify a Windows sign-in before uninstalling Lotus.', mbError, MB_OK, IDOK);
    Result := False;
    Exit;
  end;
  Result := AcquireShellLease();
  if not Result then
    SuppressibleMsgBox('End the Lotus desktop session before uninstalling.', mbError, MB_OK, IDOK);
end;

procedure RemoveLegacyStartupEntry();
var
  RunKey, Command: String;
begin
  RunKey := 'Software\Microsoft\Windows\CurrentVersion\Run';
  if not RegQueryStringValue(HKCU, RunKey, 'Lotus', Command) then
    Exit;
  Command := Trim(Command);
  if CompareText(Command, '"' + ExpandConstant('{app}\lotus.exe') + '"') = 0 then
    RegDeleteValue(HKCU, RunKey, 'Lotus')
  else if CompareText(Command, ExpandConstant('{app}\lotus.exe')) = 0 then
    RegDeleteValue(HKCU, RunKey, 'Lotus');
end;

procedure CurStepChanged(CurStep: TSetupStep);
begin
  if (CurStep = ssPostInstall) and not IsPayloadUpdate() then
  begin
    RemoveLegacyStartupEntry();
    if not WizardSilent then
      if not SaveStringToFile(ExpandConstant('{app}\lotus-first-run.pending'), '1', False) then
        RaiseException('Could not schedule first run.');
  end;
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
begin
  if CurUninstallStep = usUninstall then
    RemoveLegacyStartupEntry();
end;
