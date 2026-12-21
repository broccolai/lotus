# Start, Search and switching on the 26H2 desktop

## Decision

The recurring desktop now routes bare Win requests to Lotus Search by default
on the verified Windows build. The desktop and dock negotiate through the
versioned `Lotus.StartRoute.v1` property. Only Windows recognizes a bare tap. The
dock publishes its property while Search and the input worker are ready.
The desktop verifies its own receiver and looks up the current dock on
each request. If either side is unavailable, Windows retains the request.
The supervisor/dock contract changed so both upgrade at sign-in.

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

### Where the Tab registrations go

On the pinned images, pcshell's PrivilegedHotkeyOperations::RequestPrivilegedHotkeys
queries service and interface `fc62ce95-8396-401a-b74f-88df0d75e112` at
1001fa, then calls slot 7 at 100259. In twinui, the matching
CImmersiveWindowMessageService::RequestHotkeys (ed400) subscribes to WM_HOTKEY
at ed45a. Its registration loop reads ID, modifiers and key from each record
and calls USER32 RegisterHotKey at ed57c. The loop does not check the BOOL
before recording the ID. v_PublishServices passes s_MessageMsgWndProc (f9b0)
to SHCreateWorkerWindowW at 365af7. This is a different window from the
WindowManagementEvents receiver that handles bare Win.

### Borderless foreground comparison, 21 December 2026

An offline 26300.10251 guest reproduced failed keyboard switching without a
game. Seed an editor B, then foreground a separate normal, non-topmost
borderless form A covering the 1024Ã—768 screen. B stays visible and restored.
Hold Alt, tap Tab, sample foreground and GUI focus, then release Alt. Check
again at 250 and 1250 ms. Send a test character only if B owns both.

| Session | While held | After release |
| --- | --- | --- |
| Explorer control | Explorer owned foreground and focus | B owned both at 250 ms and received the character. Return to A passed. |
| Lotus 8fc1e8a | A retained both | SwitchToThisWindow requested B. The one-second check found B unminimized and unfocused. |
| Lotus f699349 | A retained both | The desktop's AllowSetForegroundWindow request and the dock foreground request were both denied. |
| Lotus 95d1bae | The switcher failed to claim focus at entry | Transfer before hiding also failed. |

All three Lotus switchers were visible and uncloaked in 18/18 samples.
These experimental changes were removed. The keyboard hook sees the chord
but the dock has no demonstrated foreground entitlement from it. A click
can change the last input recipient under the
[foreground rules](https://learn.microsoft.com/windows/win32/api/winuser/nf-winuser-setforegroundwindow).
Mouse input and League itself were not tested. The installed pre.11 log
records foreground denials without app names.

### Task switch handoff

On the same borderless fixture with Lotus switching off, both ordinary Tab
registrations returned 1409 (already registered). While held, the desktop
process owned focus and showed a XAML island. On release the editor received
focus and a test character. The existing Windows registration supplies the
foreground opportunity missing from the keyboard hook.

The [desktop receiver](../../windows/native/src/desktop/host/start_route/switch.rs)
handles only the verified process-local window on the pinned image. An opted-in,
ready dock passes the first Tab press and its corresponding release through to
Windows. Cycling and cancellation stay in Lotus. The receiver grants the
supervised dock foreground permission only for a recent request, then wakes
its existing input queue. The dock claims focus after preparing its switcher
and commits the destination before hiding. A stale request must not cause a
second switcher after Windows handles the shortcut.

In the offline 26300.10251 comparison `switch-keystate-20261221-204049`,
the Lotus switcher held focus, the editor received the test character, a
second switch returned to the borderless window, Escape kept it focused,
and quick release switched to the editor. All sampled keys were up after
each gesture. This used a synthetic borderless form, not League. These
checks do not establish behavior with elevated or exclusive fullscreen games.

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
  dispatch. The route match is null target, kind 13, packed value
  8. Ctrl+Esc (1b0002) should pass. Never assume an ID persists across
  launches. The exact received target, delivery context and chord still
  need guest observation.

The former low-level tap detector and synthetic Start cancellation were
removed in pre.6. The input hook still handles chords and the switcher.

## Production checks

Alt+Tab uses a separately verified twinui hotkey receiver. It can attach even
when the kernel check fails. For the bare Windows key, the desktop verifies
win32kfull and requires a unique receiver
in its own process. It uses [SetWindowSubclass](https://learn.microsoft.com/en-us/windows/win32/api/commctrl/nf-commctrl-setwindowsubclass)
only on the verified owner thread. It accepts only [sent or notified messages](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-insendmessageex)
and bounds the local copy to the header. These checks do not authenticate
the sender. Only the fixed launcher toggle can be requested. A missing
ready dock or failed post passes the original notification onward.
A successful post followed by dock loss can still lose a tap.

The historical guest rows below used a diagnostic build with separate
observation and routing modes. Production has no mode file or per-key logs.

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
This used synthetic input on one build. Remaining live checks include receiver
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
