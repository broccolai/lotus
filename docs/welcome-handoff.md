# Optional Welcome handoff

Leave this off for routine deployment. The [desktop switch](explorer-parity.md)
is undocumented. Delegation lets Lotus reveal the desktop after the first
responsive dock frame, subject to policy and desktop ownership checks. It
doesn't shorten startup. On the 26100 guest, build `a7ee650` with sign-in
permissions absent recovered to Explorer unaided in about six seconds.
That exercise did **not** cover a hard crash before the signal. Welcome
could remain waiting. Verify that failure case in isolation and arrange
independent admin recovery before considering a rollout.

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

    HKLM\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Winlogon\ShellPrograms\<full launcher path>

At the next planned sign-in check the reveal visually and look for
`shell.desktop_switch` reporting `Desktop switch signalled after first frame`.
For a versioned update, check the supervisor in the selected release as well as
the fixed launcher before enabling delegation. The registry key always names
the fixed launcher. Versioned supervisors through 2.0.0-pre.4 looked under
their own release directory and could miss the signal. Leave delegation off
on those builds. A log entry of `Windows controls desktop reveal` means Lotus
did not find an enabled handoff for the selected launcher.
Registry readback and timing alone cannot establish success.

## Undo

Undo **before** changing shell policy or reverting the build.
Use the same elevated account. Undo checks the selected launcher path even
if a failed startup consumed permission or the installation is damaged.
It removes only the exact DWORD 1 and leaves keys in place.
Other types or values cause refusal. Repeating either change is harmless.

```powershell
& .\scripts\diagnostics\welcome-handoff.ps1 -Action Undo
```

If the setup is no longer eligible, use independent admin recovery to inspect
the recorded full path and remove only that delegation value if still DWORD 1.
