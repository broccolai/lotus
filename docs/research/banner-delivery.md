# Native notification banners in standalone Lotus

19 December 2026, Lotus `7e9b1bc`. **Visible delivery remains unverified.**
The strongest existing Lotus run reached a Windows dismissal callback without
a banner in any sampled frame. It predates the [controller event routing
repair](../windows-shell-components.md#window-events-and-hosted-apps-18-december)
in `68969ed`. Repeat that comparison on the current desktop before adding
another presenter or changing session startup.

## What the guest actually established

The evidence below is from saved offline runs under `D:/LotusVM/results`.
Times are from the fixture's `SHOW returned` to its observation callback in
`serial.log`. The Explorer directories use `E/`, the Lotus ones use `control/`.
The [original comparison](../explorer-parity.md#notification-comparison-18-december)
records the visible outcomes. These were separate sign-ins.

| Run | Windows and app evidence | Visible outcome |
| --- | --- | --- |
| Explorer `toast-20261217T115351489299Z` | Body click, activated at +7.120 s | Banner appeared and accepted the click |
| Explorer `toast-20261217T115804652542Z` | Close, dismissed with UserCanceled at +6.949 s | Banner appeared and accepted dismissal |
| desk18ab `snap-site-20261218T181256830112Z` | Stamp 0, Show returned, zero callbacks over 30 s. After session completion advanced the stamp to 1, another send timed out at +25.712 s | No user action demonstrated |
| desk18ac `snap-site-20261218T181528123394Z` | Completion before first send, TimedOut at +26.095 s | Delayed sampling makes frame times unreliable |
| desk18ad `snap-site-20261218T181735725102Z` | Completion before first send, Enabled after Show, ShellExperienceHost appeared, TimedOut at +26.083 s | Nine samples from +0.7 to +27 s missed any banner. A brief appearance between frames remains possible |

In desk18ad the embedded controller started successfully, skipped component
94, and the receipt showed no Explorer. The Application Manager window was
present. This comparison cannot establish whether Application Manager is
required. The fixture's own Hide can produce ApplicationHidden during cleanup
even after successful activation. Count only callbacks during observation.
Show returning establishes that the caller submitted the request. Neither
that return nor Enabled proves display, history insertion or user interaction.

## Follow the native view

Static trace of x64 `twinui.pcshell.dll` 10.0.26100.8875 with matching public
symbols (`06D692620003180BB9EE4DE2222CB6CF1`). These RVAs identify branches
on this build. They do not tell us which branches ran in the guest.

1. **Session readiness.** [Explorer's completion publication](../explorer-parity.md#trace-notes)
   reaches the toast manager through its session logon subscription.
   `OnTargetedMessage` calls `OnShellReady` at `0x1e0ebf`. The latter sets
   readiness and requests the new notification subscription at `0x5ae02`.
   TaskbarCreated and tray icon registration are independent.
2. **Notification and launch.** `NotificationStateChangedCallback` posts a
   targeted message at `0x5f1ac`. The new notification branch at `0x1e0ead`
   calls `OnNewNotification`, which calls `Launch` at `0x1e0f4f`. Launch has
   separate exits for shell readiness, shutdown, visible Action Center and
   device lockdown. It can call `CSingleViewShellExperience::Launch` at
   `0xa201c`. A running host alone cannot identify its active view.
3. **Placement and presentation.** The toast manager's `OnEventQueued`
   has separate calls to `PositionView` and `Show` at `0x1eb0c` and
   `0x1ebdb`. Placement can consult DynamicSafeWorkArea and monitor DPI.
   Single-view Show can defer the request at `0x12a6a4`, or call
   `ShowViewAsync` at `0x12a68a`. The latter can wait for window readiness
   at `0x128da7`. The matching client readiness handler retrieves a pending
   request at `0x129ddb` and calls `ShowView` at `0x129de5`. This is why
   the [dock's event destination](../../crates/lotus-windows/src/desktop/host.rs)
   matters to the comparison. Its effect on this view remains unknown.
4. **Two different timeouts.** After successful single-view launch, one
   branch arms SetThreadpoolTimer at `0xa2053` with a relative due time of
   −600,000,000 units of 100 ns (60 s). Its callback at `0x383560` posts
   kind 3, dispatched at `0x1e0e89` to `OnToastShowPendingTimerTick`, which
   calls Hide at `0x385777`. The fixture's roughly 26-second TimedOut
   callback cannot by itself diagnose expiry of that 60-second timer.

## Smallest next comparison

Use the existing registered fixture in fresh offline guests with the same
build, unlocked desktop, monitor, scale, banner settings and Do Not Disturb
state. Keep private apps closed. Record the shell receipt, controller skips,
Application Manager presence and the view event destination and result.

1. Establish the Explorer control. Repeat on current standalone Lotus without
   changing readiness. In a separate disposable Lotus sign-in repeat desk18ad's
   single session completion step after the desktop responds if the stamp is
   still zero. Record both stamps. Leave normal sign-in untouched.
2. Sample before Show and every 250 ms for 30 s from submission. For
   ShellExperienceHost include hidden top-level and child windows, class,
   PID, parent, bounds, monitor work area, visibility and DWM cloak state.
   Omit titles and payloads. Compare with timestamped fixture-only frames.
   A missing window, a cloaked or off-screen window and a visible but blank
   surface call for different follow-ups.
3. Only with a visible banner, click its body and verify activation. On a
   separate send use its close button and verify UserCanceled. Record any
   disappearance without input separately. Keep cleanup outside observation.

Keep session completion guest-only. It has other consumers, and these runs
establish neither safe publication timing nor a visible fix. No evidence
supports changing the tray, forcing a window visible or replaying toast data.
