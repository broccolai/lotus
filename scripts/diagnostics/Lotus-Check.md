# Checking Lotus around a Windows update

Run [Lotus-Check.cmd](Lotus-Check.cmd) as the user who signs in, before updating
Windows and again after servicing finishes. The single file works offline.
Use `Lotus-Check.cmd --no-pause` from a command prompt to get an exit code.
It does not start Lotus, exercise private interfaces, download symbols, repair
files or change the desktop choice.

| Exit | What to do |
| --- | --- |
| 0 | Static desktop checks passed against the Lotus 2 pre.10 reference. Read any separate packaged startup warning. Sign-in, Snap and visible behavior remain untested. |
| 1 | The check could not finish. Preserve the current selection and check access from the correct account. |
| 2 | Resolve the reported platform, edition, policy, installation, registration or Windows file issue first. Keep Explorer selected if already using Windows. |
| 3 | Only the symbol cache blocks desktop file verification. A matching Setup can download and verify both PDBs during installation or upgrade. Setup may decline an already installed version. |
| 4 | The selected launcher lacks its Welcome registration. Use **Desktop at sign-in > Repair** if offered in the current Lotus desktop. |

## Reading a mixed result

- Microsoft lists the [Custom User Interface policy](https://learn.microsoft.com/en-us/windows/client-management/mdm/policy-csp-admx-winlogon#customshell)
  for Pro, Enterprise, Education and IoT Enterprise. Home may ignore it. Edition
  and 26H2 targeting are conservative diagnostic checks. Setup has its own gates.
- The [26H2 evidence](../../docs/research/windows-26h2.md) shows why individual
  DLL versions can differ from the OS build. Compare the five hashes separately.
  A new UBR alone neither verifies nor invalidates a mapping. A changed controller
  DLL or COM server takes priority over missing symbols. Keep Windows files and
  registrations intact and look for a Lotus release verified for the new files.
- [Desktop verification](../../windows/native/src/desktop/host/setup.rs) checks
  Shell32, three controller DLLs, nine COM mappings and two cached symbols.
  [Packaged startup](../../windows/native/src/desktop/host/startup/packaged.rs)
  checks a separate DLL and two WinRT mappings. Its failure can skip startup
  tasks without blocking desktop verification.
- The fixed launcher owns policy and the [Welcome handoff](../../docs/research/explorer-logon.md).
  A [release receipt](../../windows/native/src/update/delivery.rs) can select a
  newer supervisor at sign-in while the running dock or Settings differs.
  Setup's version and the newest directory cannot identify the running version.
  The check inspects receipt shape and file presence only. It cannot authenticate
  installed binaries, validate permissions or determine which version is running.
  Never point policy directly at a release directory.

## Returning to Explorer

For a standard Lotus selection, open **Lotus desktop choice**, confirm restore
with the same account, then sign out and back into Windows before uninstalling.
If the dock is unavailable, use **Ctrl+Shift+Esc > Run new task** and enter
`"%LOCALAPPDATA%\Programs\Lotus\lotus-shell.exe" --choose-desktop`.
If the fixed launcher is missing, follow the [missing-launcher instructions](../../installer/standalone-setup.txt).
Opening a folder alone does not restore sign-in. Leave managed, unquoted or
otherwise nonstandard shell values to their owner. The restore helper requires
the exact quoted launcher command originally written by Lotus.
