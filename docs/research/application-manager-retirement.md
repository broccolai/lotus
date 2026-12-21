# Retiring the Application Manager workaround on Home and Pro

21 December 2026 · Lotus v2 pre.10 baseline `dce6da4` · Windows 11 x64 26300.10253

**Keep the existing Full sign-in path.** No supported Explorer-free host found
on either edition supplies native edge Snap, top layouts, Assist and hosted
app presentation together. The practical exit is to let Explorer own sign-in
and run Lotus as an application, if retaining the Windows taskbar and tray is
acceptable. That would retire the workaround for those sessions. Deleting it
from Lotus also requires retiring or replacing every embedded host entry.

## Where ownership matters

Explorer distinguishes desktop startup from opening a folder. On its desktop
path it creates the desktop and tray, starts the immersive controller and
signals startup completion. See the [Explorer sign-in trace](explorer-logon.md).
The local Explorer SHA-256 matches the [26300.10253 inventory](native-dock-views.md).
Opening a folder or finding a running shell helper does not establish this
ownership. A second desktop would conflict with [Lotus startup guards](../../windows/native/src/desktop.rs).

On this revision [permission selection](../../shell/app/src/supervisor/permission.rs)
already separates ordinary daily use from Full. Without native permission,
ordinary daily can use `DesktopOnly` and the Shell32 browser. An interrupted
native session can instead get wallpaper. Full requires both grants and
refuses failed compatibility verification. Preserve that distinction. Silently
substituting browser-only for Full would lose native functionality.

Both recurring branches in [Session::begin](../../shell/app/src/supervisor/session.rs)
reach the same [controller entry](../../windows/native/src/desktop/host/controller.rs).
The [embedded host](../../vendor/nickel-uwu/src/host.rs) reserves Win+Z,
enables AutoPresent and requires the [band redirect](../../vendor/nickel-uwu/src/fallback_band1.rs)
before controller startup. The redirect covers **every band 12 request through
that PC shell import** in the process, mapping it to band 1 for the host
lifetime. Its counter cannot identify callers. Moving ownership to the child,
disabling extra broker publication (already off), changing the separate
[touch keyboard exclusion](../../vendor/nickel-uwu/src/controller.rs) or
removing the presenter does not remove the installation. There is no evidence
that shortening its lifetime or restricting it to one caller is safe.

### Current image check

Offline LLVM inspection of System32 `twinui.pcshell.dll` 10.0.26100.9278,
SHA-256 `9F86CDEA28FAB3AB287EBC93EA70F4E9BFFFE44095B14FC29E973E48F857C00E`.
The cached Microsoft PDB and PE share GUID `21EBF8C7-535E-EFCF-FBA4-3869628C0C28`.
CodeView and PDB DBI ages are both 1 (PDB info stream age 2).
These are image-relative observations, for comparison after servicing.

* In `CApplicationManager::_InitializeIAMSubcomponents`, the fallback factory
  call at `0x1125d5` has a failure route to `CCriticalFailureHandler::HandleFailure`
  at `0x112616` with line argument **5040**. The old 4999 signature would miss it.
* `CFallbackWindow::RuntimeClassInitialize` at `0x1d0534` still pairs
  `ApplicationManager_ImmersiveShellWindow` with band 12. The special-window
  helper calls the `CreateWindowInBand` import at `0x1d071c` and checks for null.
* The [earlier diagnosis](../application-manager-startup.md) traced the denial
  to broker classification, separate from desktop registration, and documented
  fail-fast risk. This check confirms the current request and error path only.
  It does not revalidate the kernel decision or establish a current crash.
  Do not try an unmodified start on a daily desktop to find out.

Lotus already owns window tracking, dock selection, search and switching.
The remaining constraint is Windows' own [Snap service chain](../native-snap-tree.md).
Snap 44 can initialize while View Manager 6 fails its IAM 4 lookup. Neither
an HWND list nor monitor and capture readiness proves live Assist candidates.
Separately, [hosted app evidence](../windows-shell-components.md) includes a
splash without usable content when presentation was disabled. That comparison
did not isolate IAM. Require working presentation even if Snap succeeds.

## Ranked choices

