# Standalone Lotus experiment

The [Windows shell component catalogue](windows-shell-components.md) lists the roles and sign-in status of the controller components on the inspected Windows build. The [isolated Snap diagnostic](native-snap.md) traces the missing application management dependency.

Lotus can run a dock, notification area and wallpaper on a desktop without an Explorer taskbar. Windows still handles window creation, sizing, composition and ordinary app activation. The standalone dock delegates folder windows to Windows. Use the standalone supervisor for sign-in and rehearsals.

**Target.** [Windows 11 26H2 x64, build 26300.10251](research/windows-26h2.md). Older Windows results below are historical and do not certify this port. Desktop selection requires a separate interactive approval.

Use the [deployment checklist](deployment-checklist.md) before staging and again after sign-in.

## Return to Windows

**For this session only**, right-click the wallpaper and choose **Lotus > Return to Windows**. The launcher command `--return` asks a running supervisor to hand over to Explorer. This leaves the next sign-in choice in place.

**If the desktop has stopped**, press **Ctrl+Shift+Esc** or **Ctrl+Alt+Delete > Task Manager**. Choose **Run new task** and leave administrator privileges unchecked. If both Lotus and Explorer are gone, run `explorer.exe`. Check for the Windows taskbar and desktop. A folder window alone does not confirm recovery. If Lotus is still running, use its return command instead.

**For future sign-ins**, use **Run new task** with the installed launcher. On an updated installation, browse to the current release and append `--restore-desktop` after the closing quote. Replace `<version>` with the installed release folder name.

    "%LOCALAPPDATA%\Programs\Lotus\releases\<version>\lotus-shell.exe" --restore-desktop

On a fresh installation with the new launcher at the root, use

    "%LOCALAPPDATA%\Programs\Lotus\lotus-shell.exe" --restore-desktop

Approve with the same Windows account, then confirm removal. Save your work and sign out when ready. Verify the Explorer desktop on the next sign-in before uninstalling. The command never selects Lotus or ends the live session. Older root launchers may silently ignore the switch. If all installed versions predate it, use **Lotus desktop choice** and proceed only if the confirmation offers to remove Lotus.

The installed helper can recover an exact Lotus policy even when the fixed launcher is missing. It checks the quoted per-user path and registry type again after consent. A conflict or unavailable registry transaction stops removal. After removal it attempts [Welcome cleanup](welcome-handoff.md) and the original process checks policy absence before clearing permissions. Do not run the internal `--restore-windows` helper directly. If no installed helper works, keep Task Manager available and use the independent administrator recovery plan to restore the recorded policy. Never delete a policy key or overwrite a different shell.

## Recurring sign-in

Select the stable per-user launcher with Windows custom shell policy, then run that exact launcher with --enable-sign-in from Explorer or a healthy supervised session. Each launch consumes permission before startup and restores it only after the dock responds. A failed startup leaves the next login on the Explorer recovery path. An intentional Quit returns to Windows for the session. Use --cancel to clear both recurring and one-use permission, then remove the per-user shell policy to restore ordinary Windows sign-in.

## Native shell services

The [sign-in session](../shell/app/src/supervisor/session.rs) keeps desktop ownership separate from native service permission. Ordinary recurring sign-in tries the Shell32 desktop without the immersive controller. A one-use ordinary trial and recovery after interrupted native startup use the minimal wallpaper window.

