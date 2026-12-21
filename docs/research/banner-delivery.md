# Native notification banners in standalone Lotus

21 December 2026. **Visible Lotus delivery is still unverified.** The
current route already forwards both readiness events. On 26H2 Windows
checks the desktop's Application Manager thread **before** choosing how
to deliver either event. A healthy Lotus controller alone cannot establish
delivery. The [paired observer](#paired-guest-observation) samples both
change stamps and checks the task-list destination separately from the
controller without signalling readiness or forcing presentation.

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
   the [dock's event destination](../../windows/native/src/desktop/host.rs)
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
its available branch returns 5 at `0x11179`. The [Lotus receiver](../../windows/native/src/desktop/notification_area.rs)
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
* At `7e9b1bc` both the [dock filter](../../windows/native/src/desktop/notification_area/minimize.rs)
  and [controller](../../vendor/nickel-uwu/src/host.rs) dropped these events.
  They now use one allowlist. Registered message checks, owner validation,
  asynchronous delivery and the native service call are unchanged.
  [AutoPresent](../../vendor/nickel-uwu/src/auto_present.rs) pairs hosted
  application frames with their clients. A standalone shell view has no such
  frame to repair. Leave its visibility and focus to Windows.

## What changed by pre.10, 21 December

For the 26300.10253 comparison I checked the local x64 images against the
[image hashes and symbol keys](native-dock-views.md#evidence-boundary-and-reproduction).
Both PE CodeView GUIDs matched PDB stream 1 and both DBI ages were 1.
The following are **new RVAs** from S_PUB32 records and RIP-relative
operands on these images. The 19 December addresses above are historical.

* Explorer 26100.8875, `CLogonTaskFramework::NotifyShellCompletionIfNecessary`
  at `0x16edd0`, loads `WNF_SHEL_SESSION_LOGON_COMPLETE` from `0x213dc8` at
  `0x16ef68`. The next call at `0x16ef6f` uses the `RtlPublishWnfStateData`
  import at `0x203328`.
* In twinui.pcshell 26100.9278, the toast manager's
  `SubscribeToShellReadyWnf` loads the identical eight bytes at `0x2579fa`
  from `0x809a90`. `OnShellReady` at `0xf9798` calls
  `SubscribeToNewNotificationWnf` at `0xf9b51` (target `0xf9690`).
  Its load at `0xf9696` selects `WNF_SHEL_TOAST_PUBLISHED` at `0x7fa4d0`.
  The observer uses those two little-endian values for read-only queries.

At `dce6da4` the [embedded controller](../../windows/native/src/desktop/host/controller.rs)
runs the host that publishes `Lotus.ViewEventReceiver` on its own shell HWND.
The dock filters the registered message with the shared allowlist, validates
both owners and posts to that receiver. The host checks the destination and
code before calling the service. Neither post result reaches the observer.
The host can report ready with the route disabled. The limited one-use
controller follows another path and cannot substitute for this comparison.

[Welcome](../../windows/native/src/desktop/host/welcome.rs) signals
`ShellDesktopSwitchEvent`. [Tray readiness](../../windows/native/src/desktop/notification_area/readiness.rs)
sets the local TaskbarCreated event and broadcasts the registered message.
I found no Lotus publisher for session completion and no supported contract
establishing that either of those actions makes Windows publish it. Whether
Windows now does so on its own needs a fresh sign-in measurement. Leave the
production shell unchanged. Publishing Explorer's private state would make
a session-wide assertion beyond the evidence for this one consumer.

## Where 26H2 can stop presentation

Offline x64 trace at Lotus `6c297ac`. I rechecked the historical
`163949207045` serial samples 2–4 and 106. They show the sized window
between two collapsed states, all with cloak 2. That run predates
`fd12f4d`. It recorded neither the wait mask nor event receipt. It cannot
tell us whether the forwarding fix cleared that wait.

For reproduction use the Taskbar and PC shell hashes and symbol procedure
[above](native-dock-views.md#evidence-boundary-and-reproduction) plus these
two images. All four CodeView GUIDs and DBI ages matched. Addresses are RVAs.

| System32 image | Symbol key | SHA-256 |
| --- | --- | --- |
| win32kfull.sys | `75622D1D5D90B6507D18909AED7FF2571` | `78FD66F8DB8F120F921C1629153887C8D0E7B4D40070DF6CD27EEFE2A3D6FA37` |
| twinui.dll | `41DE61D83B9F77EEFFDFEA17745018B61` | `06BDC47D3542466C2A78F6D84E6542EBD8E399D1EA6CDD2852A7A659B17228A8` |

1. **Before launch.** In twinui.pcshell the manager subscribes at
   `1c5f84`. ShellReadyCallback posts kind 0 at `2d6c29`. OnTargetedMessage
   calls OnShellReady at `217b9f`, which sets byte +199 hex at `f97cb`.
   Launch checks that byte at `67b1b` and can take NoOp_ShellNotReady at
   `67d3b`. A scan of direct relative calls and jumps in PE exception
   ranges found only that caller of OnShellReady and only OnShellReady
   calling SubscribeToNewNotificationWnf. This does not exclude indirect
   callers. No dock event can clear a presentation wait on a view that
   never launched.
2. **Before the dock.** In win32kfull, NtUserLayoutCompleted at `2af439`
   and the unfreeze branch at `1b3c6d` call PostIAMShellHookMessage.
   PostIAMShellHookMessageEx exits at `a753b` or `a7549` if a session
   flag or desktop field +1538 hex is missing. IsIAMThread compares
   that field to the thread at `c41e`, and IAMKeyAcquired checks it
   at `28bc02`. A manager HWND alone cannot prove this condition.
   Window checks at `a7595` and `a75b4` also precede delivery.
   At `a7666` the low two HSHELL_IAM_Delivery variant bits select
   taskman (0 or 1), an alternate call (2), or both (3). The taskman
   branch loads the +b8 hex slot at `a76a0` and posts at `a76ce`.
   Compare _SetTaskmanWindow at `232a53`. Neither variant nor IAM
   ownership was measured in the old guest. Missing tray traffic alone
   does not establish a lost event.
3. **After the dock.** Taskbar calls its local handler at `611f4` and
   service slot 5 at `6125f`. The property test at `61237` gates only
   telemetry. In twinui the service table at `416090` maps 0x24 and
   0x26 to zero-based bits 31 and 32. A subscription mask miss at
   `2cdea`, a missing destination at `2cdf3`, and even the direct
   PostMessageW path at `2cef7` all reach the same zero return at
   `2cf03`. **S_OK cannot prove dispatch.** Reposting on that result
   could duplicate a real completion.
4. **At the view.** In twinui.pcshell OnEventQueued can position at
   `247e2` before requesting Show at `248af`. ShowViewAsync registers
   a wait at `243927`, saves the request at `243939` and can skip
   ShowView at `2439b3`. The dispatcher looks up the wrapper at
   `e152a` and skips it if absent. HandlePresentationReadinessChange
   at `e0156` clears mask 4 for 0x24 or 2 for 0x26. With no remaining
   flags it **rechecks** DWM attribute 15 at `e077b` and can immediately
   set 4 again at `e07a7`. VisibilityChanged and FrameworkKindChanged
   can independently set 1 and 0x10 at `e02a5` and `e109d`.
   IsReadyForPresentation at `9efd8` requires a window and zero flags.
   A resize, a cleared layout bit, or even receipt of both events cannot
   substitute for that decision.

If an existing authorized capture is available, the image contains two
useful TraceLogging records under Microsoft.Windows.Desktop.Shell.ViewManagerInterop
(`15322370-3694-59f5-f979-0c7a918b81da`, provider metadata `8a6cfd`).
Match WindowEventDispatcher_OnShellHookMessage (`87a5f3`, message and
32-bit hwnd) to WindowReadiness_FlagChange (`87b703`, window, oldWaitFlags,
newWaitFlags) by controller PID, time and observed HWND lifetime. The first
is emitted before wrapper lookup. A clear can log equal old and new masks
at `e0805`. A final zero with persistent cloak shifts investigation to the
pending Show and presentation callback. Missing records without coverage
and loss information are inconclusive. The passive pair enables no tracing.

## Paired guest observation

Use [banner-observe.ps1](../../scripts/diagnostics/lotus-lab/banner-observe.ps1)
alongside the existing synthetic fixture. It never sends a notification,
starts a presenter, changes a window or publishes a state. The old forced
completion is historical evidence only. Do not repeat it in this pair.

1. Use two clean offline checkpoint branches on the same 26H2 image.
   Keep 1280 x 800 at 100%, an unlocked desktop, identical notification
   preferences, Do Not Disturb off, no fullscreen app or other sends.
   Record build, work area, fixture and Lotus hashes, shell owner and
   controller receipt. First use Explorer, then matching dock and supervisor
   from the candidate in recurring native mode with no Explorer. Require
   stable ownership and native services ready before preparing the fixture.
2. Use the original read-only LOTUSNOTIFY disc from the 19 December runs
   (toast.iso SHA-256 `28f7c1eef9b3fb1cd4c097bc1830da28552dfff40081dcfdd86969014f01fa16`).
   Use its guarded Probe.exe modes `prepare`, `toast`, `toast`, `clean`
   from the guest harness. Require verified registration for
   `LotusLab.Synthetic.NotificationProbe`. Keep prepare and clean outside
   the measured sends. Never transplant the older VM launch or shell setup.
3. For each send start a fresh, hidden, non-elevated x64 Windows PowerShell
   5.1 observer in the same interactive LOTUSLAB\Tester session with the
   ordinary C:\LotusLab\guest-only marker. Capture stdout separately.
   Run `powershell.exe -NoProfile -NonInteractive -File C:\LotusLab\banner-observe.ps1`.
   Wait for the first BANNER line, collect 2 seconds of baseline, then send
   once. Require SHOW begin by observer +5 s and coverage through OBSERVE.
   Align fixture UTC with sample UTC, retain elapsed ms and sample cost.
   Capture the guest display externally every 500 ms from baseline through
   the 30 s observation. No observer UI or input. Require END near 38 s.
4. At +5 s from SHOW begin, click the body of the visible matching nonce
   on send one. On send two use its visible close button. Never click
   guessed coordinates. Require matching pixels and respectively activated
   and UserCanceled during observe. Exclude cleanup, history and timeouts.
   Wait for cleanup and observer exit before the next send. If no banner
   appears, finish that observation without input and stop that arm.
   Stop on invalid identity, hash, ownership, competing notification,
   fixture error, missing coverage or observer overrun (45 s maximum per
   observer). Clean the fixture and restore the checkpoint. A failed
   Explorer control invalidates the comparison. No retries or shell changes.

### Read the first divergence

* Compare numeric `logon` and `published` change stamps separately. A
  publication change near Show in both arms with Lotus logon still zero
  and no new host or view prioritizes session readiness. A missing change
  in Lotus with a positive Explorer change calls for checking fixture and
  platform publication first. Stamps are shared, lack sender identity and
  cannot prove subscription. An NT error is unknown. A pre-existing host
  or a nonzero logon stamp alone says little about delivery.
* Match `trayPid`, `bandPid` and `taskPid` to the verified **dock** PID.
  In Lotus both `taskIsTray` and `taskIsBand` should be True after button
  sync. Explorer can use a distinct taskband HWND. A sustained mismatch
  in Lotus points to [lease acquisition](../../windows/native/src/desktop/notification_area/minimize.rs)
  or taskband publication. Zero means no owner resolved, `?` means unknown.
  These reads race teardown and establish neither registration success
  nor which kernel path ran.
* Compare nonzero `shellPid` and `receiverPid` to the verified Lotus desktop
  child. Missing or mismatched receiver warrants checking route setup.
  Equality establishes only a candidate destination. Explorer needs no
  Lotus property. If publication and a sized, persistently shell-cloaked
  view recur, distinguish dock receipt and PostMessageW success from
  actual dispatcher receipt and the subsequent wait mask for 0x24/0x26.
  The controller HRESULT alone cannot do that. No such event trace is
  implied by this sampler. Any later route change
  also needs a Settings restore and input check because other views share it.
* [EnumWindows](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-enumwindows)
  has a desktop-app limitation. The observer samples
  [nonchild windows by thread](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-enumthreadwindows)
  in same-session ShellExperienceHost processes and rechecks PID and class.
  No host field means none observed, and observed=0 cannot rule out a view.
  Races, gaps and short appearances remain possible. No titles are read.
* Rectangles are left, top, right, bottom. `layout=1` records the property
  at sampling time, `?` means absent or unreadable. DWM fields give
  HRESULT/value. A successful cloak mask with bit 2 indicates shell cloak.
  Microsoft documents [attribute 15](https://learn.microsoft.com/en-us/windows/win32/api/dwmapi/ne-dwmapi-dwmwindowattribute)
  for setting freeze representation. Reading it here is an experiment.
  A failed read is unknown. Neither field exposes the internal wait flags.
