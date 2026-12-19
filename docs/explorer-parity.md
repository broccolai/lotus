# What Explorer does for the session

Start with the Windows behavior someone misses. Find the owner, its caller,
the signal it waits for and how it shuts down. Compare those with Lotus before
adding a component. Record what would change on screen and what would prove it.

This is a first pass over Explorer 10.0.26100.8875 on 18 December 2026.
The task names and call sites below come from the installed binaries and
matching public symbols. The registration table describes scheduled work.
It does not prove every step executed, completed in table order or applies
to every Windows edition. The [component inventory](windows-shell-components.md)
and [Application Manager dependency ledger](application-manager-startup.md)
cover different questions.

## Work in priority order

| Priority | Explorer behavior | Lotus today | Benefit and decisive check |
| --- | --- | --- | --- |
| 1 | The desktop browser registers the shell window. Explorer registers the desktop API early and requests visuals separately. | On a verified native sign-in, the supervised Windows desktop registers the shell window. The guest browser survives [dock replacement and repaint](windows-shell-components.md#dock-replacement-and-desktop-redraw-18-december) and [routes events to the controller](windows-shell-components.md#window-events-and-hosted-apps-18-december). | The [recovery drill](windows-shell-components.md#isolated-desktop-and-recovery) covered desktop replacement. Check Snap, saved layout across sign-in and three displays on the daily build. |
| 2 | The taskbar publishes interfaces and announces readiness. Windows tray services start separately. | Lotus receives icon registrations, invokes callbacks and announces its receiver. The notification fixture has shown a working Explorer banner but no Lotus banner. | Trace an actual toast from acceptance through presentation and click. Separately trace a legacy balloon, tray registration and a keyboard shortcut. A working icon or successful activation does not establish a visible notification. |
| 3 | Work-area changes and saved desktop state have explicit owners. | The dock reserves space. The lab desktop handles rotation. A fresh process restored a moved icon in one session. | Compare a monitor disconnect and reconnect with Explorer. Check desktop bounds, icon positions, maximized frames and which monitor owns the popup. Check after a clean sign-out separately from crash recovery. |
| 4 | Windows can restart previously registered applications separately from ordinary startup apps. | Lotus dispatches classic registrations and enabled packaged tasks once after first frame. No equivalent saved-session pass was found. | Only pursue when the Windows preference calls for it. Compare one restartable app with one ordinary startup app across a sign-out. Require exactly one instance and no disabled app launches. |
| 5 | Explorer also schedules Start, prelaunch, legacy bands and settings monitoring. | Lotus owns the dock and search. Windows already supplies some flyouts. | Leave these alone until a missing behavior maps to a specific call. In particular, do not start a second launcher or duplicate system icons to gain an unrelated service. |

## Trace notes

Explorer's tray task descriptors include SSO1, DesktopApiSurface,
TaskbarApiSurface, ImmersiveShellAndTaskbar, StartMenuShown,
NotifyApiSurfaceReady, RestartSavedApps, WaitForDesktopVisuals,
SignalDesktopSwitch, AfterDesktopSwitch, DesktopStartupApps and
ExplorerSettingsMonitor. DesktopFinalTasks is in a separate group.
The following RVAs are lookup aids for this build only.

* **System tray.** CTray::_StartSSO1 (0x6cb90) creates CLSID_SysTray,
  registered locally to stobject.dll. This is a distinct path from
  CTray::_StartTaskbarApiSurface (0xdfc80). ClassFactory_Start (0x5f6e4)
  iterates four entries at 0x202050, TrayBandSiteService, TrayNotify,
  TrayDeskBand and TrayForegroundControl. The TrayNotify factory delegates
  to an existing object. No evidence here connects that factory to toast
  rendering. Identify a requesting client before implementing a service.
* **Readiness.** CTray::_StartNotifyApiSurfaceReadyHelper (0x36180)
  broadcasts TaskbarCreated and calls _SignalNamedEventOnce (0x367ac)
  for Local\TaskbarCreated. The helper creates a signalled manual-reset
  event and also signals an existing event. Lotus
  [publishes the receiver](../crates/lotus-windows/src/desktop/notification_area/readiness.rs)
  during the first button layout. The desktop broadcast lets running clients
  register their icons again. Only a supervised sign-in advertises the named
  event, retaining its handle for the tray lifetime. Each app separately gets
  TaskbarButtonCreated when its tracked window joins the button list.
* **Startup apps.** RunStartupAppsThreadProc (0x835f0) checks Safe Mode
  (0x8360c), Run processing (0x6b2a0) and per-logon state (0xd424).
  ProcessPackagedStartupTasks at 0x1e092 tests REST_NOCURRENTUSERRUN.
  _ProcessRun6432 at 0xd7be tests REST_NOLOCALMACHINERUN. See Microsoft's
  [shell restriction definitions](https://learn.microsoft.com/en-us/windows/desktop/api/shlobj_core/ne-shlobj_core-restrictions).
  Lotus checks these before dispatch and leaves Startup folder approvals
  independent. Explorer also has conditional idle and startup delay paths.
  Lotus starts its workers after a responsive dock without adding a fixed wait.
  The [logon guard](../crates/lotus-windows/src/desktop/host/startup/logon.rs)
  reserves the batch after discovery and before dispatch. It never touches
  Explorer's own markers.
  The classic discovery log separates rejected Run commands from skipped
  folder items. Packaged enumeration and dispatch are timed independently.
  Dispatch acceptance does not establish when a window became visible.
  On 19 December a synthetic Run entry ran once during supervised sign-in.
  No second launch appeared during desktop replacement, wallpaper recovery
  or the 32 seconds observed after Explorer took over. This covers one
  executable in one guest configuration. It does not cover Startup folders,
  packaged tasks, delayed launches or restartable apps.
* **Application taskbar requests.** The local TaskbarList COM registration
  points to ExplorerFrame.dll. On this build TaskbarList::_HwndGetTaskbarList
  (0x8974c) finds Shell_TrayWnd and reads its TaskbandHWND property.
  SetOverlayIcon and MarkFullscreenWindow use that helper. SetProgressValue
  has an inline lookup. Lotus publishes TaskbarMonitor for wallpaper and
  TaskbandHWND for progress and overlay artwork. Explicit fullscreen hints,
  thumbnail toolbar buttons and overlay descriptions remain unhandled.
  Geometry-based fullscreen detection is separate.
  Check one inert window with a changing progress value, overlay removal,
  close and reopen, then dock restart. Do not infer toast delivery from this.
* **Desktop switch.** Explorer's _FireDesktopSwitchIfReady (0x85598) signals
  ShellDesktopSwitchEvent. On this build Userinit normally releases Welcome
  itself for a custom shell. It delegates when the exact configured path has
  HandlesShellDesktopSwitchEvent (DWORD 1) under
  `HKLM\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Winlogon\ShellPrograms\<full executable path>`.
  Lotus only reads this setting. On the first responsive dock frame it checks
  the selected shell and desktop ownership and signals the existing event once.
  This is separate from notification readiness.

  On a single-display 26100 guest, ordinary Lotus showed about 0.98 seconds
  of dark desktop before wallpaper. Waiting for desktop visual messages still
  left about 0.86 seconds. Stock Explorer and delegated Lotus both faded from
  Welcome directly into wallpaper, icons and taskbar in sampled frames.
  Lotus began fading at 13.58 seconds and was fully visible by 13.81 seconds.
  This changes when the desktop is revealed. It does not speed up loading.
  The registration is undocumented and was tested only in the disposable VM.
  Verify failure recovery before rollout. A shell that never signals could
  leave Welcome waiting. Remove the delegation before reverting to a build
  that does not signal.

* **Notification delivery.** Explorer's
  CLogonTaskFramework::NotifyShellCompletionIfNecessary (0x87090)
  publishes two distinct states. On this build the session-specific
  WNF_SHEL_SESSION_LOGON_COMPLETE at 0x87228 is the one referenced by
  twinui.pcshell's CToastCenterExperienceManager::SubscribeToShellReadyWnf
  (0x21cfe4) and the Action Center counterpart (0x10627c). The toast callback
  posts to the UI thread. OnShellReady (0x5aa80) obtains the Action Center
  experience before its call at 0x5ae02 to subscribe to WNF_SHEL_TOAST_PUBLISHED.
  OnShellReady sets the readiness flag at 0x5aab3. The launch path tests
  that flag at 0xa1f37 and branches to NoOp_ShellNotReady when clear.
  Its separate Shell_TrayWnd property lookup checks IsExplorerShuttingDown.
  A missing readiness step could therefore leave the app's Show call successful
  with no presenter listening. This path is distinct from the tray icon
  message, legacy balloon payloads and the Local\TaskbarCreated event.
* **Saved apps.** _StartRestartSavedApps (0x7cf30) consults AppSaver,
  including IsAppRestartEnabled (0x7cf9c) and the Winlogon RestartApps
  preference. _StartDesktopStartupApps (0xcc30) is separate. Compare with
  [first frame](../crates/lotus-app/src/shell/session.rs) and
  [startup dispatch](../crates/lotus-windows/src/desktop/host/startup.rs).
* **Desktop state.** CTray::SaveTrayAndDesktop (0x6b6d0) requests a save
  from the desktop browser. CTray::SetWorkArea (0x7f9e0) sets the work area
  and conditionally broadcasts a settings change. See the
  [desktop experiments](windows-shell-components.md#desktop-view-and-wallpaper)
  for what the guest actually demonstrated.

## Dock and input comparison, 18 December

Initial static observations on the installed Windows build, using Explorer,
ExplorerFrame and Taskbar.dll with matching public symbols. Taskbar.pdb
identity E6BFF37F792CE007D4416BBD8DDEAFDA1. See the follow-up below for guest results.
None of these routes establishes an Application Manager dependency. Record that separately if a comparison demonstrates one.

1. **Application attention.** The [existing shell hook](../crates/lotus-windows/src/desktop/notification_area/minimize.rs)
   handles minimize targets. [HSHELL_FLASH](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-registershellhookwindow)
   carries the requesting window. Taskbar has CWindowTaskItem::v_OnFlashingChange
   (0x84f30), CTaskBtnGroup::NotifyFlashingChange (0x9f910) and per-group
   IsRequestingAttention (0x1b734). Verify actual delivery first. Test two
   background windows in one group, focus one, close the other, then reuse
   its handle. Bind requests to tracked window identity. Respect the Windows
   flashing preference and avoid perpetual animation.
2. **Application progress.** The tray broadcast TaskbarCreated tells clients
   to restore tray icons. [TaskbarButtonCreated](https://learn.microsoft.com/en-us/windows/win32/api/shobjidl_core/nn-shobjidl_core-itaskbarlist3)
   goes to each eligible application window once its button is available.
   Publish the receiver before sending the latter. ExplorerFrame SetProgressValue (0xd1cd0) and SetProgressState
   (0xe5cd0) both look up TaskbandHWND. Taskbar.dll matches the window,
   updates CTaskItem and refreshes presentation (0x185b8 and 0x18254).
   Group at presentation time using [Windows priority and tie rules](https://learn.microsoft.com/en-us/windows/win32/api/shobjidl_core/nf-shobjidl_core-itaskbarlist3-setprogressstate).
   Test a client that waits for readiness, error, pause, resume, clear,
   multiple windows and dock restart. Verify overlay ownership separately.
   [ManagedShell](https://github.com/cairoshell/ManagedShell/blob/master/src/ManagedShell.WindowsTasks/TasksService.cs)
   is an independent example of both sides of this handshake.
3. **Numbered apps.** Taskbar.dll routes HandleWinNumHotKey through TrayUI
   (0xd9d40) and CTaskListWnd (0x1495f0), which calls _HandleClick at
   0x149833. Route to the existing dock action in displayed app order.
   Check pinned but closed apps, excluded utilities, multiple windows and
   reordering. Avoid a second launch or window-selection implementation.
4. **Windows input panels.** Explorer's _HandleGlobalHotkey calls separate
   handlers for Run (0x85aea), expressive input (0x85d21), dictation
   (0x85d3b) and clipboard history (0x85d48). The Lotus desktop shortcut
   module routes Show Desktop, Files and Snip. Check existing Windows
   ownership for each shortcut before adding any binding. Confirm visible UI
   and paste into the original focused editor. A working clipboard alone
   does not prove the history UI exists.
5. **Third-party edge bars.** CTray::_OnAppBarMessage (0x612d0) dispatches
   registration, query, positioning, removal and auto-hide. Lotus reserves
   work area for its own displays. Its AppBarLayout calculates geometry.
   It does not implement a broker for [other edge bars](https://learn.microsoft.com/en-us/windows/win32/shell/application-desktop-toolbars).
   Only pursue with a concrete client. Test a second bar attaching and
   leaving, then maximize and check work-area restoration on both displays.

## Taskbar activity, 19 December

The notification window publishes the taskband property on the first dock
sync. It posts button readiness once per tracked window, even if an app
temporarily loses its artwork during regrouping. Only tracked window keys
may update [task activity](../crates/lotus-windows/src/desktop/notification_area/taskbar.rs).
The native adapter copies overlay pixels during the synchronous call.
No shared description memory is accessed. Activity changes invalidate the
primary scene and matching replicas without rebuilding icon assets or slots.

A disposable client in the offline guest waited for TaskbarButtonCreated
and used ITaskbarList3. The first pass revealed a second readiness message
during grouping and a third on close. Separating membership from rendered
icon geometry fixed this. The second pass retained one message, showed the
error on a grouped button and revealed the other window's partial progress
when the error window closed. FlashWindow widened the indicator until focus.
Win+1 minimized the active first item. These runs used the embedded services
and one display. They do not isolate Application Manager or test a dock restart.

The [external drag target](../crates/lotus-windows/src/desktop/hover.rs)
only observes pointer positions. It requests focus after 450 ms over a
running app and always returns no drop effect. Releasing over the dock
does not open a file. Internal rearrangement remains a separate gesture.

Explorer's _RunDlgThreadProc (0x60250) creates a temporary owner. Its
_RunFileDlg wrapper (0x60684) calls Shell32 ordinal 61 at 0x60716.
CShellDispatch::FileRun (Shell32 0x538ff0) merely sends command 401 back
to the taskbar. Lotus registers Win+R through Windows and calls the Windows
dialog on its own UI thread after checking the Run restriction. This is a
build-specific private entry point.

The final guest run (002212178479Z) confirmed one ready message throughout,
a foreground and restored drag target before mouse release, and Win+1
minimizing the selected app. The first Run attempt without an owner appeared
behind the fixture. With the temporary owner and registered hotkey the dialog
appeared at the lower left, with the edit selection visible in front. It was
gone after Escape. A single foreground title check 900 ms after the guest
requested the gesture returned false. It was not synchronized to delivery.
Immediate keyboard focus remains unconfirmed. No command was executed.

## Notification comparison, 18 December

Three fresh offline 26100.8875 guests used the same experimental desktop,
embedded controller and synthetic notification app. No Explorer process
was in the shell receipt. The older Explorer control had shown the same
fixture and accepted both a body click and an explicit dismissal on separate
runs. These observations cover modern app notifications only.

| Guest run | What changed | Result |
| --- | --- | --- |
| desk18ab | First send with a zero session completion stamp, then one session completion publication and another send | Both sends returned. No observation callback in the first 30 seconds. Stamp advanced to one. The second send received TimedOut after 25.7 seconds. |
| desk18ac | Completion before the first send on a fresh boot | TimedOut after 26.1 seconds. Earlier setup captures delayed the sampling loop, so do not rely on frame labels for timing. |
| desk18ad | Same order with sampling anchored to the send | ShellExperienceHost was absent before send and running by the 3.5-second sample. TimedOut after 26.1 seconds. Nine samples from 0.7 to 27 seconds contained no banner. Win + N after cleanup showed no panel. |

The app's ApplicationHidden callback during cleanup is unrelated to delivery.
The comparison does not prove that the timeout requires this signal, that a
toast was visible between frames or that the host had an attached view.
The installed ShellExperienceHost manifest contains ActionCenter.ToastCenterView
and ActionCenter.NotificationCenterView in Windows.UI.ActionCenter.dll.
Compare the stock and Lotus host's view creation, visibility, bounds and
display assignment next. Keep the session signal guest-only until the other
consumers and correct sign-in timing are understood. No live change was made.

For each follow-up record the stock control, the Lotus difference, the
smallest change, visible outcome, failure behavior and whether Application
Manager was present. Record a dependency only when the comparison isolates it.