| Selection | Startup | Earlier observations |
| --- | --- | --- |
| One-time native trial | After the first responsive frame, start the seven-service controller. | [Capture and paste](native-clipboard.md) worked on the test PC. |
| Recurring native sign-in | The supervised Shell32 desktop gets first claim. If it cannot start, the supervisor tries a local controller. | The guest demonstrated [application views](application-manager-startup.md), [Snap Assist](native-snap.md) and [native panels](windows-shell-components.md#embedded-desktop-checks). Verify each new build at sign-in. |

### Windows servicing

The recurring controller checks its registered classes, three Windows modules and both local symbol files before claiming a saved request. If a prerequisite is missing or different, the supervisor records `deferred` and leaves the existing request in place. It checks again at the next ordinary Lotus sign-in. Cancellation takes precedence. New native requests still require matching prerequisites, and an interrupted or failed controller attempt never uses this exception.

The desktop browser has its own Shell32 check in the supervised child. On ordinary recurring sign-in or during deferral it can register and paint the desktop without starting the controller, a monitor probe or Snap. If the browser cannot start, Lotus uses its wallpaper window. Conversely, when only Shell32 is unavailable, the existing local controller path remains eligible. The acrylic helper and packaged startup tasks retain their separate checks. The one-use trial has no dependency on the recurring controller's symbol cache.

Run [Lotus-Check.cmd](../scripts/diagnostics/Lotus-Check.cmd) to compare these files independently. File matches cannot establish shell policy support, sign-in success or visible Windows features.

### Recovery and diagnosis

Run [read-shell-startup.ps1](../scripts/diagnostics/read-shell-startup.ps1) to compare the current desktop owner with the request for the next sign-in. They can differ. A request is subject to executable verification and health checks. The desktop owner alone cannot prove that Snap works.

The first desktop waits for readiness before startup continues. If it exits later, the supervisor starts one replacement and checks it on the regular health tick. The dock stays up. The replacement has 45 seconds to register and signal readiness. When the child owns a controller, Lotus discards the old service check and runs a new one after readiness. A desktop-only child always restarts without a controller. A replacement cannot confirm a pending grant for its predecessor. An already confirmed choice survives.

If the replacement exits or times out, Lotus waits for its exit before reclaiming the wallpaper, and yields to a competing shell. Neither change reruns sign-in apps. Returning to Windows starts Explorer separately. The search commands `>volume mixer` and `>network connections` open classic controls.

On 19 December 2026, an offline 26100.8875 guest retained the same dock after forced exit of the desktop child. A second service check completed. A newly focused test window changed from unarranged to arranged after Win+Left with the replacement still owning the desktop. The recurring request remained present. A second child exit put the supervisor in charge of the wallpaper. This test covers keyboard arrangement after recovery. It leaves the picker, pointer gestures and recovery during a real logoff unverified.

### Earlier controller trials

The December 16 trial used the default Windows shell component list. Windows reported an Unknown Hard Error 15 ms after the supervisor logged entry into Start. Winlogon restarted the shell. A separate inactive desktop reproduced a fatal startup error when the Windows application manager initialized. The shared Windows failure record then identified appmanager.cpp line 4999, access denied during fallback window creation. This undated record cannot identify the exact fault in the earlier sign-in.

The revised trial explicitly selects Windows message handling, monitor management, settings cache, windowing environment, monitor notifications, acrylic and the immersive shell broker host for delayed WinRT image delivery. See [the paired clipboard trials](native-clipboard.md). The monitor component privately publishes the Windows hook service without subscribing it to Classic Window Manager. Lotus supplies classic desktop mode and listener lifetimes. Edge UI and projection are optional on this verified build and return E_NOTIMPL. The component list omits the application manager and Multitasking View. All private activations require matching system registrations and DLL hashes.

On an inactive desktop, the revised monitor group returned three connected monitors with unique, valid Win32 handles and the expected coordinates through the same object array used by the Windows capture picker. Subscription, completion and reverse teardown passed. Acrylic was excluded from this test to avoid changing session policy. The separate acrylic helper has previously been tested during sign-in. An inactive desktop cannot test controller ownership at sign-in. A controller failure can end the desktop session.

### Daily desktop ownership

On a verified recurring native sign-in, the supervisor owns a hidden
Lotus.DesktopHost recovery window. A second lotus-shell.exe process runs
the Windows desktop browser and the controller on separate apartments.
The dock remains independent. The two launcher processes are expected.
Only the supervisor launches startup apps and manages sign-in permission.

Shell32 owns the wallpaper, icons, selection and context menu. Use Ctrl +
right-click on the desktop for Lotus recovery. An unsupported Shell32 build
keeps the Lotus wallpaper. If the desktop child exits, the supervisor tries
one fresh process. A second failure returns to the recovery wallpaper.
A replacement desktop cannot confirm pending native permission. Once startup has been confirmed, a later desktop restart does not revoke that choice. Ordinary Lotus sign-in
remains independent. Use the same build for the supervisor and dock.

### One-time and recurring native services

Use the policy-selected launcher with `--try-native-once` for one sign-in or `--enable-native-sign-in` for recurring service startup. Both require a healthy recurring Lotus setup. Either choice supersedes the other. Use `--cancel-native` to clear both without changing ordinary Lotus sign-in or interrupting a running controller.

At sign-in Lotus consumes the request before starting the dock. A failure before the first responsive frame leaves Explorer recovery selected. After that frame, ordinary Lotus permission is restored independently. When compatible, the recurring request moves from `native-daily` to `native-running`. After the external check passes and the dock responds, Lotus restores `native-daily` while the original desktop is still present. This keeps the choice through a shutdown where Windows ends the desktop process first. If sign-out beats the next health tick, a completed check and clean controller stop can still confirm the pending request. After controller startup begins, a failed check or loss of the original desktop before confirmation prevents renewal. Cancellation and newer choices take precedence. The files indicate future permission, so use the shell process and service log to identify the active mode. Inspect markers and recent failures with `scripts/diagnostics/read-shell-startup.ps1`.

The supervisor holds an exclusive lock on `session.lock` in the profile while it owns a real sign-in. A second Windows session sharing that profile returns to Explorer without consuming the first session's pending grants. The shorter `permission.lock` protects changes to the six permission files. Cancelling a future sign-in remains possible while Lotus runs. Both lock files may stay empty on disk after exit. Only a held lock indicates ownership.

The external `--check-native-services` command checks the monitor count against Win32, then asks Microsoft for a graphics capture item and its size per display. It does not open a capture session or read any pixels. Check `shell.native_trial` in the log. On the Explorer baseline all three items succeeded. Earlier standalone capture returned 0x80070057 on each display and external shell activation returned 0x80040154.

Win+Shift+S asks Windows to open `ms-screenclip:capture?mode=default&clippingMode=Rectangle` through the registered protocol handler. On Snipping Tool 11.2307 this opened Microsoft's rectangle selector across all three monitors in the native trial. Explicit packaged activation rejected the contract or timed out. To check the shortcut, press it once, verify the overlay spans the displays, and cancel with Escape. A successful launch alone does not establish that the selector appeared.

## Install and update

Setup checks the Windows build and registrations, downloads missing pinned symbols from Microsoft and runs the incoming launcher?s read-only desktop verification. A failed check stops installation. The interactive desktop choice arms both ongoing grants and requires full services. A failure before confirmation can return to Explorer. A failure after startup can leave a degraded session with a warning. Reopen Lotus desktop choice to restore Windows.

For the first upgrade from 1.3, restore Windows using Lotus desktop choice, sign out and back into Explorer, then run Setup. Choose Lotus at Finish and sign in again. Restore Windows before uninstalling or replacing the fixed launcher manually.

In installed 2.0 builds, enable **Prerelease updates** in General, apply and check for updates. An update installs to a new version folder. The fixed launcher and its policy stay in place. The dock verifies the staged installer, waits for Setup and checks the new files and health marker before atomically selecting that version. If staging stops before selection, the old version stays selected. Lotus never signs you out automatically.

**Startup recovery in development builds.** A complete sign-in with a responsive dock and matching supervisor establishes a recovery version. A dock-only restart cannot establish that baseline. If the next eligible update fails three times before the dock is ready, Lotus returns to Explorer. Choose Lotus again to authorize a fresh sign-in. The launcher checks the saved versions and files before attempting one return to the last confirmed release.

With a pre.13 launcher, the first rollback-aware update must complete a healthy sign-in before a later update can roll back. The later supervisor must still be able to start and forward to its predecessor. Missing or damaged supervisors, crashes after readiness and unconfirmed predecessors are outside this recovery path. See the [guest verification procedure](../scripts/diagnostics/lotus-lab/rollback-failure.md).

**Next sign-in** is always available. **Restart dock** is offered only for an explicitly compatible source version. For a dock-compatible release, create installer/dock-from/<target-version>.txt with one tested source version per line, without a v prefix. CI publishes a separate marker for each pair. Omit it whenever the supervisor, desktop services or their protocol must change. Verify compatibility with every supported running supervisor before adding a marker.

## Supervised rehearsal

Build with `cargo build --locked -p lotus-app -p lotus-settings-window`. Keep `lotus-shell.exe`, `lotus.exe` and `lotus-settings.exe` together. The normal desktop already has a shell. On a separate, shell-free desktop with an independent console, run

    .\lotus-shell.exe --rehearse

This refuses an existing desktop shell or even a hidden taskbar. It will never start Explorer as a recovery action. Right-click the wallpaper and open **Lotus** for **Open Files**, **Task Manager**, **Restart Lotus** or **End rehearsal**. From another process on that desktop, `lotus-shell.exe --return` asks the host to stop. The direct `lotus.exe --standalone-shell` path is still useful for dock-only debugging and has no wallpaper or supervisor.

The host spans the virtual monitor bounds. Windows can report success from PaintDesktop while painting solid black. On first paint and after a display or wallpaper change, the host checks samples on each display. If the surface is flat or drawing failed, a worker decodes the configured local image and produces a centered Fill crop per display size. Matching displays share a buffer. The fallback currently supports one static image, without independent per-monitor images, other fit modes or live wallpaper providers.

On the fallback wallpaper, Lotus opens the desktop folder's IContextMenu in a separate process. Windows supplies folder actions and installed extensions. This fallback has no icon view. Hold **Ctrl** while right-clicking to open the direct recovery menu without loading extensions.

The supervisor monitors the dock. The dock publishes readiness after its first frame. The host checks that window and its owning process once per second while the menu is closed. It allows 30 missed checks during startup or 20 consecutive misses after readiness. A requested stop gets five seconds before forced termination of that child only. Two retries are allowed. After 120 consecutive healthy checks, the failure count resets. An intentional quit ends the session. A settings restart goes through the same host and reopens Settings. A competing desktop or taskbar causes Lotus to yield.

The dock checks for loss of its own supervisor. If it disappears, the dock exits and releases the notification area. In a sign-in trial only, it asks the policy-selected launcher to recover Windows. This depends on the dock still processing messages. Keep a separate recovery path for loss of both processes.

The sign-in profile uses %LOCALAPPDATA%\Lotus\standalone-lab for settings, search history and permission. Rehearsals and explicit diagnostics use isolated settings and history under that directory. Rehearsals share the existing logon's work area and use edge reveal on maximized displays.

## Real sign-in behavior

Right-click the wallpaper and choose **Lotus > Sign out** or choose **Power > Sign out** in the dock. Search also accepts `> sign out`. The confirmation defaults to No. Windows handles the sign-out request without forcing apps to close. Signing out consumes no new trial permission. Only one-use sign-in permissions need re-arming.

The primary dock supplies screen-space minimize and restore targets for tracked windows, including grouped apps. Only the supervised sign-in dock takes an empty taskman slot and sets the session-only ARW_HIDE flag. It releases that flag on normal exit if it changed it and still owns the slot. Both native integration points are version-dependent. On Windows 11 build 26200 the taskman message consumed signed 16-bit coordinates. A disposable window animated toward its icon and back. Secondary dock targets have not been implemented.

On the second sign-in, Windows reported the configured wallpaper path but PaintDesktop returned success with a black client area. The desktop falls back to a cached fill image. The legacy accent policy rendered an opaque tint even over white. A clear tint passed colours through without blurring them and was removed.

In the December 15 standalone trial the desktop registered successfully and all three displays used decoded wallpaper. All six selected startup entries were queued. Transparency policy stayed empty for 30 seconds. Hosting the two Windows components changed it to Enabled in 27 ms. Settings and Petal blurred immediately. Both dock sections still showed sharp content with DWMSBT_TRANSIENTWINDOW. Switching those same windows to the explicit acrylic accent restored visible blur, confirmed by the user. The dock and popups now use this same accent.

Only the supervised sign-in dock reserves space. When auto-hide is off, Lotus uses the existing AppBar geometry to set a session-only Windows work area on displays with a dock. It releases its reservation when auto-hide is enabled or the dock exits normally, provided the work area still matches. A real fullscreen application remains distinct from a maximized window. The embedded controller provides [native snapping](native-snap.md). Lotus no longer assigns drag zones or implements a parallel tiler.

The message loop wakes the supervisor once the primary dock reports a ready presentation on a healthy graphics device. Initial device loss defers that signal until a successful recovery frame. The supervisor checks its child PID, desktop ownership, readiness marker and a bounded response before continuing. The ordinary health tick still detects readiness if the message is missed. Rehearsal and dock restarts never replay startup.

Lotus skips startup apps in Safe Mode. The user Run restriction covers user Run entries and packaged startup, while the machine restriction covers both machine Run views. Startup folders keep their own approval checks. A volatile key under HKCU\Software\Lotus.SignIn identifies the current authentication session. A replacement supervisor skips an already claimed batch even if the previous supervisor exited partway through dispatch. If the profile cannot store the claim, Lotus logs the error and continues with one batch per supervisor.

The [Explorer sign-in inventory](research/explorer-logon.md) maps the observed task tables to Lotus responsibilities. Lotus reads machine and user Run entries, policy first within each hive, then the 32-bit machine Run view and the common and user Startup folders. It keeps the corresponding Run restriction for each policy row. Policy rows have no ordinary StartupApproved group. Ordinary Run and Startup folder entries respect explicit approval states, including disabled and unknown. The workers can overlap, so launch completion order varies.

On recurring, unelevated sign-in, Lotus snapshots current-user RunOnce before dispatch. It respects the user RunOnce restriction and accepts local absolute EXE commands up to 260 UTF-16 units. Classic Application Restart # entries go first. The rest wait for classic dispatch to return. A registry transaction compares the original name, type and contents and commits deletion before launching each accepted command. Launch failure after consumption does not restore the entry, consistent with [ordinary RunOnce semantics](https://learn.microsoft.com/en-us/windows/win32/setupapi/run-and-runonce-registry-keys). An unavailable transaction, changed value, missing target or unsupported command leaves it to Windows. Machine entries, ! and * prefixes, packaged SavedApps and full session saving remain outside this implementation.

On verified Windows builds, Lotus asks Windows to activate enabled and policy-enabled packaged startup tasks. If the registered service, DLL version or task list cannot be verified, Lotus skips packaged startup for that session. It never substitutes a normal interactive launch. Manual launches through search remain available.

The packaged worker runs alongside classic startup. Only bare, family-specific execution aliases can be superseded by an equivalent packaged task. Commands with arguments, uncertain alias ownership or differing launch options remain separate. Classic startup waits up to five seconds for ownership of candidate aliases to be resolved. A late worker skips any matching tasks it could no longer claim. An activation that stalls can delay later packaged tasks.

[Startup timing diagnostics](../scripts/diagnostics/read-startup-timings.ps1) read an explicit log and report numeric fields. Missing fields are unknown. The native-outcome file stores one display-only result under the profile lock. No launcher reads it to grant access. The [current and next sign-in report](../scripts/diagnostics/read-shell-startup.ps1) distinguishes it from live ownership and permission. An accepted request does not establish whether the app stayed running or opened in the background. Verify presentation at a real sign-in.

The notification receiver accepts an omitted callback window for updates to an existing live GUID registration. ADD still needs a valid owner. A disposable Shell_NotifyIconW client verified version negotiation, hiding, showing, focus, deletion, mismatched owners, stale GUIDs and legacy numeric IDs.

## Wallpaper and acrylic investigation

Static inspection of the installed x64 Windows 11 binaries (user32 version 10.0.26100.8875) with matching Microsoft public symbols identified three separate paths. These are implementation observations for this build, not public API contracts.

- **Wallpaper pixels.** In user32, [PaintDesktop](https://learn.microsoft.com/windows/win32/api/winuser/nf-winuser-paintdesktop) gets the shell window and its bounds. It requests a bitmap from that window through a shared mapping named `Local\Microsoft-Windows-DesktopBackground`. In shell32, `CDesktopBrowser::_WndProcBS` handles the request by calling `CDesktopBrowser::PaintWallpaper` into the mapping. Without a shell window, user32 goes straight to `NtUserPaintDesktop`. This matches the trial's null shell window and successful black paint. Registering an empty window cannot supply the missing renderer. A handler that delegates straight back to PaintDesktop would risk recursion.
- **Blurred wallpaper.** In shell32, `CWallpaperRenderer::UpdateBlurredWallpaper` prepares per-monitor content. `PaintBatch::SubmitVisuals` creates a shared compositor surface, commits it and calls the private `DwmpSetBlurredWallpaperSurface`. That is a separate operation from copying wallpaper into a DC. Neither a successful PaintDesktop call nor a visible wallpaper proves the surface is available.
- **Permission to render transparency.** In twinui.pcshell, `AcrylicPolicyManager::SubscribeToServices` evaluates power saving, composition capabilities, high contrast and the transparency preference. `UpdateAcrylicState` publishes the resulting policy through `WNF_IMSN_TRANSPARENCYPOLICY`. In uDWM, `CWindowList::RegisterTransparencySystemPolicyChangeEvent` queries and subscribes to that state. `OnTransparencyPolicyChanged` updates accent state. `CAccent::_AnyTransparentBackground` accepts a clear gradient directly but checks this policy for blur and acrylic. System backdrop code also checks it. This explains how clear tint can work with opaque acrylic. The first two trials did not measure this policy.

For the next authorised test, compare the effective policy read-only in an Explorer sign-in and a fresh Lotus sign-in with the same settings. Distinguish missing data, denied queries, disabled and enabled. Test a moving edge behind Desktop Acrylic separately from a desktop wallpaper change behind Mica. If policy is enabled in both sessions, investigate the compositor surface separately. If it differs, investigate shell service initialization first. Do not force a policy value or ship private compositor calls.

### Which Windows services could Lotus reuse?

Offline inspection of the x64 10.0.26100.8875 shell DLLs and their matching Microsoft public symbols confirmed a narrower candidate than starting all of Explorer. The subsequent live trial activated only the first two components below.

| Windows component | Evidence on this build | Implication for Lotus |
| --- | --- | --- |
| Immersive Window Message Service | `twinui.dll` creates a worker window during service publication and supplies notification registrations. | The supervisor owns the helper across dock restarts. |
| Acrylic Policy Manager | `twinui.pcshell.dll` registers a component factory. Its subscription method requests the window message service and returns on failure. It then registers for composition, transparency and energy changes before evaluating policy. | The pair published policy successfully on this build. Construction alone skips the subscription that evaluates policy. |
| Shell hooks, hotkeys, snap and app transitions | Separate entries in the built-in component table. | Later trials should test one owner per action. Lotus already handles shell hook requests, arrow shortcuts and edge snapping. Verify native behaviour before removing any of them. |
| Audio flyout and notification managers | Separate entries in that table, distinct from the Win32 tray receiver. | Investigate independently. Keep Lotus's notification-area receiver and app menu callbacks. |
| Wallpaper and desktop rendering | Explorer's `CreateDesktopAndTray` calls shell32's `SHCreateDesktop` with a tray object. The desktop browser handles wallpaper requests. | Starting the immersive controller alone does not demonstrate desktop rendering, Mica or a valid wallpaper provider. |

**Why the full controller is a poor first experiment.** [CustomShell](https://github.com/MishaProductions/CustomShell/blob/master/CustomShell/CustomShell.cpp) and [Explorer7](https://github.com/WindowsShell/explorer7/blob/main/explorerwrapper/ImmersiveShell.cpp) use a shell builder and controller. The installed builder consults a Winlogon configuration and has a built-in table of 148 candidate entries, subject to component filtering. The installed controller in `Windows.ImmersiveShell.ServiceProvider.dll` creates a dispatcher, initializes components, announces immersive shell startup to the session and runs a message loop. Even a filtered controller can advertise a service set that Lotus does not supply. Avoid that side effect in a material-only experiment.

The controller exposes Start, Stop and SetCreationBehavior. The [older Explorer7 behaviour interface](https://github.com/WindowsShell/explorer7/blob/main/explorerwrapper/ImmersiveShell.h) omits the installed implementation's OnImmersiveShellCreated callback before GetMaximumComponentCount and the per-monitor methods. Its method positions and numeric exclusions are unsuitable for this build. Component indices are evidence about this one table only. No private offsets, component IDs or activation code belong in the normal dock.

### Sign-in ownership and service experiment

Only the real sign-in supervisor attempts to register its wallpaper window with Windows. It checks for a vacant slot, calls `SetShellWindow` and compares the resulting handle with its own. The dock accepts that exact host from its parent. An unrelated desktop or tray still blocks startup. The host window lives across dock restarts and is destroyed before Explorer recovery. Rehearsals leave shell registration alone. Registration supplies neither a wallpaper mapping nor a Mica surface.

The supervisor writes `shell.material` samples to `%LOCALAPPDATA%\Lotus\logs\lotus.log` before and after desktop creation, at dock readiness, on changes during the first 30 seconds and at settling. Look for `shell.desktop` and `shell.wallpaper` to distinguish registration, native paint and image decoding. [The observer](../scripts/diagnostics/observe-desktop-shell.ps1) with `-IncludeTransparency -Seconds 15` also reports whether Lotus owns the shell window.

1. Compare with Explorer under the same settings. If policy is enabled, test a moving edge behind the dock. If disabled, check high contrast and power settings. Denied queries or unfamiliar data are inconclusive.
2. On a real standalone sign-in with missing or empty policy, the supervisor starts the helper once alongside the dock. Rehearsals never do so. The selected `lotus-shell.exe --try-acrylic` can request a manual retry during a responsive standalone sign-in if policy remains absent. Check the log for actual activation. The helper verifies both COM registrations and exact DLL hashes, creates its own STA dispatcher and hosts only the message service and acrylic manager. Windows evaluates policy. Lotus never forces a value or announces immersive shell startup.
3. Compare `before-components`, `components-ready` and `components-settled` with visible blur. Run `lotus-shell.exe --stop-acrylic` to unsubscribe and withdraw services in reverse order. A stopped helper does not guarantee Windows reset its last published state. The supervisor gives startup 15 seconds and shutdown two seconds. It never automatically retries. Closing the supervisor pipe requests shutdown even after parent loss.

The installed build's `CShellSnapComponent::SubscribeToServices` references monitor, multitasking view, raw input, window message and shell hook services. `CAudioFlyoutController::SubscribeToServices` references shell hooks, virtual desktop notifications and multitasking view visibility. The acrylic pair cannot supply those dependencies. Leave native Snap and flyout activation off to avoid competing for input or installing a partial UI.

### Native Snap investigation, December 15

The first disposable probe could create Snap but failed when creating the Privileged Operations Service with E_ACCESSDENIED. Repeating the test inside the process that owned the shell window on a separate, noninteractive desktop succeeded at normal user privilege. Keep this distinction when testing future builds. A separate helper like the one for acrylic cannot assume the host process's role.

On this build Snap subscribed successfully with a process-local service provider publishing the following Microsoft components. The order below records the successful probe. It does not establish a working startup order for the full service set.

1. Immersive Window Message Service, Application View Manager, Immersive Monitor Manager and Immersive Settings Cache.
2. Tablet Mode Controller, Multitasking View, Window Management Events, Tablet Mode Positioner Manager and Privileged Operations Service.
3. Snap Component, Raw Input Provider, Immersive Shell Hook Service and View Presentation Mediator.

The unregistered positioner manager and operations service came from the installed twinui.pcshell COM class factory. No copied Windows binaries, patched components or synthetic services were used. The WindowsUdk layout route also asks the shell for its extension when called outside the desktop owner.

Snap subscription is only a dependency check. Monitor Manager and the hook service still need system mode and Classic Window Manager. Both follow the application manager initialization path. Creating Immersive Application Manager terminated a disposable probe (0x80270233), and subscribing Multitasking View terminated another (0xc0000409). Keep both experiments off the sign-in desktop. No native picker, groups or Snap Assist have been verified. Lotus still owns its existing arrow and edge placements.

### Updating a running trial

Build with `cargo build --release --locked -p lotus-app -p lotus-settings-window`. Close Settings, then run `scripts/diagnostics/update-dock.ps1` for a dry run. Add `-Apply` to refresh the dock and Settings through the running supervisor. The script checks readiness and attempts rollback on failure. Supervisor changes require a fresh sign-in.

## Sign-in trial contract

The separate sign-in path requires the [per-user Custom User Interface policy](https://learn.microsoft.com/en-us/windows/client-management/mdm/policy-csp-admx-winlogon#customshell) to already point to the full launcher path, with no arguments. Only use a recoverable test account with an independent administrator and a known way to restore the previous policy. Keep the executable at a stable path outside Cargo build output. Before any trial, record the original policy and verify access to Task Manager and policy recovery.

- Run `lotus-shell.exe --arm-once` from Explorer or from a supervised Lotus session on the default desktop with a responsive dock and its own tray. It checks the policy and verifies that the dock and Settings executables exist, then creates `next-sign-in` in the sign-in profile for this executable only. Check the process exit code. Zero means success.
- `lotus-shell.exe --cancel` removes that permission. It does not change policy.
- At sign-in the launcher consumes permission **before** starting the dock. Missing, mismatched, undeletable or hour-old permission means it should start Windows instead. When Lotus exits or exhausts its retries, the launcher attempts to start the system Explorer and checks for a registered desktop for up to ten seconds. It requests Task Manager if the desktop fails to appear. It skips recovery during sign-out.
- To leave a running trial, choose **Lotus > Return to Windows** on the wallpaper or run `lotus-shell.exe --return`. If both Lotus processes are unavailable, use Ctrl+Shift+Esc or Ctrl+Alt+Delete to reach Task Manager and restore the previous policy through the independent recovery path. A folder window alone is not proof that the Windows shell is back.

**The policy persists.** One use applies to the permission file only. Restore the previous policy and verify a normal sign-in before moving, deleting or updating the launcher. If Windows cannot start the launcher, its fallback cannot run.

## Verified on a separate Win32 desktop

On Windows 11 Pro build 26200, an alternate desktop created with CreateDesktopW had no shell or taskbar. The test launched the branch executable there with a temporary local app data directory, a test profile folder, and auto-hide disabled. The test used a separate desktop so the ordinary desktop could remain available.

Two launches produced a visible dock. Window messages addressed to the lab dock and Search invoked **> files** three times. Each opened a visible CabinetWClass window on the alternate desktop. The repeat run verified the test folder title twice and exited via **> quit**. No shell or taskbar was observed there, and the original desktop shell and taskbar handles were unchanged.

A separate run exercised the switcher with three minimized fixture windows. Calling begin, cycle and commit opened the switcher and restored one window. This used temporary instrumentation and no physical Alt+Tab. The standalone **> show desktop** command minimized eligible windows, skipped pre-minimized and non-minimizable windows, ignored a closed target, and left a newly opened window alone on restore. Quitting while the desktop was showing also restored the windows Lotus minimized.

One inactive desktop case still needs investigation. Destroying the newly activated test window before opening Search led to a roughly two-second pause inside native activation. Keeping that window alive avoided the pause. The command completed in both cases.

This checks folder delegation within one existing Windows logon. The original Explorer session was still available. A separate desktop is not a security boundary and does not prove cold sign-in, physical keyboard routing, or behavior without any Explorer shell in the session.

## Notification area

The standalone session owns one invisible, zero-size `Shell_TrayWnd` named `Lotus Notification Area`. Windows routes `Shell_NotifyIconW` calls to it. This is a compatibility endpoint, not a visible taskbar, work-area reservation or registered desktop shell. Lotus provides its own notification area. The observer reports Lotus receivers separately using the hidden window title as a diagnostic hint.

Use **> tray** or the background apps control. Both open the same Lotus popup. The list is a snapshot taken when opened. Shift-click the background apps control to include hidden icons with a callback for this opening only. Their tooltips identify them as hidden. When a revealed app supplies no icon or name, Lotus tries its callback owner?s executable for the missing details. Closing, replacing or changing the visibility of a registration invalidates stale actions. The registry owns copies of icon handles, rasterizes visible icons on demand and caps storage at 256 registrations. No file paths, balloon contents or icon history are stored. A desktop-local TaskbarCreated announcement lets already-running apps register again.

The private Shell32 envelope was observed on this Windows build. Registration uses the validated 1,484-byte layout. Geometry uses a separate 40-byte request. Unsupported messages and sizes are rejected. This is not a complete Explorer tray implementation. Balloon notifications, hover events, double-click gestures, elevated clients and other Windows builds remain unverified or unsupported. The receiver does not relax Windows message filtering.

Disposable client windows used the actual Shell32 API on the alternate desktop. Checks covered startup re-registration, add, duplicate rejection, modify, hide, show, delete, version negotiation, two GUIDs with the same numeric ID, keyboard selection beyond the first six rows, pointer and context callbacks, stale selection and process-window cleanup. With the receiver active, two more folder opens produced File Explorer windows and no registered shell. The Lotus Settings window also opened and closed, then the tray still accepted input.

### Application compatibility on the inactive test desktop

Right-click checks sent mouse messages to the Lotus row and inspected the client window that opened. The menu contents and actions came from each application.

- **Steam** opened a 189 by 456 SDL popup in two runs. Steam's web helper launch log confirmed both popup owner process IDs. No Steam menu item was invoked. The client was shut down separately after each run.
- **Notepad++ 8.9.4 portable** opened its own tray menu. Selecting Activate restored the editor.
- **AutoHotkey 2.0.19**, both 32-bit and 64-bit, opened its standard menu for an idle script. Selecting Open showed the script window.
- **Electron 40.10.2** delivered the raw right-click event to a disposable client. Its built-in context menu did not appear. The inactive desktop reported no foreground window and Windows denied the foreground grant. This still needs an interactive desktop check. Discord Phoenix was tested separately during the real sign-in. Its Rust tray client requires a successful Shell_NotifyIconGetRect before opening the menu. The receiver now returns the last invoked icon's screen origin and size in response to the observed two-part geometry query. Before first invocation, or for removed or hidden entries, no anchor is available. Live verification found a ten-item native menu owned by Phoenix. No menu command was selected.

Lotus asks Windows to let only the selected icon's live owner take foreground focus while the Lotus popup is still active. A denied grant does not suppress the callback. This does not bypass Windows focus policy.

## Recovery and layout checks

The supervised rehearsal handled a frozen dock UI thread, two successive crashes and a bounded stop at the third failure. A disposable tray client registered again after replacement. Killing the supervisor caused the dock to exit and release its receiver. The external return command also worked with the desktop menu open. A simulated foreign taskbar caused a clean exit without closing the foreign window. A missing dock executable ended rehearsal without launching a desktop.

In the shared-work-area rehearsal a maximized fixture on the primary monitor temporarily hid the dock. On the portrait monitor with replicas enabled, only the portrait dock hid. Restore and minimize returned the docks to their prior bounds. The host spanned the measured virtual screen. These checks used window messages and bounds, without physical keyboard or pointer input or visual inspection of wallpaper pixels.

A disposable launcher harness used real temporary permission files with simulated policy, desktop and process-launch responses. It checked arming, cancellation, expiry, path mismatch, consumption, failure fallback, shutdown and the Task Manager decision. It cannot establish what Windows actually does at sign-in.

## Checking folder delegation

Run `scripts/diagnostics/observe-desktop-shell.ps1 -Seconds 60` from a second console on the same desktop. Expect zero shell windows and Windows taskbars, one Lotus desktop host and one Lotus tray receiver in a supervised rehearsal. The observer samples every 250 ms and can miss short transitions.

Use **> files** and the **Lotus** wallpaper submenu to open the profile folder. Check navigation, context menus and file dialogs, then close and repeat. A new tab may reuse a window. Verify that the shell and taskbar stay absent. On exit the host and receiver counts should both return to zero.

## Remaining interactive checks

On the sign-in desktop, maximized Zen occupied the 2560 ? 1376 work area above the 64-pixel dock strip. A disposable window verified keyboard halves, quarter, restore, maximize-to-half placement and mouse edge snapping. In a separate host rehearsal, wallpaper pixels were present on all three monitors before and after refresh. Windows supplied the desktop menu entries and the recovery submenu was available.

Still verify fresh sign-in with the new supervisor, real startup launches, return to Explorer, physical Alt+Tab routing, fullscreen games, monitor hot-plug, sleep and resume. Test the mixer, network and time settings in that session.
