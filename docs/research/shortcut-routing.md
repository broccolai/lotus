# Start, Search and switching on the 26H2 desktop

## Decision

Keep the existing release path while the guest-only route depends on a
private receiver and a matching dock. On 26300.10251 the desktop received
one request per bare Win tap and successfully transferred focus to Search.
Handling shell notification 7 alone misses
the modern launcher route. Do not disable Window Management Events, the
whole immersive hotkey component or Multitasking View to claim one shortcut.
They have other consumers, including Snap.

The following is static evidence from the installed x64 images. Addresses
are RVAs for these images only. PE CodeView GUID and DBI age were checked
against Microsoft public symbols. No input was generated or captured.

| Image | PDB key |
| --- | --- |
| win32kfull.sys | 75622D1D5D90B6507D18909AED7FF2571 |
| twinui.dll | 41DE61D83B9F77EEFFDFEA17745018B61 |
| twinui.pcshell.dll | 21EBF8C7535EEFCFFBA43869628C0C281 |
| explorer.exe | 06F7DA195EDB38AC371D37E9884D086B1 |
| user32.dll | 024FD3B052975A5F05774DC5601AC00E1 |

## Two ways to reach Start

1. In twinui.pcshell, XamlLauncher::SubscribeToServices queries the shell
   hook service at 1dd179. It subscribes to one code at 1dd1c0, DWORD 7 at
   801a90. OnShellHookMessage calls OnHotkeyInvoke at 493438.
2. The same initialization queries Window Management Events at 1dd21f.
   The two calls at 1dd2fa and 1dd364 request modifiers/key (8, 0) and
   (2, 1b), bare Win and Ctrl+Esc. The IWindowManagementEvents2 vtable at
   twinui 4017b0 resolves offset b0 to RegisterShellHotkey at f5b10.
   The launcher attaches the same delegate to both registrations at 1dd3c0
   and 1dd422. Its constructor at 48ba6c installs vtable 7bb8a0. The callback
   at 491fb0 calls OnHotkeyInvoke at 491fc6. This path needs no Explorer tray.

In twinui, ShellHotkeyRegistrationImpl::UpdateRegistration calls USER32
ordinal 2671 (ShellRegisterHotKey) at bd4fc. Failure is logged, so a created
registration object alone is insufficient evidence of shortcut ownership.
WindowManagementEvents::OnShellWindowManagementNotify routes notification
13 to InvokeHandler at 494f8.

In win32kfull, xxxReportHotKey branches for -7 and SC_TASKLIST to a shell
window lookup at 276308. xxxReportWindowHotKey checks the child registration
list at 2a04d4. A populated list can route to xxxReportHotKeyToShell at
2a0517, then NotifyShell::ShellHotKey at 2a0414. An empty list instead posts
WM_SYSCOMMAND / SC_TASKLIST to the shell window at 2a052f. If processed by
xxxSysCommand, the gated task-list branch at 25cea6 can post code 7 to the
taskman window at 25cf9c. A posted message has no synchronous veto.

Lotus already subclasses the desktop window in desktop_view.rs and registers
the taskman receiver in notification_area/minimize.rs. The is_view_event
filter in vendor/nickel-uwu/src/host.rs excludes 7. Forwarding it to the
Microsoft launcher could open Start. It would not replace the direct path.
The recurring controller delegates component selection to Windows with the
touch keyboard exclusion. Historical probe tables are not a live service list.

## Search and Alt+Tab

Explorer CTray::_RegisterGlobalHotkeys uses the table at 20d550, starting
with ID 1f4 and eight-byte records. Entry 1fb is Win+S. Registration at
7940f is conditional. Lotus passes that chord through. Seeing SearchHost and
StartMenuExperienceHost does not establish which shortcut or prelaunch ran.

In twinui.pcshell, CMultitaskingViewHotKeyHandler::_RegisterHotKeys checks
eligibility at 4ff123 and submits six Tab records through
IPrivilegedHotkeyOperations at 4ff1dd. IDs 28 through 2d use modifiers
41, 45, 49, 4d, 43 and 47 (hex). OnMessage checks desktop input context and
calls _OnAltTab at 897a0. This is independent of the launcher subscription.
A native activation callback alone would not supply Lotus switcher cycling,
reverse, modifier release and cancellation semantics.

## Why the launcher stays

