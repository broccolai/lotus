# Start, Search and switching on the 26H2 desktop

## Decision

Keep the existing Lotus input path until a guest comparison demonstrates a
single owner for each gesture. Handling shell notification 7 alone misses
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

## Discriminating test

In a disposable guest only, compare a stock Lotus session with a session
that omits only the immersive launcher if its dependencies permit. Keep
Snap and the multitasking service intact. With the Lotus Win-tap handler
inactive, count SC_TASKLIST on the browser and code 7 on the taskman
receiver separately for left/right Win taps, Ctrl+Esc, Win+S, Win+Left and
Win+Shift+S. Track visible results and focus. Never log text. A viable
replacement needs one action per tap, no false triggers for chords and
working recovery when the dock is unavailable. Stop if desktop health
regresses. Do not claim a native replacement based on successful service
initialization. No guest comparison has been performed for this study.

The [ShellProc callback](https://learn.microsoft.com/en-us/windows/win32/winmsg/shellproc)
and [shell hook window](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-registershellhookwindow)
are separate contracts. [RegisterHotKey](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-registerhotkey)
reserves Windows-key combinations for the OS.
