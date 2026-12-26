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
SetupIconFile=..\presentation\assets\lotus.ico
UninstallDisplayIcon={app}\{#MyAppExeName}
CloseApplications=yes
CloseApplicationsFilter=lotus.exe,lotus-settings.exe
SetupMutex=Local\Lotus.Setup
RestartApplications=no
OutputDir=..\dist
OutputBaseFilename=lotus-v{#MyAppVersion}-windows-x86_64-setup
VersionInfoVersion={#MyVersionInfoVersion}
VersionInfoProductName={#MyAppName}
VersionInfoProductVersion={#MyVersionInfoVersion}

#define PackageDir GetEnv("LOTUS_PACKAGE_DIR")
[Files]
Source: "..\target\release\lotus-shell.exe"; DestDir: "{app}"; DestName: "lotus-recovery.exe"; Flags: ignoreversion
Source: "{#PackageDir}\lotus-package.json"; DestDir: "{code:PayloadDir}"; Flags: ignoreversion onlyifdoesntexist; Check: IsPayloadUpdate
Source: "{#PackageDir}\lotus-notices.txt"; DestDir: "{code:PayloadDir}"; Flags: ignoreversion onlyifdoesntexist; Check: IsPayloadUpdate
Source: "{#PackageDir}\lotus-package.json"; DestDir: "{app}"; Flags: ignoreversion; Check: not IsPayloadUpdate
Source: "{#PackageDir}\lotus-notices.txt"; DestDir: "{app}"; Flags: ignoreversion; Check: not IsPayloadUpdate
Source: "..\target\release\lotus-settings.exe"; DestDir: "{app}"; Flags: ignoreversion; Check: not IsPayloadUpdate
Source: "..\target\release\lotus-settings.exe"; DestDir: "{code:PayloadDir}"; Flags: ignoreversion onlyifdoesntexist; Check: IsPayloadUpdate
Source: "..\target\release\lotus.exe"; DestDir: "{app}"; Flags: ignoreversion; Check: not IsPayloadUpdate
Source: "..\target\release\lotus.exe"; DestDir: "{code:PayloadDir}"; Flags: ignoreversion onlyifdoesntexist; Check: IsPayloadUpdate
Source: "..\target\release\lotus-shell.exe"; DestDir: "{app}"; Flags: ignoreversion; Check: not IsPayloadUpdate
Source: "..\target\release\lotus-shell.exe"; DestDir: "{code:PayloadDir}"; Flags: ignoreversion onlyifdoesntexist; Check: IsPayloadUpdate
Source: "..\LICENSE"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\THIRD_PARTY_NOTICES.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\vendor\lotus-framework\crates\core\assets\fonts\InstrumentSans-OFL.txt"; DestDir: "{app}\licenses"; Flags: ignoreversion
Source: "..\vendor\lotus-framework\crates\ui\assets\lucide\LICENSE"; DestDir: "{app}\licenses"; DestName: "Lucide.txt"; Flags: ignoreversion
Source: "..\vendor\lotus-framework\crates\ui\assets\tabler\LICENSE"; DestDir: "{app}\licenses"; DestName: "Tabler.txt"; Flags: ignoreversion
Source: "..\vendor\lotus-framework\crates\ui\assets\phosphor\LICENSE"; DestDir: "{app}\licenses"; DestName: "Phosphor.txt"; Flags: ignoreversion
Source: "..\licenses\*.txt"; DestDir: "{app}\licenses"; Flags: ignoreversion
Source: "standalone-setup.txt"; DestDir: "{app}"; DestName: "Lotus setup and recovery.txt"; Flags: ignoreversion
#define FrameworkHealthMarker GetEnv("LOTUS_FRAMEWORK_HEALTH_MARKER")
Source: "{#FrameworkHealthMarker}"; DestDir: "{app}"; Flags: ignoreversion; Check: not IsPayloadUpdate
Source: "{#FrameworkHealthMarker}"; DestDir: "{code:PayloadDir}"; Flags: ignoreversion onlyifdoesntexist; Check: IsPayloadUpdate

[InstallDelete]
Type: files; Name: "{app}\lotus_shell_bridge.dll"
Type: files; Name: "{app}\lotus_explorer_bridge.dll"
Type: files; Name: "{group}\lotus.lnk"

Type: files; Name: "{app}\lotus-release.json"; Check: not IsPayloadUpdate
Type: files; Name: "{app}\lotus-rollback.json"; Check: not IsPayloadUpdate

Type: files; Name: "{app}\lotus-rollback.next.json"; Check: not IsPayloadUpdate

[UninstallDelete]
Type: files; Name: "{app}\lotus-rollback.next.json"
Type: files; Name: "{app}\lotus-live.lock"
Type: files; Name: "{app}\lotus-live.json"
Type: files; Name: "{app}\lotus-release.json"
Type: files; Name: "{app}\lotus-rollback.json"
Type: files; Name: "{app}\lotus-first-run.pending"

[Run]
Filename: "{app}\lotus-shell.exe"; Parameters: "--choose-desktop"; Description: "Use Lotus at sign-in (admin approval)"; Check: OfferDesktopChoice(False); Flags: postinstall skipifsilent runasoriginaluser nowait
Filename: "{app}\lotus-shell.exe"; Parameters: "--choose-desktop"; Description: "Use Lotus at sign-in (admin approval)"; Check: OfferDesktopChoice(True); Flags: postinstall skipifsilent runasoriginaluser nowait unchecked

[Icons]
Name: "{group}\Lotus desktop choice"; Filename: "{app}\lotus-recovery.exe"; Parameters: "--choose-desktop"
Name: "{group}\Restore Windows at sign-in"; Filename: "{app}\lotus-recovery.exe"; Parameters: "--restore-desktop"
Name: "{group}\Lotus setup and recovery"; Filename: "{app}\Lotus setup and recovery.txt"

[Code]

const
  ShellLeaseName = 'Local\Lotus.Standalone.Maintenance';
  WaitObject = 0;
  WaitAbandoned = $80;

function SetupProcessId(): LongWord;
  external 'GetCurrentProcessId@kernel32.dll stdcall';
function FocusSetup(Window: HWND): Boolean;
  external 'SetForegroundWindow@user32.dll stdcall';

function CreateMutex(Attributes: LongWord; InitialOwner: Boolean; Name: String): THandle;
  external 'CreateMutexW@kernel32.dll stdcall';
function WaitForSingleObject(Handle: THandle; Milliseconds: LongWord): LongWord;
  external 'WaitForSingleObject@kernel32.dll stdcall';
function CloseHandle(Handle: THandle): Boolean;
  external 'CloseHandle@kernel32.dll stdcall';

var
  ShellLease: THandle;
  ManualPayload, MigrateDesktop, WelcomeBeforeUpdate: Boolean;
  ExistingInstall: Boolean;

function WelcomeRegistered(): Boolean;
var
  Key: String;
  Enabled: Cardinal;
begin
  Key := 'Software\Microsoft\Windows NT\CurrentVersion\Winlogon\ShellPrograms\' +
    '"' + ExpandConstant('{localappdata}\Programs\Lotus\lotus-shell.exe') + '"';
  Result := RegQueryDWordValue(HKLM64, Key, 'HandlesShellDesktopSwitchEvent', Enabled) and (Enabled = 1);
end;

function UpdatingDesktop(): Boolean;
begin
  Result := ManualPayload or MigrateDesktop;
end;

function HasDesktopPolicy(): Boolean;
begin
  Result := RegValueExists(HKCU, 'Software\Microsoft\Windows\CurrentVersion\Policies\System', 'Shell');
end;

function OfferDesktopChoice(ForExistingInstall: Boolean): Boolean;
begin
  { The helper toggles the current selection. Never offer it as an enable
    action if a desktop has been selected since Setup opened. }
  Result := not UpdatingDesktop() and (ExistingInstall = ForExistingInstall) and
    not HasDesktopPolicy();
end;

function SelectedLauncher(): Boolean;
var
  Policy, Launcher: String;
begin
  Launcher := ExpandConstant('{localappdata}\Programs\Lotus\lotus-shell.exe');
  Result := RegQueryStringValue(HKCU, 'Software\Microsoft\Windows\CurrentVersion\Policies\System', 'Shell', Policy) and
    ((CompareText(Trim(Policy), Launcher) = 0) or (CompareText(Trim(Policy), '"' + Launcher + '"') = 0));
end;

function PreviousSetup(var Version: String): Boolean;
var
  Root, Location: String;
begin
  Root := ExpandConstant('{localappdata}\Programs\Lotus');
  Result := RegQueryStringValue(HKCU, 'Software\Microsoft\Windows\CurrentVersion\Uninstall\{EB208C8B-11C0-4B22-93A9-8113140647AA}_is1', 'InstallLocation', Location) and
    (CompareText(RemoveBackslashUnlessRoot(Location), Root) = 0) and
    FileExists(Root + '\unins000.exe') and
    FileExists(Root + '\lotus-shell.exe') and RegQueryStringValue(HKCU, 'Software\Microsoft\Windows\CurrentVersion\Uninstall\{EB208C8B-11C0-4B22-93A9-8113140647AA}_is1', 'DisplayVersion', Version);
end;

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
  Result := ManualPayload or (WizardSilent and (ExpandConstant('{param:LOTUSUPDATE|}') = '{#MyAppVersion}'));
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

{ Only the 1.3 launcher needs to exit. It cannot dispatch a versioned payload.
  Keep the policy and ask its supervisor to hand this session back normally. }
function RetireOldDesktop(): String;
var
  Status, Attempt: Integer;
begin
  Result := 'The previous desktop could not finish closing. Nothing was replaced.';
  if not SelectedLauncher() then Exit;
  if CheckForMutexes('Local\Lotus.Supervisor.SingleInstance') then
  begin
    if not Exec(ExpandConstant('{app}\lotus-shell.exe'), '--return', ExpandConstant('{app}'),
        SW_HIDE, ewWaitUntilTerminated, Status) or (Status <> 0) then Exit;
  end;
  for Attempt := 1 to 200 do
  begin
    if not CheckForMutexes('Local\Lotus.Supervisor.SingleInstance,Local\Lotus.Standalone.SingleInstance') then
      if (ShellLease <> 0) or AcquireShellLease() then
      begin
        if SelectedLauncher() then Result := '';
        Exit;
      end;
    Sleep(100);
  end;
end;

{ A failed receipt write can leave all four files behind. Never repair or
  overwrite a version directory. Verify against this installer on every retry. }
function MatchesPayloadFile(Name, Digest: String): Boolean;
var
  Path: String;
begin
  Path := PayloadDir('') + '\' + Name;
  Result := FileExists(Path) and (CompareText(GetSHA256OfFile(Path), Digest) = 0);
end;

function CompletePayload(): Boolean;
begin
  Result :=
    MatchesPayloadFile('lotus.exe', '{#GetSHA256OfFile("..\target\release\lotus.exe")}') and
    MatchesPayloadFile('lotus-shell.exe', '{#GetSHA256OfFile("..\target\release\lotus-shell.exe")}') and
    MatchesPayloadFile('lotus-settings.exe', '{#GetSHA256OfFile("..\target\release\lotus-settings.exe")}') and
    MatchesPayloadFile('lotus-package.json', '{#GetSHA256OfFile(PackageDir + "\lotus-package.json")}') and
    MatchesPayloadFile('lotus-notices.txt', '{#GetSHA256OfFile(PackageDir + "\lotus-notices.txt")}') and
    MatchesPayloadFile('lotus-health.pending', '{#GetSHA256OfFile(FrameworkHealthMarker)}');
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
  if (UpdatingDesktop() and not SelectedLauncher()) or
     (not IsPayloadUpdate() and not MigrateDesktop and HasDesktopPolicy()) then
  begin
    Result := 'The desktop selection changed. Open Setup again.';
    Exit;
  end;
  WelcomeBeforeUpdate := WelcomeRegistered();
  if IsPayloadUpdate() then
  begin
    if not FileExists(ExpandConstant('{app}\lotus-shell.exe')) or
       not FileExists(ExpandConstant('{app}\unins000.exe')) or
       (DirExists(PayloadDir('')) and not CompletePayload()) then
    begin
      Result := 'Cannot stage this update. Check the installation folder and try again.';
      Exit;
    end;
  end;
  try
    ExtractTemporaryFile('lotus-shell.exe');
    if IsPayloadUpdate() and
       (not Exec(ExpandConstant('{tmp}\lotus-shell.exe'), '--check-installed-update',
            ExpandConstant('{tmp}'), SW_HIDE, ewWaitUntilTerminated, Status) or (Status <> 0)) then
    begin
      Result := 'This update must be newer than the installed and queued releases.';
      Exit;
    end;
    RequireSymbols('twinui.pcshell.pdb', '21EBF8C7535EEFCFFBA43869628C0C281',
      '4AD8DC221EEE815D5BC8AFB3AE02EFB6A24928245832DDE87ADBD82F762E2579');
    RequireSymbols('Windows.ImmersiveShell.ServiceProvider.pdb', '2A31853F6F12197771A606FD8E9F08571',
      '16312B262383EDC41C11234E84B94D730936DF6A483FD2646BBD84CBB4AA020D');
    if Exec(ExpandConstant('{tmp}\lotus-shell.exe'), '--verify-desktop',
            ExpandConstant('{tmp}'), SW_HIDE, ewWaitUntilTerminated, Status) then
      if Status = 0 then Result := '';
  except
    Result := 'Could not verify the Windows files. ' + GetExceptionMessage();
  end;
  if (Result = '') and MigrateDesktop then Result := RetireOldDesktop();
end;


function InitializeSetup(): Boolean;
var
  Answer: Integer;
  Version, Prompt: String;
begin
  if ExpandConstant('{param:RESTARTLOTUS|absent}') <> 'absent' then
  begin
    Log('Open the latest Lotus installer directly.');
    SuppressibleMsgBox('Open the latest Lotus installer directly.', mbError, MB_OK, IDOK);
    Result := False;
    Exit;
  end;
  Result := False;
  if IsPayloadUpdate() then
  begin
    Result := True;
    Exit;
  end;
  Prompt := '--installer --install';
  if HasDesktopPolicy() then
  begin
    if not SelectedLauncher() or not PreviousSetup(Version) then
    begin
      SuppressibleMsgBox('A different or unrecognized desktop is selected. Setup left it unchanged.', mbError, MB_OK, IDOK);
      Exit;
    end;
    { DisplayVersion may already reflect an unpublished payload. The extracted
      launcher checks the fixed binary and the actual selection instead. }
    if Pos('2.', Version) = 1 then
    begin
      ManualPayload := True;
      Prompt := '--installer --update';
    end
    else if (Version = '1.3.0') and not WizardSilent then
    begin
      MigrateDesktop := True;
      Prompt := '--installer --migrate';
    end
    else
    begin
      SuppressibleMsgBox('This desktop needs a compatible interactive installer.', mbError, MB_OK, IDOK);
      Exit;
    end;
  end
  else
  begin
    if not AcquireShellLease() then
    begin
      SuppressibleMsgBox('A different Lotus desktop is still running. No files were changed.', mbError, MB_OK, IDOK);
      Exit;
    end;
    { Snapshot before copying. The released 1.3 dock had no shell launcher.
      These files only change the prompt default, never authorize an update. }
    ExistingInstall := FileExists(ExpandConstant('{localappdata}\Programs\Lotus\lotus.exe')) or
      FileExists(ExpandConstant('{localappdata}\Programs\Lotus\lotus-shell.exe')) or
      FileExists(ExpandConstant('{localappdata}\Programs\Lotus\unins000.exe'));
    if ExistingInstall then Prompt := '--installer --reinstall';
  end;
  Result := True;
  if WizardSilent then Exit;

  { Closing the prompt, a crash or a missing runtime must never authorize Install. }
  Result := False;
  ExtractTemporaryFile('lotus-settings.exe');
  Prompt := Prompt + ' ' + IntToStr(SetupProcessId());
  if not Exec(ExpandConstant('{tmp}\lotus-settings.exe'), Prompt,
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
var
  Status: Integer;
  Command: String;
begin
  if CurStep <> ssPostInstall then Exit;
  if IsPayloadUpdate() and not CompletePayload() then
    RaiseException('The staged Lotus files do not match this installer.');
  if not IsPayloadUpdate() then RemoveLegacyStartupEntry();
  if IsPayloadUpdate() or UpdatingDesktop() then
  begin
    if WelcomeRegistered() then
      Log('Welcome handoff verified for the fixed launcher.')
    else if WelcomeBeforeUpdate then
      Log('Welcome handoff changed during setup. Check Lotus recovery settings.')
    else
      Log('Windows controls Welcome. Existing users can repair the handoff in Lotus.');
  end;
  if not UpdatingDesktop() then Exit;
  if ManualPayload then Command := '--stage-installed-update'
  else Command := '--upgrade-sign-in';
  if not Exec(PayloadDir('') + '\lotus-shell.exe', Command, PayloadDir(''),
      SW_HIDE, ewWaitUntilTerminated, Status) or (Status <> 0) then
    RaiseException('Could not confirm this update for sign-in. Check the Lotus desktop choice before signing out.');
end;

procedure CurPageChanged(CurPageID: Integer);
begin
  if WizardSilent then Exit;
  if CurPageID = wpFinished then
  begin
    if UpdatingDesktop() then
    begin
      WizardForm.FinishedHeadingLabel.Caption := 'Update ready';
      WizardForm.FinishedLabel.Caption := 'Takes effect at your next sign-in.';
    end
    else
    begin
      WizardForm.FinishedHeadingLabel.Caption := 'Lotus installed';
      if ExistingInstall then
        WizardForm.FinishedLabel.Caption := 'Keep Windows at sign-in or select Lotus below.'
      else
        WizardForm.FinishedLabel.Caption := 'Change this later in Lotus desktop choice.';
    end;
    WizardForm.NextButton.Caption := 'Done';
  end;
  { The branded prompt hands focus back once. Never keep Setup on top. }
  if (CurPageID = wpPreparing) or (CurPageID = wpInstalling) or
     (CurPageID = wpFinished) then
    if not FocusSetup(WizardForm.Handle) then Log('Windows kept the current foreground window.');
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  Status: Integer;
begin
  if CurUninstallStep = usUninstall then
  begin
    RemoveLegacyStartupEntry();
    { Remove the pointer only during a confirmed uninstall. Direct packages
      are outside Inno's file list. The helper verifies each one independently. }
    DeleteFile(ExpandConstant('{app}\lotus-release.json'));
    if not Exec(ExpandConstant('{app}\lotus-recovery.exe'), '--remove-update-files',
        ExpandConstant('{app}'), SW_HIDE, ewWaitUntilTerminated, Status) or (Status <> 0) then
      Log('Retained unverified update files.');
  end;
end;