1. **Explorer sign-in plus Lotus companion, Home and Pro.** The only candidate
   here that keeps the ordinary Windows session and removes Lotus controller
   ownership. Leave desktop, startup dispatch, tray callbacks, view events,
   presentation and native shortcuts with Windows. Keep Lotus UI and tracker.
   No standalone supervisor, controller, relay, presenter or Win+Z reservation.
   A reserved dock would need [appbar negotiation](https://learn.microsoft.com/en-us/windows/win32/shell/application-desktop-toolbars)
   and removal on exit. The [current work-area lease](../../windows/native/src/desktop/work_area.rs)
   uses a sign-in-only system setting. Preserve that guard. If an exclusive
   Lotus desktop is mandatory, reject this option before implementation.
2. **Contain the workaround to explicit native sessions.** This is already
   substantially implemented. Keep controller-free daily and recovery paths
   independent of the redirect and symbol cache. Use browser-only as a
   negative control for future evidence, never as a native Snap replacement.
   This narrows exposure but leaves Full dependent on the workaround.
3. **Reopen standalone retirement only for a changed platform contract.**
   Require a documented Home/Pro host supplying session services or a Windows
   change removing the privileged requirement with a supported startup path.
   A changed DLL hash, new class registration or successful controller start
   alone meets neither condition.

| Microsoft option | Why it does not fill the standalone gap |
| --- | --- |
| [Custom User Interface](https://learn.microsoft.com/en-us/windows/client-management/mdm/policy-csp-admx-winlogon#customshell) | The policy lists Pro and omits Home. It selects a program in place of Explorer. It promises no broker identity or Windows controller. Registry behavior alone cannot establish Home support. |
| [Assigned Access](https://learn.microsoft.com/en-us/windows/configuration/assigned-access/) | Pro is listed, Home is absent. Single-app kiosk excludes the daily multi-window workflow. Restricted desktop retains Windows UI and limits allowed applications. Neither offers a general controller host for Lotus. |
| [Shell Launcher v2](https://learn.microsoft.com/en-us/windows/configuration/shell-launcher/) | Enterprise, Education and IoT Enterprise families only. The earlier CustomShellHost trace is a useful ownership comparison. File presence proves neither entitlement nor Assist. |
| [Snap layout integration](https://learn.microsoft.com/en-us/windows/apps/desktop/modernize/ui/apply-snap-layout-menu) | Makes an eligible app window participate in Windows layouts. It supplies no session-wide arrangement or candidate service. |

## Smallest experiment that changes the decision

**Proposed only.** If coexistence is acceptable, use one disposable Pro
26300.10253 Explorer sign-in, one monitor, Snap and Assist already enabled,
two ordinary resizable windows A and B, and a pinned `dce6da4` release dock.
No policy changes or standalone launch. Allow ten minutes and one Preview
restart. Record shell and primary tray HWND/PID, monitor work area, foreground
window, visible bounds and screenshots at each stage.

1. **Control.** With Explorer alone, drag A to a side, choose B from Assist,
   then restore both and commit a top two-column layout with B in the free
   zone. Record both final arrangements. Open Settings Home, navigate,
   minimize, restore, close and reopen Display. A failed control is inconclusive.
2. **Comparison.** Start `lotus.exe --test-mode` once. Confirm Preview and a
   responsive dock, activate A through the dock and repeat the control.
   Restart Preview once, close B, create C and repeat with C. Require C to be
   offered and B absent. Quit Preview and recheck ownership and work area.
3. **Go to companion design only** if all six arrangements commit, each
   selected second window receives focus, each pair matches the control zones
   within the same visible frame margins, and Settings accepts input and
   redraws in all three rounds. Require unchanged Explorer ownership and
   work area, zero Lotus tray receivers or supervisors, and no inaccessible
   taskbar, dock or snapped controls. Stop on ownership change, duplicate
   shell, hang, crash, elevation prompt or time limit. Any comparison failure
   blocks promotion. Preserve the first discrepancy and end the guest run.

[Argument parsing](../../windows/native/src/system/startup.rs) and
[launch preparation](../../shell/app/src/startup/profile.rs) select Preview
with `--test-mode`. Standard `--normal-mode` returns early or requires a
supervisor. Preview can seed [separate preferences](../../shell/core/src/session.rs)
from live settings, so record shortcut choices. [Preview desktop services](../../shell/app/src/desktop.rs)
omit Lotus tray activity and Show Desktop, and lack supervised native flyout
routing. A pass proves coexistence for the observed workflows only.

**Deletion gate.** Before moving daily users, require explicit acceptance of
Windows tray/taskbar ownership and a production companion profile with its
own startup, update health, exit and rollback. Repeat the comparison on both
Home and Pro across two clean sign-ins each, including mixed DPI and a rotated
display. Require one startup per registration, usable tray and flyouts, delayed
screenshot paste, correct dock reservation and release, and no duplicate
shortcut handling. Keep standalone users on their selected path. Remove the
redirect only when no shipped mode or retained diagnostic calls the dependent
host and the replacement passes these gates. No runtime or VM result is
claimed here.
