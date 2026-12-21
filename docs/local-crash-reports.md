# Local crash reports

Run `powershell.exe -NoProfile -File scripts/diagnostics/read-crashes.ps1` from
the repository. It reads the current and previous Lotus log and lists local dump
timestamps and sizes. It does not read dump contents. No uploads are performed.

The supervisor records nonzero desktop and dock exits, including the stage,
exit status, lifetime and component version. The root launcher can also record
a failed versioned supervisor once the launcher itself has been updated.
The log header version belongs to the observer. During a rolling update it
can differ from the payload. A timeout, intentional termination or nonzero
exit is not proof of an unhandled exception. A panic hook can also see caught
panics. A fail-fast may skip that hook and every in-process cleanup path.

## Optional Windows dumps

Use 64-bit PowerShell to run `scripts/diagnostics/local-crash-dumps.ps1`.
The default command just checks configuration. From an administrator console,
`-Action Enable` requests Windows LocalDumps for lotus-shell.exe, lotus.exe and
lotus-settings.exe across all accounts, including other copies with those names.
It requests three minidumps per executable per user under
`%LOCALAPPDATA%\Lotus\crashes\<executable>`. `-Action Undo` removes matching
configuration only. Existing dumps remain. Neither action changes global
reporting. Missing Windows components can prevent dump creation even when
the keys are present. See [Microsoft LocalDumps](https://learn.microsoft.com/windows/win32/wer/collecting-user-mode-dumps).

## Optional desktop monitor

For a supervised debugging session only, compile from an x64 MSVC developer
prompt in a trusted output directory with the Windows SDK installed.

```
cl /nologo /W4 /WX /EHsc /std:c++17 <repo>\scripts\diagnostics\desktop-crash-monitor.cpp
desktop-crash-monitor.exe --check
desktop-crash-monitor.exe --watch
```

Run unelevated. The monitor checks the shell window, Lotus readiness marker and
installed image path. Watch attaches a debugger to that desktop child only.
This can affect timing and exception handling. Use a second console to run
`desktop-crash-monitor.exe --stop` to detach. Do not kill the monitor.
It exits on the first unhandled exception or process exit. It does not follow a
replacement desktop. It writes a MiniDumpNormal file to the first free slot in
`%LOCALAPPDATA%\Lotus\crashes\monitor` and refuses to start if all three
slots are occupied. The monitor is not part of Setup or sign-in.

Dumps can contain private stack memory, file paths and process information.
Keep them local. Review even the text summary before sharing it. The existing
support export excludes raw dumps and arbitrary log details.
