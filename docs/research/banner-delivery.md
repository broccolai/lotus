# Native notification banners in standalone Lotus

19 December 2026. **Standalone Lotus reached a sized but shell-cloaked
CoreWindow.** The dock and controller now forward two missing Windows
presentation events. Visible delivery and callbacks still need a guest
comparison with both binaries updated. Normal session startup is unchanged.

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

## Current desktop comparison, 19 December

Saved `snap-site-20261219T…Z/control/` runs on 26100.8875 used the same
registered fixture and 1280 × 800 display. Compare `serial.log`, `show.log`
and the send captures. An equals sign repeats the prior window sample.

| Run suffix | Session stamp | Evidence |
| --- | --- | --- |
| `163237746966` Explorer | 1 → 1 | Visible banner, activated on send 1 and UserCanceled on send 2. The enumeration missed the host's windows even during presentation. |
| `163651744456` Lotus `7e9b1bc` | 0 → 0 | Show returned, Enabled, no observed ShellExperienceHost, banner or callback in 30 s. |
| `163949207045` same Lotus with guest completion | 0 → 1 | Host at +290 ms, two CoreWindows at +515 ms. At +1003 ms window `0x20084` occupied (884,648)–(1280,800), visible flag set, DWM cloak 2. No banner in `send1-01500.png`. TimedOut at +26.225 s from Show begin, height zero at +26.514 s. |

The resized window stayed shell-cloaked in every sample. Its bounds overlap
the display above the Lotus work area edge (y=736), so off-screen placement
alone cannot explain the missing pixels. The Application Manager window
was present. No per-event trace identifies the actual wait flags in this run.

### Why the notification state differs

On this build shell32!SHQueryUserNotificationState (`0x105ab0`) initializes
the output to 2, finds Shell_TrayWnd and sends `0x4ef` with zero parameters
via SendMessageTimeoutW. A successful send copies the reply verbatim.
Explorer's CTray::QueryUserNotificationState checks several conditions before
its available branch returns 5 at `0x11179`. The [Lotus receiver](../../crates/lotus-windows/src/desktop/notification_area.rs)
leaves this message to DefWindowProcW, explaining the observed success with
value 0. Matching preference samples and that zero cannot establish Do Not
Disturb state. Returning a constant 5 would discard Explorer's conditions.

### The missing readiness events

The following x64 call sites use matching image and public symbol data.
They explain the change independently of the particular guest HWND.

* In win32kfull, NtUserLayoutCompleted passes `0x26` and the HWND to
  PostIAMShellHookMessage at `0x23954e`. SetWindowCompositionFreezeSWR
  passes `0x24` and the HWND on unfreeze at `0x254e9`. Both are scalar.
  Delivery is conditional. No event should be fabricated from a resize.
* Explorer's Taskbar.dll CTaskBand::v_WndProc calls its local handler at
  `0x21aa2`, checks `0x26` for TrayForwardedIAMLayoutCompleted telemetry,
  then forwards the original code and HWND through service slot 5 at
  `0x21b0d`. The service and interface at `0x96088`–`0x9609d` match
  Lotus's lifecycle_service. Both codes occur in twinui's
  CImmersiveShellHookService::PostShellHookMessage table at `0x409f30`.
* In twinui.pcshell, UwpWindowEventDispatcher::OnShellHookMessage
  (`0x23a9ba`) selects exactly `0x24` and `0x26` on this branch, looks up
  the wrapper by HWND and calls its slot at byte offset `0x148`.
  UwpWindowWrapperBase::HandlePresentationReadinessChange calls
  UwpWindowReadyState::HandleShellHook at `0x1a5b85`. Layout completion
  clears bit 2, which SetWindow and PosChanged can set. Unfreeze clears
  bit 4. Windows rechecks readiness before notifying the waiting client.
* At `7e9b1bc` both the [dock filter](../../crates/lotus-windows/src/desktop/notification_area/minimize.rs)
  and [controller](../../vendor/nickel-uwu/src/host.rs) dropped these events.
  They now use one allowlist. Registered message checks, owner validation,
  asynchronous delivery and the native service call are unchanged.
  [AutoPresent](../../vendor/nickel-uwu/src/auto_present.rs) pairs hosted
  application frames with their clients. A standalone shell view has no such
  frame to repair. Leave its visibility and focus to Windows.

## Verify in a disposable guest

Update the dock and controller together. Repeat the untouched and single
completion runs separately. Keep the completion step guest-only. The new
route cannot start a presenter before the Windows subscription is active.

1. Keep the same fixture, display and policy. Sample every 250 ms as before.
   For each fixture host CoreWindow record the existing geometry and cloak
   plus whether GetPropW for `CoreWindowResizeManager_ShouldWaitForLayoutCompletion`
   equals 1 (helper at `0x202e0c`). Record the HRESULT and four-byte value
   of DwmGetWindowAttribute attribute 15 (`0x137237`). These are the inputs
   to the layout and freeze checks, not the internal wait bits. Omit titles
   and payloads. Missing enumeration alone is inconclusive.
2. If still hidden, trace code, HWND and relative time at dock receipt,
   validated PostMessageW result and controller post_lifecycle HRESULT for
   `0x24` and `0x26` in a disposable diagnostic build. Match the resized
   HWND. Distinguish absent input, failed routing and accepted posts before
   investigating later presentation. A successful post cannot prove display.
3. Require a visible frame and a body click yielding activation, then a new
   send with explicit close yielding UserCanceled. Separate cleanup. Check
   Settings restore and input because the readiness route serves other views.