XamlLauncher publishes SID_ImmersiveLauncher
`6f86e01c-c649-4d61-be23-f1322ddeca9d` at pcshell 493b9a. In the pinned
twinui image these consumers check errors from that service lookup.

| Consumer | Lookup | Consequence if missing |
| --- | --- | --- |
| CLayoutManager | d0465 | Returns the failing HRESULT at d0480 |
| TransitionCoordinator | cd527 | Failure path through cd480 to cd494 |
| CImmersiveHotkeyNotification | 221583 | Subscription fails through 2215fd |
| BackTracker | 310b40 | Delayed initialization can fail |

These are conditional dependencies. Static references cannot establish
which objects are active on any particular desktop. Even so, excluding the
launcher is a poor first experiment. WindowManagementEvents at 364acf
matches COM identity during unregistration. XamlLauncher at 49541d-49547d
releases subscriptions using its own tokens. Neither exposes a supported
operation to reassign just the bare Windows key to Lotus.

## A narrower interception point

The operating system can already distinguish a registered tap from a chord
before invoking a launcher delegate. On the inspected x64 build:

* twinui b3dcc-b3e4f creates a message-only WindowManagementEvents window
  with class procedure 48e30. The virtual procedure at 49080 handles 342
  as a notification, returning zero. Adjacent 341 is a separate callout
  that includes window arrangement. Leave it entirely alone.
* win32kfull 2a04f5-2a0517 packs the virtual key in the upper word and
  modifiers in the lower word. 2a0340 and 2a0408-2a0414 preserve that value
  separately from the child registration ID. At 1641fc-1642ae the record
  starts with target HWND, notification kind 13, registration ID, then
  packed chord (four 64-bit fields). Extra flags follow at offset 20 hex.
  The notification is sent as 342 with zero wParam and a record in lParam.
* twinui bd4f5 passes a null HWND when registering. At 4944d-494f8
  notification 13 uses the ID at offset 10 hex and flags at 20 hex for
  dispatch. The proposed lab match is null target, kind 13, packed value
  8. Ctrl+Esc (1b0002) should pass. Never assume an ID persists across
  launches. The exact received target, delivery context and chord still
  need guest observation.

The existing dock uses the low-level input sequence to decide whether Win
was tapped. It queues Search and sends an unused key (E8 down/up) to cancel
Start. Two successful insertions only confirm admission to the input stream.
During loss of readiness or a stale UI heartbeat the hook can deliberately
pass input. Neither mechanism proves what caused a particular incident.

## Disposable 26H2 comparison

Normal builds exclude this experiment. Build both processes together with
`cargo build --release --locked -p lotus-app --features shortcut-lab`.
Use an isolated, offline LOTUSLAB guest as Tester with an ordinary
`C:\LotusLab\guest-only` marker. Use the normal verified recurring desktop
and a matching dock. Do not enable a different controller or change any
component exclusions. Restore the same clean checkpoint between rows.

1. Control with no mode file. Confirm normal Lotus Search and other shortcuts.
2. Before sign-in write ASCII `observe` into `C:\LotusLab\shortcut-mode.txt`.
   Require `observer ready` in the desktop and live `Lotus.Lab.StartRoute`
   properties of 1 on the unique receiver and the ready primary dock.
   Verify both PIDs. Check left/right Win separately. Look for `tap observed`,
   `desktop task list`, or `taskman start` under `shell.shortcut_lab`.
   All notifications continue to Windows. Stop if the direct path is absent,
   ambiguous or duplicated. A negative observation is inconclusive if the
   window, build, send context or record checks fail.
3. Only after the observation matches, repeat with `route`. Require
   `route ready`, matching live properties of 2, then exactly one `tap queued`
   and one launcher result per tap. Verify visible opening, immediate
   typing into Lotus, dismissal and a second tap. Inspect focus separately.
   A queued command cannot prove the dock processed it or acquired focus.
4. In both rows compare Ctrl+Esc, Win+S, Win+Left, Win+Shift+S, Win+D,
   Win+E, Win+1, Alt+Tab and a held Win. Check the release of Win after
   each chord for a spurious launcher, especially when the dock consumes
   another key in its hook. Check a dock restart, missing dock and a
   recovered dock. Stop on lost input, desktop replacement or duplicate UI.

