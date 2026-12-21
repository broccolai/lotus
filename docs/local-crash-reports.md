# Local crash reports

## Open the automatic report

Press Win+R and open `%LOCALAPPDATA%\Lotus\crashes`. Read `timeline.txt` in
Notepad, then `timeline.previous.txt` for older events. Each holds up to 64 KiB.
These files are written by the observing parent, independently of Windows Error
Reporting, dump settings and the child's panic hook. No setup, debugger, network
connection or upload is involved. The first event creates the folder.

From a repository checkout, this read-only command also merges panic markers
and older exits from both application logs and lists dump times and sizes.
It does not read dump contents or print arbitrary log messages.

```powershell
powershell.exe -NoProfile -ExecutionPolicy Bypass -File scripts/diagnostics/read-crashes.ps1
```

## Read an incident

Find the local time and follow the same `observer_pid`. The observer is the
parent process. `role`, `pid` and `version` identify the child and its selected
release directory, assuming the observer's version for an unversioned sibling.
For example, a pre.7 supervisor can start a pre.7 DesktopView and a pre.10 Dock.
Check each component's latest Started and Ready rows. DesktopView includes
native services and DesktopOnly runs the browser alone. The desktop thread ID
at readiness identifies the registered shell window owner.

* SpawnFailed means process creation failed. PID zero is a placeholder and
  win32 gives the OS error when available. An exit during Starting or Replacing
  occurred before observed readiness. A timeout can lead to forced termination.
* Exit shows the full unsigned Windows status. elapsed_ms measures time since
  the launch attempt until observation. When available, lifetime_ms and cpu_ms
  come from Windows process creation, exit and CPU times on the retained handle.
  CPU time sums all threads. The supervisor may notice an exit on a later tick.
* For desktop recovery look for Replacing / Started with a new PID, then
  Replaced / Ready. RecoveryUnavailable means the supervisor lost the view.
  For dock failures follow Retry through the next Started and Ready, or
  RetriesExhausted. A retry decision alone does not establish recovery.
* A panic marker means the Rust panic hook ran, even for a caught panic.
  A fail-fast can bypass every hook. Status `0xC0000409` is consistent with
  fail-fast. An exit code alone cannot establish the exception, subcode,
  faulting module, stack or cause. A process can also return a status explicitly.

The updated supervisor must be running to observe dock and desktop events.
An updated root launcher can observe a separate versioned supervisor. An
unobserved process cannot report its own sudden death reliably. Existing
installations gain no retroactive evidence. Writes are best effort. An
unwritable timeline leaves nonzero exits in the normal numeric log when
possible. The support export retains those numeric states. The local timeline
contains no paths, window titles, command lines, panic text or memory.

## Capture a supervised crash without Windows Error Reporting

For an x64 diagnostic session, pick the failing role from the timeline. Run
these commands from the checkout as the affected user. The first command
only shows status. The second arms the next and subsequent supervised launches.

```powershell
powershell.exe -NoProfile -ExecutionPolicy Bypass -File scripts/diagnostics/local-crash-stacks.ps1
powershell.exe -NoProfile -ExecutionPolicy Bypass -File scripts/diagnostics/local-crash-stacks.ps1 -Action Enable -Role DesktopView
```

The updated parent must launch the child. Use the next normal sign-in or
supervised restart. No running process is attached or restarted by the script.
Choose DesktopView, DesktopOnly, Dock or Supervisor. Supervisor applies only
when the root launcher starts a separate versioned supervisor. This cannot
capture the root itself, unsupervised launches, Settings or unrelated apps.
The per-user setting covers all copies with this feature under that profile.

Capture is off by default. An empty `<Role>.enabled` file under
`%LOCALAPPDATA%\Lotus\crashes\stacks` opts in. The parent creates just that
child under the Windows debugger and blocks one worker thread waiting for
events. Descendants are excluded. Debugging can change timing, exception
handling and other software's behavior. Avoid running other debuggers or
the desktop monitor on the same child. After reproducing, disarm the role.
This affects future launches. An existing observer stays until its child exits.

```powershell
powershell.exe -NoProfile -ExecutionPolicy Bypass -File scripts/diagnostics/local-crash-stacks.ps1 -Action Disable -Role DesktopView
```

* Look for CaptureStarted with the child's PID. CaptureUnavailable means
  observation failed or stopped. Launch falls back to ordinary supervision
  if debugger creation fails.
* An Unhandled row records the second-chance exception, thread and dump slot.
  For 0xC0000409, fast_fail is the first exception parameter when present.
  Capture is an independent observation stage. Use the surrounding Ready
  and Exit events to determine the lifecycle stage. A plain exit or forced
  termination can leave only an Exit row.
* Slots 1 through 3 are shared across roles. The first free `child-N.dmp`
  receives a normal minidump while the faulting thread is stopped. Existing
  dumps are never overwritten. Slot 0 means no dump was saved. Check free
  slots, permissions, disk space and the system DbgHelp DLL. Move or delete
  old dumps manually. An interrupted write can leave an incomplete file.
  Dump size varies with thread stacks. Disabling preserves existing evidence.

Dumps can include sensitive memory, paths and process information. No upload,
registry changes, service, elevation or symbol download is required. Keep
dumps and private symbols local and outside support reports.

### Read the stack offline

To identify the fault site without installing a debugger, use the slot number
from Unhandled. This explicitly reads the local dump and displays the exception,
thread, fail-fast parameter, module basename, image-relative address (RVA)
and PDB identifier when available. It never opens paths embedded in the dump.
Review the module name before sharing.

```powershell
powershell.exe -NoProfile -ExecutionPolicy Bypass -File scripts/diagnostics/read-crash-site.ps1 -Slot 1
```

The local v2 prerelease script builds optimized binaries with line information
and saves the exact EXE/PDB pairs and source commit under
`dist\<tag>-<id>\local-symbols`, beside the published bundle. Preserve this
private directory before cleaning build outputs. For a manual build use
`cargo build --release --locked --config profile.release.debug=1 -p lotus-app -p lotus-settings-window`
and save the pairs from `target\release` immediately. Use the faulting child's
build, which can differ from the parent. Rebuilding a tag need not reproduce
the PDB identifier. Earlier releases may lack matching symbols.

Open the dump with a local debugger configured for local symbols only.
For example, with x64 CDB and the matching folder as the current directory,
run `cdb -y . -i . -z <dump-path>` and enter the following commands.

```text
.reload /f
.exr -1
.ecxr
kv
lmv m lotus*
q
```

Check the module and PDB match before relying on source lines. Never force a
mismatched PDB. Optimizations, missing system symbols and stack damage may
limit unwinding. The fail-fast site can be downstream of the original fault.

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
