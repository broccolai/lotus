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
| 1 | The desktop browser registers the shell window. Explorer registers the desktop API early and requests visuals separately. | Daily startup registers a placeholder first. An isolated guest build gave the browser ownership and kept the controller's timer window separate. | Finish the Windows desktop without maintaining a second renderer or icon database. Verify loss and replacement of the desktop process and dock separately, existing Snap, recovery, saved layout after sign-in and three displays. |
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
  for Local\TaskbarCreated. Lotus [announces its receiver](../crates/lotus-windows/src/desktop/notification_area.rs)
  on the current desktop. The named event could not be opened in the sampled
  session. A limited literal search found no second consumer of that exact
  name. This does not exclude dynamically constructed names or other clients.
* **Desktop switch.** _FireDesktopSwitchIfReady (0x85598) separately signals
  ShellDesktopSwitchEvent. Its object existed in the sampled session. The
  check never waited on it or changed its state. References include Winlogon,
  Userinit, assigned access, Start, dashboard prelaunch and boot presentation.
  This is not a general indication that notification banners are available.
  Do not signal either event speculatively.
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

For each follow-up record the stock control, the Lotus difference, the
smallest change, visible outcome, failure behavior and whether Application
Manager was present. Record a dependency only when the comparison isolates it.
