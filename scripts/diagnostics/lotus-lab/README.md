# One Lotus sign-in per checkpoint

Use only in the disposable, offline Windows 11 QEMU guest. The operator supplies
isolation, a clean Explorer checkpoint and an independent way to restore it.
The script checks the machine name, Windows token and marker. These checks
cannot establish that a machine is virtual or that networking is disconnected.

## Prepare

Sign in locally as `LOTUSLAB\Tester`. Place `lab.ps1`, `lotus-shell.exe`,
`lotus.exe`, `lotus-settings.exe` and an ordinary marker file named
`guest-only` directly in `C:\LotusLab`. Keep this directory trusted and
readable by Tester. Use binaries built for the intended trial. The harness
does not configure components or change Lotus's registration and hash checks.

Start from an unused profile with no HKCU
`Software\Microsoft\Windows\CurrentVersion\Policies\System\Shell` value,
no Lotus sign-in permissions and no `trial.log`. Keep the guest clock stable.
Take the checkpoint **before stage**. Use 64-bit Windows PowerShell 5.1 with
script execution permitted. Elevate as Tester for stage and undo.

## Run

From Explorer, preview and then stage in the guest.

```powershell
cd C:\LotusLab
.\lab.ps1
.\lab.ps1 stage
```

The default plan is read-only. All actions accept `-WhatIf`. Stage claims
`trial.log` exclusively, sets the current user's Shell string to the exact
launcher path, runs `--enable-sign-in` then `--try-native-once`, and verifies
the permissions. **Only continue on ARMED.** On a launcher failure it attempts
undo. On interruption or rollback failure, use undo or restore the checkpoint.

Manually sign out and sign in once. After about 30 seconds, open PowerShell
as Tester, for example through Task Manager, and run the following command.

```powershell
C:\LotusLab\lab.ps1 report
```

Capture the console with QMP. Report reads the current and previous Lotus logs
since staging, plus Windows events 26, 1000 and 1002 naming the dock or
supervisor. It shows the supervisor's logged dock readiness, trial consumption,
component creation order, controller result, last policy sample and recent
errors. The six expected names follow [the baseline](../../../docs/windows-shell-components.md).
Missing or dropped events leave gaps. Readiness describes a startup milestone.

For one identifiable active trial, report runs `--check-native-services` and
shows its PID, exit status and matching monitor and capture-item results.
Exit zero establishes the metadata check only. A timeout after 15 seconds
leaves the probe alone. A skipped check, timeout or missing evidence needs
investigation. Report may be repeated before undo within the same sign-in.

## Undo

After startup settles, or to cancel before sign-out, run as elevated Tester.

```powershell
C:\LotusLab\lab.ps1 undo
```

Undo validates the receipt SID and launcher SHA-256, checks the exact Shell
value and permission contents, runs `--cancel` for remaining permissions
(including restored daily permission), and removes only the owned Shell value.
An empty policy key may remain. The timestamped receipt records staging and
verified cleanup. Undo leaves the current desktop running. The harness never
signs out or restarts anything. If ownership changed, restore the checkpoint.
Restore it for each new trial, even after successful undo. Keep the receipt
in place until then.