The feature checks the additional win32kfull image hash, requires a unique
receiver in the desktop process and uses [SetWindowSubclass](https://learn.microsoft.com/en-us/windows/win32/api/commctrl/nf-commctrl-setwindowsubclass)
only on its owner thread. It accepts only [sent or notified messages](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-insendmessageex)
and bounds the local copy to the header. These checks do not authenticate
the sender. Only the fixed launcher toggle can be requested. The dock's
opt-in lives with its worker. A missing ready dock or failed post passes
the original notification onward. A successful post followed by dock loss
can still lose a tap. A receiver replacement needs a fresh trial.
No automatic deployment, synthetic input or background recorder is involved.

## Guest evidence, 20 December 2026

Offline Hyper-V 26300.10251, release ab4c084, report
`shortcut-fixed-20261220-215205`. In the control both Win keys focused
Lotus Search, typing changed its geometry and Escape returned focus.
Holding Win opened Search on release only. None of the eight chords
opened Lotus Search. Win+Left arranged the fixture. Ctrl+Esc exposed
native Start/Search before Win+E launched a folder. Snipping Tool process
presence alone does not confirm a usable selection.

The observe row found one WindowManagementEvents window in the desktop
process. The combined identity check failed before attachment. No test
input was sent in that row. No evidence establishes which check failed
or whether tap redirection works. Route and dock recovery were skipped.
Both guests shut down with the offline checkpoint intact.

In the follow-up `shortcut-fixed-20261220-225642`, desktop PID 5660
reported `receiver owner dispatch` then `observer ready`. This confirms
the expected class procedure and a different owning thread. A temporary
thread-specific callback on the Lotus process handled a WM_NULL wake,
revalidated the receiver and installed the observer on that thread.
The controller removed the wake callback before publishing readiness.
No cross-thread subclassing is needed.

Dock 6508 was responsive. Neither dock input configuration label was in
the collected log. The old fixture stopped before sending keys, and the
VM was shut down cleanly. The logger can drop concurrent writes. There
is no evidence identifying why the label was absent. The updated runner
checks the actual worker lease and receiver property before gestures and
again after recovery. Missing, ambiguous or inconsistent state still
blocks input. An offline matrix covered 105 state combinations.

### A real Windows tap reaches the receiver

Report `shortcut-fixed-20261220-230104`, build dbec0e5. Both live
properties were 1. PID 5700 received one matching notification each for
left Win, right Win and releasing held Win. Ctrl+Esc produced its own
label. No other chord produced a bare tap. Win+Left arranged the test
window. Native Start/Search windows appeared later in that sequence,
so timing alone cannot attribute them to any one key.

After a clean restore both properties were 2. PID 5936 queued exactly
one request for left Win. Dock 6748 showed Search, but the fixture
still had foreground and keyboard focus after 1,529 ms. The fixture
stopped before typing. This isolates two separate operations: Windows
dispatch to the desktop succeeded, and activation of the dock UI failed.
Both rows shut down cleanly with the checkpoint preserved.

### Foreground handoff

In `shortcut-fixed-20261220-230637` the desktop used
[AllowSetForegroundWindow](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-allowsetforegroundwindow)
for the verified, ready dock PID before posting the request. A refused
grant leaves the request with Windows. The observer again saw one request
per left, right and held release, with Ctrl+Esc distinct.

In route mode each Win key opened focused Search once. Typing narrowed
the results, Backspace restored them and Escape returned to the fixture.
Holding Win waited for release. None of eight chords opened Lotus Search.
Native Start/Search appeared during Win+S after Ctrl+Esc, so attribution
remains uncertain. Win+Left arranged the window. Snipping Tool appeared
but capture and paste were outside this test.

With the dock absent the desktop declined the tap. After supervisor
recovery the replacement dock accepted one left Win request and typing
worked again. Both rows shut down offline with the checkpoint preserved.
This used synthetic input on one build. Before promotion, test receiver
loss, mixed desktop and dock versions, and dock exit between a successful
post and receipt. A successful post alone cannot confirm keyboard focus.

The retained tests cover the packet copy and classification across 4,096
key/modifier pairs. A disposable message-only window also verified a
cross-thread SendNotifyMessage with a **test-defined message**, ISMEX_NOTIFY,
header copy and opt-in teardown. A second disposable fixture verified
the one-shot wake on another GUI thread in the same process. These local
checks generated no real Windows shortcuts.

The [ShellProc callback](https://learn.microsoft.com/en-us/windows/win32/winmsg/shellproc)
and [shell hook window](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-registershellhookwindow)
are separate contracts. [RegisterHotKey](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-registerhotkey)
reserves Windows-key combinations for the OS.
