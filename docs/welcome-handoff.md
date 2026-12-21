# Welcome handoff

Choosing Lotus registers the fixed launcher during the same Windows approval
as desktop selection. [Restoring Windows at sign-in](standalone-shell.md#return-to-windows)
removes the Lotus policy first, then tries to remove that launcher's DWORD 1.
Other values are left alone. A versioned update keeps
the fixed launcher and checks the registration without elevating. For an
existing installation with no registration, open **About > Tools and recovery**
in Settings and choose **Desktop at sign-in > Repair**. Approve with the same account.

This undocumented handoff delays desktop reveal until the first responsive
dock frame. It does not shorten startup. A temporary helper waits for the
supervisor to confirm the signal. If the supervisor exits first, the helper
releases Welcome and checks for an existing desktop before attempting Explorer.
After 15 seconds it releases Welcome without starting a competing desktop.
The helper cannot cover a launcher that never runs or a failure before the
helper starts. A live crash before the signal remains unverified. The earlier
26100 guest recovered to Explorer in about six seconds with missing grants,
which tested only orderly fallback.

The following diagnostic is for manual inspection and recovery.
Use the installed desktop choice for normal changes.

## Preview

Run from the repository root as the user who already selected Lotus.
The [helper](../scripts/diagnostics/welcome-handoff.ps1) defaults to read-only.

```powershell
$helper = '.\scripts\diagnostics\welcome-handoff.ps1'
& $helper
```

It accepts only the user's exact Shell policy for `lotus-shell.exe` under
`%LOCALAPPDATA%\Programs\LotusShell` or `...\Programs\Lotus`, with the dock
and Settings present. It requires matching daily permission, allows matching
recurring native permission and rejects pending or one-use markers. It never
changes these choices. Keep sign-in, deployment and policy edits idle throughout.

## Explicit changes

Only with approval, use an elevated PowerShell under **the same account**.
The helper never elevates itself. From the repository root, use the frozen,
reviewed release build that implements the signal. Confirm all three installed
files against the [deployment checklist](deployment-checklist.md). Obtain the
launcher digest independently of the installed copy.

```powershell
$helper = '.\scripts\diagnostics\welcome-handoff.ps1'
$sha = (Get-FileHash -LiteralPath .\target\release\lotus-shell.exe -Algorithm SHA256).Hash
& $helper -ExpectedLauncherSha256 $sha
```

Confirm the exact path and an absent value. Enable only for that approved build.

```powershell
& $helper -Action Enable -ExpectedLauncherSha256 $sha
```

This sets only `HandlesShellDesktopSwitchEvent` to DWORD `1` in the 64-bit
machine key below. The separate basename initialization wait is untouched.

    HKLM\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Winlogon\ShellPrograms\<exact Shell command, including any quotes>

For example, when the policy contains `"C:\Programs\Lotus\lotus-shell.exe"`,
the subkey ends in `ShellPrograms\"C:\Programs\Lotus\lotus-shell.exe"`.
Both quote characters are part of the key. Through pre.13, Repair checked
the path without quotes even for quoted commands. That value alone could
make Lotus report success after Windows had already left Welcome. Use
Repair in the updated installation once. Do not enable a quoted registration
manually for an older supervisor that only checks the unquoted key.

At the next planned sign-in check the reveal visually and look for
`shell.desktop_switch` reporting `Desktop switch signalled after first frame`.
For a versioned update, check the supervisor in the selected release as well as
the fixed launcher before enabling delegation. The registry key always names
the fixed launcher. Versioned supervisors through 2.0.0-pre.4 looked under
their own release directory and could miss the signal. Leave delegation off
on those builds. A log entry of `Windows controls desktop reveal` means Lotus
could not confirm delegation or open the existing session event.
Registry readback and timing alone cannot establish success.

## Undo

Returning for this session only leaves the registration intact. When restoring
future sign-ins, a locked machine key can leave the registration behind.
Check diagnostics for `setup.welcome_cleanup` if cleanup fails.
For manual rollback, undo **before** changing policy or reverting the build.
Use the same elevated account. Undo checks the selected launcher path even
if a failed startup consumed permission or the installation is damaged.
It removes only the exact DWORD 1 and leaves keys in place.
Other types or values cause refusal. Repeating either change is harmless.

```powershell
& .\scripts\diagnostics\welcome-handoff.ps1 -Action Undo
```

If the setup is no longer eligible, use independent admin recovery to inspect
the recorded full path and remove only that delegation value if still DWORD 1.
