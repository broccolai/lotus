# Windows shell components under Lotus

Start with the [Explorer lifecycle comparison](explorer-parity.md) when
investigating a missing behavior. The component list alone omits work done
by the desktop browser, taskbar and sign-in coordinator.

## Standalone modes

At `769bc91` (19 December 2026), [Session::begin and first_frame](../shell/app/src/supervisor/session.rs)
distinguish these paths. Check the supervisor's `shell.mode` diagnostic for
the initial choice and subsequent recovery records for changes. A permission
file describes a future sign-in. The historical **Live**, **Failed** and
**Hold** labels below cannot identify the components running today.

| Selected path | Desktop and services |
| --- | --- |
| Ordinary standalone, native services off | Lotus wallpaper and optional material helper when policy is missing and the dock is unblocked. One-use shell permission also takes this path. |
| Daily sign-in with a one-use native request | Wallpaper first. After the responsive dock frame the supervisor starts the [limited controller](../windows/native/src/desktop/host/native_trial/selection.rs) with seven entries, including broker host 21. |
| Recurring native sign-in | The [desktop child](../windows/native/src/desktop/host/view_process.rs) gets first claim on the Shell32 browser and hosts the embedded controller. If the view is unavailable at startup, the supervisor tries a [local embedded controller](../windows/native/src/desktop/host/controller.rs). A working local controller alone does not establish an icon view. |
| Rehearsal | No sign-in batch or automatic material helper. Separate diagnostic selections establish only what that experiment exercised. |

The [external check](../windows/native/src/desktop/host/native_trial.rs)
compares provider monitors with Win32 and checks capture items. It cannot
prove usable input, Snap or paste. See [Application Manager](application-manager-startup.md)
and [native Snap](native-snap.md) for embedded behavior. Windows handles
placement on this path. The Lotus tiler was retired. Win+Z is deliberately
suppressed after a guest crash and the maximize-hover picker remains unverified.

## Embedded desktop checks

These checks used Windows 11 Enterprise LTSC 26100.8875 on 18 December 2026. Each run started from a fresh offline guest with no Explorer process. The guest supervisor suppressed startup apps. The desktop used the embedded controller and a release build of the Lotus dock. These results do not validate the installed Pro session or attribute a feature to a single component.

| Action | Evidence | Remaining limit |
| --- | --- | --- |
| Volume and network | A click on each dock icon opened Windows Quick Settings. The panel area matched the direct `ms-controlcenter:` and `ms-availablenetworks:` controls respectively. | The guest had no usable audio device or Wi-Fi adapter. Device and network selection need hardware checks. |
| Windows shortcuts | Win+A, Win+Ctrl+V, Win+K and Win+P showed native panels. | The virtual graphics adapter reported that projection was unavailable. No devices were connected or switched. |
| Tray menu | A separate Win32 client added an icon, received the legacy right-button-up callback on keyboard activation, opened its menu, reported one item selection and removed the icon. | Real third-party apps, GUID-based clients and monitor changes need separate coverage. |
| Rotation | After switching from 1280 by 800 to 800 by 1280, the dock stayed at the bottom. Win+Alt+Down arranged a test window in the lower half and showed Snap Assist. Windows still reported the window arranged after returning to landscape. | One virtual display at 100% scaling. |
| Fullscreen | The foreground test form left the dock exposed when normal and maximized. At 1280 by 800, the maximized work area ended at y=736. Borderless fullscreen covered the dock and owned its center hit point. Restore returned that point to Lotus. | One virtual display. Mixed-DPI and stacked displays still need physical checks. |
| App switching | With the Lotus switcher disabled, holding Alt and tapping Tab displayed the Windows thumbnail switcher. Releasing Alt switched focus from B to A, then back to B on repeat. Ctrl+Alt+Tab and Enter selected A again. | A simultaneous synthetic key release left the picker visible. Win+Tab changed focus without showing Task View. Win+M did not visibly minimize the fixtures. |
| Notifications | The initial control reported Enabled but showed no banner. A [later guest experiment](explorer-parity.md#notification-comparison-18-december) observed ShellExperienceHost startup and a timeout after session completion. | No visible banner or user callback in Lotus. Earlier Explorer controls displayed the same fixture and accepted a click and dismissal. Cleanup callbacks do not count. |
| Input UI | A separate guest allowed the default controller list without excluding the touch keyboard experience. Startup succeeded, but neither Win+V nor Win+period showed a panel. | No evidence that a given component initialized successfully just because startup completed. The daily host again excludes the touch keyboard experience while investigating two desktop exits after sign-in. The cause remains unconfirmed. See the later input experiment below. |
| Other shortcuts | Win+N, Win+Alt+D, Win+X and Win+R produced no visible panel. Shell.FileRun, the Run shortcut and the Run namespace item also returned without showing a dialog. | Keep clock settings available. The [later Win+R run](explorer-parity.md#taskbar-activity-19-december) showed the dialog with a temporary owner. Immediate typing remains unchecked. |

### Input panel investigation, 19 December

Explorer 26100.8875 uses the same shell service for clipboard history and
emoji at RVAs 0xdd5d0 and 0xdd869. In an isolated guest, routing both
requests coincided with two desktop process exits while the dock stayed up.
The event pointed to a general failure path in twinui.pcshell. It did not
identify the cause. Keep these bindings out of the sign-in build.
Clipboard history, ordinary image transfer and screenshot activation
require separate checks.

The unfiltered experiment was superseded in `0bebae2`. The
[embedded entry](../vendor/nickel-uwu/src/host.rs) requests the
[creation filter](../vendor/nickel-uwu/src/controller.rs) before Start.
It preserves Windows' selection with two exceptions. Excluding the touch
keyboard experience (slot 94) remains a precaution. The second exclusion
targets GamingOverlayExperienceManager by class ID after two pre.9 dumps
showed a null wrapper during window teardown. This may affect Game Bar
overlay display and tracking. See the [component evidence](../vendor/nickel-uwu/ORIGIN.md).
The separate Application Manager adaptation remains.

For future comparisons, measure dock targets from the current right edge after other windows have settled. Verify the window under the pointer belongs to the test dock. Compare the actual panel against a direct activation and confirm the same supervisor and dock survived the entire action.

## Desktop view and wallpaper

An offline guest on 26100.8875 ran Lotus with the embedded controller, no Explorer process and a separate interactive desktop helper. Three synthetic text files identified the intended desktop. The guest used one virtual display. The results concern the Windows desktop view, independently of window snapping.

| Host | Observed result |
| --- | --- |
| ExplorerBrowser with desktop flags | Rendered the folder on a white background and included extra namespace items such as drives and Libraries. |
| Direct IShellView with an IShellBrowser site | Transparent drawing, a real selection rectangle and multiple selected items. The namespace still included unwanted items. |
| Shell32 desktop host | Creating the host left it hidden. Showing the window alone gave a blank view. Completing the visual startup step produced Recycle Bin and exactly the three files, native selection and the classic Windows background menu. |

The USER32 PaintDesktop call returned success with only black samples on a real, visible test window before Lotus started, after shell readiness and after setting a two-colour BMP. The Lotus fallback displayed the two colours. The Windows wallpaper service returned the correct path and accepted a change. Neither success code establishes that an image reached the desktop.

On this build the renderer lives behind shell32's CDesktopBrowser and CDesktopWallpaper. The inspected Explorer startup calls SHCreateDesktop and SHDesktopMessageLoop and requests the desktop visuals separately. No new immersive slot was enabled. This comparison kept Application Manager running throughout the native desktop tests.

The integrated Rust run on 18 December used the updated dock, a separate debug desktop helper and the existing guest supervisor. The monitor property came from the dock. With the Lotus wallpaper hidden, samples on opposite sides of the desktop matched the coral and midnight-blue bitmap. A drag selected multiple items. A right-click showed the classic menu and an outside click dismissed it. Dragging Apple.txt onto Basket showed a move cue, removed the desktop icon and created Basket\Apple.txt. The original supervisor and dock remained present, with no Explorer process at either checkpoint.

The retired debug probe used a separate STA process with a disposable guest and a matching Shell32 build. The [supervised browser](../windows/native/src/desktop/host/desktop_view.rs) now owns the desktop site on the recurring browser path.

Explorer's startup table on this build places `_StartDesktopApiSurface` before
`_StartImmersiveShellAndTaskbar`, followed by `_StartWaitForDesktopVisuals`.
The desktop browser registers its own window as the shell during creation.
The wallpaper transition code calls `GetShellWindow` to find its receiver.
A second desktop painted behind a placeholder shell window is therefore a
poor test of live updates, even when both processes report success.
Explorer's `SaveTrayAndDesktop` asks the browser to save its state (0x44d).
The browser also saves on destruction and DPI changes. Leave the layout in
Windows' hands rather than storing another copy of the user's icon positions.

Three details mattered in the guest.

1. CDesktopBrowser::PaintWallpaper reads TaskbarMonitor from the tray window. The [Lotus receiver](../windows/native/src/desktop/notification_area.rs) publishes the monitor of the actual dock. Without that property even selection repaints were black.
2. IDesktopWallpaper::GetWallpaper reaches CDesktopWallpaper::_EnsureImagesInitialized. A control with repeated repaints alone remained black. A read followed by a repaint drew the two expected colours with the Lotus wallpaper window hidden. No wallpaper write was necessary to initialize the renderer.
3. The icon list must repaint after the read. An earlier repaint of the outer window alone left most of the background black. A selection gesture could then expose the image only in the newly invalidated area.

The original separate debug browser probe is retired. Reproduce this on the supervised desktop child in a disposable guest. Observe the registered owner and the dock separately. After replacement verify a new browser owner and a fresh external service check. Do not start a second browser beside a working one.

#### Desktop ownership comparison, 18 December

On the disposable 26100.8875 guest, the separate view accepted a JPEG change
but still returned and displayed the old image. In the subsequent experiment
the guest supervisor left the shell window vacant and created the desktop on
its own STA. The immersive controller was off. Windows returned the new path
and the two sampled colours switched sides before any further setter call.
These runs changed ownership and the startup sequence together. They do not
isolate the effect of each startup message.

The synthetic file test opened the renamed kiwi.txt in Notepad and deleting
it left Mango and Pear untouched. After a separate icon drag, the desktop
thread shut down cleanly. Trying to create another view in that same process
lost shell ownership. A fresh supervisor and dock in the same Windows session
restored the moved icon. The fixture reapplied its original bitmap before the
second launch, so this does not measure wallpaper persistence. The single
guest display rotated to portrait and back. The classic Windows context menu
dismissed on an outside click. The Windows 11 presenter remains unverified.

The combined guest control let Shell32 register Progman first. The embedded
controller kept a private window for its own timers and messages. It skipped
the second shell registration only after checking that the current process
owned the registered Progman. The controller started, the desktop stayed
visible and the JPEG change reached the screen. The recovery menu initially
stayed visible when the desktop took a click. Giving it its own foreground
owner fixed dismissal in the combined guest, including Ctrl + right-click.
The fixture uses rehearsal recovery commands. No sign-out action was tested.

In that configuration a Win + Left attempt left the test form unchanged.
In a separate run the fixture explicitly focused the form and dragged its
caption to the left edge. Windows returned `IsWindowArranged=TRUE` and a
frame of (-7, 0, 654, 743) on the 1280-wide display. This checks side drag,
not keyboard layouts, Snap Assist or the other services at sign-in.

Rotation alone previously left a 480-pixel strip uncovered below the old
800-pixel desktop. The browser handles monitor device changes by posting
0x44b to itself. Scheduling that same refresh on WM_DISPLAYCHANGE produced
800×1280 bounds for Progman, DefView and the icon list. Both wallpaper
colours reached the lower part of the rotated display and survived the
return to landscape. Only one virtual display was attached.

#### Dock replacement and desktop redraw, 18 December

On the inspected Shell32 build, CDesktopBrowser::_OnCreate (0x4a7e79)
gets the tray HWND once. PaintWallpaper (0xe95d2) and
GetViewRectsMinusToolbar (0x12d481) reuse it to read TaskbarMonitor.
The dock can restart independently of this browser. A new receiver with
the same class and property cannot repair the browser's cached handle.

In the combined guest, terminating the verified dock child replaced the
tray and left the desktop window unchanged. The wallpaper initially looked
correct. Dragging a selection and releasing it exposed a black rectangle.
All 69,690 pixels in a 230 by 303 interior sample were black. With a
message-only window owned by the desktop STA supplying the monitor for
the browser lifetime, the repeat restored the original coral across the
same sample. The new dock reserved the same 64 pixels. This window has no
tray registration, does not receive application icons and exits with the view.

Changing wallpaper after recovery exposed another failure. The supervisor's
hidden background showed itself on a settings broadcast and covered the icons.
The desktop list still existed and reported the correct size. Keeping the
hidden host out of repositioning fixed this. After another dock replacement
the five icons stayed visible across a JPEG change, portrait rotation and
return to landscape. The dock followed the bottom edge. A right-click opened
the classic Windows desktop menu and an outside click restored the image
under it exactly. Application Manager ran throughout both comparisons.

### Window events and hosted apps (18 December)

The combined guest revealed two independent failures. With the Windows
desktop active, GetShellWindow returns Progman. The [controller](../vendor/nickel-uwu/src/host.rs)
processes view events on a different window. It now publishes that window on
the shell while the service is available. The [dock](../windows/native/src/desktop/host.rs)
checks that both windows belong to its supervisor on every send. Update the
dock and supervisor together.

In desk18aj all 28 observed events went to the desktop. In desk18ak all 28
reached the controller and returned S_OK. After rotating from 1280 to 800
pixels wide, the Windows top-edge input window resized from 1265 to 785
pixels wide. That first comparison verified the input region only.

Separately, a restored app frame could show stale pixels while its live
CoreWindow was detached and cloaked. The [presenter](../vendor/nickel-uwu/src/auto_present.rs)
now rechecks the parent relationship before treating a pair as settled.
In desk18am, following a supervised dock restart, Settings regained focus
but ignored a click on its navigation button. In desk18an the client was
attached and uncloaked after restore, and the same click opened the menu.
Disabling presentation in desk18al left Settings on the splash screen with
Application Manager still running. That isolates the helper. Removing
Application Manager remains untested here.

The daily arrangement, with the controller owning the shell window, needed
its own check. In desk18as event delivery passed but the second Settings
window still froze. A minimized frame can legitimately lose its client.
The presenter now waits until restore to start recovery and gives a closing
frame one retry interval to disappear. In desk18au both launches accepted
the navigation click across a dock replacement. All 31 controller events
returned S_OK. This used an instrumented supervisor in an offline VM with
startup apps disabled, not a normal sign-in.

Desk18ax repeated the second launch with four additional minimize intervals
(550, 1700, 4200 and 860 ms). Each restore sample had a foreground frame
and client child. Both menu images matched the working reference. The guest
also logged one Application Error 1000 with status 0xc0000710. The two PE
timestamps match svchost.exe and ntdll.dll on the corresponding local build.
The log retained neither the image names nor a service identity. Attribution
and any relationship to the gestures remain unknown.

In desk18aw the combined desktop stayed registered while the dock was
replaced. The second Settings launch was minimized for 18.7 seconds, beyond
the presenter's 15-second slow-launch threshold. Its client was attached
at the 1.8-second restore sample and the menu opened. A separate resizable
test window went from IsWindowArranged false to true on a left-edge drag.
The visible window occupied the left 640 by 736 pixels above the dock.
It was no longer foreground at sampling time. This run did not identify
the foreground owner.

Desk18ay rotated the combined desktop to 800 by 1280 after replacing the
dock. Dragging to (0, 910) arranged the window at y=608, the bottom half
of the 1216-pixel work area. With a second window available, ForegroundStaging
in the supervisor owned focus through the sample 1.9 seconds after Escape.
The screenshots did not demonstrate a usable second-window picker.
Recheck focus after animations settle before claiming Snap Assist or
introducing any focus override. Neither edge test exercised a real sign-in.

### Isolated desktop and recovery

In desk18ba the controller in the supervisor failed Start with 0x8001010E
when the desktop ran in a separate process. In desk18bb both ran in the
child on separate apartments. Windows created the desktop and icons. The
supervisor replaced the dock without losing the desktop, then replaced
the terminated desktop child without losing the dock. A second termination
restored the visible supervisor wallpaper. The guest's test shell command
also retried its own serial logger on child exit. The original logger kept
the port. This run did not exercise Windows sign-in policy for the release.

In desk18bc an orderly return left no registered shell and restored both
daily markers with no pending marker. The test harness reported failure
because it could not read the launcher exit code. The desk18bf repeat
held a process handle before requesting shutdown. It confirmed exit 0,
no shell owner, both daily markers restored and no native-running marker.
Multi-monitor behavior still requires a physical desktop check.

The desk18be VM stalled during a warm reboot with QEMU reporting CPU
state errors. After stopping the unresponsive VM and checking the disk,
a cold boot of the same guest completed a real policy-selected sign-in.
The three release files matched the staging manifest. The desktop owner
was PID 3604, the supervisor 3340 and the dock 448. The sign-in receipt
confirmed native-running and no Explorer process. The captured desktop
showed the two-color wallpaper, icons and dock. The guest then shut down
normally. This was a single-display Enterprise LTSC guest.
Keep Ctrl + right-click available as an independent route to Lotus recovery.
Do not forward arbitrary private messages between processes or store a
parallel desktop layout.

## Historical decision for Windows 11 25H2, build 26200.8875

1. **Keep the trial limited. The original six-class run is recorded below. Slot 21 was subsequently verified for synthetic clipboard delivery in the VM and added to the one-sign-in trial.** It restored monitor discovery for capture and enabled acrylic. Before making it the daily path, repeat cold sign-in, display changes, sleep, dock restart and return to Explorer. Keep the smaller material helper as fallback.
2. **Prioritize a usable snip.** The Microsoft rectangle selector appeared across all three displays and snips saved. Paste failed in a separate user test. Investigate image transfer independently of capture, clipboard history and toasts.
3. **Superseded tiling decision.** Native Snap was off. An isolated subscription succeeded, but the view manager hit a missing dependency. The early default controller had failed at sign-in. See [standalone modes](#standalone-modes) for the later embedded path.
4. **Test one missing action at a time.** Next candidates are notification delivery, input switching or accessibility UI where a real workflow fails. Defer virtual desktops until the dock can filter windows by workspace. Skip duplicate taskbar, launcher, switcher, edge and shortcut owners.

This is a snapshot of the sign-in beginning **16 December 2026 at 00:54:53 UK time**, with isolated diagnostics through 01:08:54. It covers the built-in x64 immersive controller tables, Lotus replacements and adjacent services relevant to this session. It cannot enumerate every Windows extension, dynamically loaded client or policy override.

## What ran on 16 December

| Mode | Component ownership | User-visible result and limits |
| --- | --- | --- |
| Lotus alongside Explorer | Explorer owns the Windows desktop. Lotus does not run this controller or the standalone helper. | Windows supplies normal shell features. Its exact filtered component set was not traced. |
| Regular supervised Lotus sign-in | Lotus owns the desktop and dock. If policy is missing and the desktop is clear, the supervisor starts an isolated helper with **1 and 119**. | The pair enabled acrylic in an earlier session. It has a private service map, no monitor provider and no immersive startup announcement. |
| One-use native trial | After dock readiness, the supervisor starts the Microsoft controller with **1, 3, 17, 11, 32, 119** in that order. **2** is private inside 3. Both per-display counts are zero. | Six creation successes, three published monitors, provider created, Start succeeded. External count matched Win32 at 3 and capture items succeeded 3/3. Policy went from NoData to Enabled and stayed enabled at 30 seconds. |
| Rehearsal or isolated probe | A rehearsal skips sign-in startup and automatic material hosting. Disposable probes supply their own component sets. | A successful probe can establish service wiring without showing any UI. Later monitor messages from probe processes do not expand the sign-in list. |
| Earlier default controller | Startup failed with an Unknown Hard Error and Winlogon restarted the shell. | No reliable per-entry success list. A separate failure during app-manager initialization and an undated access-denied record cannot identify the original fault conclusively. |

This six-entry trial was consumed once. A later ordinary login did not inherit it. If the trial thread finishes, the supervisor can fall back to the helper when policy is missing and no competing desktop is detected. The controller lives with the supervisor across dock restarts. Even a limited controller announces immersive startup, so clients may expect unavailable services.

### Windows and Lotus outside the controller on 16 December

| Surface | Observed owner or scope | Benefit and remaining gap |
| --- | --- | --- |
| Desktop, wallpaper, recovery | Lotus supervisor registers the desktop, paints a fallback image and monitors the dock. Windows supplies the desktop folder menu. | Wallpaper and recovery actions without an Explorer desktop. No Explorer desktop icon view or proof of blurred wallpaper textures. |
| Dock, work area, minimize targets | Lotus reserves space at sign-in and supplies primary-dock animation targets. DWM was running. | Maximized windows can clear the dock. Secondary animation targets remain incomplete. |
| Tray and alerts | Lotus owns a hidden Shell_TrayWnd receiver and icon popup. WpnUserService was running. | App icon callbacks and context menus work for tested clients. Push infrastructure does not establish visible toasts, notification history or balloon support. |
| Window interaction | Lotus provides switching, Show Desktop, keyboard placement and mouse edge previews. | Basic placement works. No native hover picker, Snap Assist or group restore verified. Physical shortcut coverage remains incomplete. |
| Files, search and startup | Lotus launches folder windows through Windows, searches and queues eligible startup entries once. | Opening a folder need not restore the Explorer desktop. Queuing does not prove every app started. See [startup coverage](research/explorer-logon.md#paired-cold-boots-19-december-2026) for tested policy and current-user RunOnce cases. |
| Shell and app hosts | ShellHost, sihost and RuntimeBroker were present. Explorer, ShellExperienceHost, StartMenuExperienceHost, SearchHost and TextInputHost were absent at the process sample. | Infrastructure remains available. Hosts can start on demand. Process presence alone cannot verify a specific surface. |
| Packages and activation | AppXSvc, StateRepository and ClipSVC were running. | Package deployment, app state and Store licensing remain Windows responsibilities. ClipSVC is the Client License Service, unrelated to clipboard history. A running service does not validate a protocol launch. |
| Capture | CaptureService was running. Lotus requests `ms-screenclip:capture?mode=default&clippingMode=Rectangle` via the registered handler. | The user confirmed the Microsoft selector. The external probe creates capture items and checks dimensions without reading pixels. Neither check proves a usable paste. |

### Clipboard boundary

The **Clipboard User Service** (`cbdhsvc`) was running. Microsoft describes [per-user services](https://learn.microsoft.com/en-us/windows/application-management/per-user-services-in-windows) for clipboard history and sync, screen capture and push notifications separately. The PC shell symbols include `TouchKeyboardExperienceManager::ShowClipboardView` and `UpdateClipboardHistoryAvailability` (94). The early limited controller omitted this UI. No identified table entry is a standalone basic clipboard service. Win+V availability and sync remain unverified.

The separate sign-in investigation reported saved images, enumerated **CF_DIB** and **CF_DIBV5**, absent **CF_BITMAP**, and false WPF and WinForms `ContainsImage` results. This inventory did not access the clipboard. Windows documents [on-demand bitmap conversion](https://learn.microsoft.com/en-us/windows/win32/dataxchg/clipboard-formats) from DIB formats. Enumeration alone cannot establish successful rendering or explain the failure. Distinguish producer data, conversion and destination acceptance before attributing this to a missing shell class.

## Early dependency evidence

- **Capture.** The monitor wrapper publishes hooks to a private registry, supplies classic desktop mode and listener lifetimes, then publishes Microsoft monitor objects to the controller. It never subscribes hooks to Classic Window Manager. Edge UI and projection queries can return E_NOTIMPL on this build. The wrapper checks a nonzero count when native completion returns E_NOTIMPL. Three monitors therefore require no per-display UI list here.
- **Material.** Acrylic subscribes to window messages and observes composition, power and transparency changes. Enabled is a policy reading. Earlier visual testing required an explicit acrylic accent on the dock. It does not prove every window blurs.
- **Snap.** The component requests monitors, multitasking view, raw input, messages and hooks. In the isolated owner probe at 01:08:54 the monitor group completed, 137, 0 and 115 subscribed and completed, 44 subscribed but completion returned E_NOTIMPL, and 6 failed subscription with E_NOINTERFACE (0x80004002). The probe reported a dependency on 4 and shut down. Publishing 5, 10, 45, 80 and a separate hook instance did not prove their subscriptions. Earlier creation of 4 ended a probe with 0x80270233 and subscription of 80 ended another with 0xc0000409. Those failures apply to the isolated setup. The later embedded host uses a different initialization path.
- **Audio.** The native flyout requests shell hooks, virtual desktop notifications and multitasking visibility. The private monitor hook and acrylic pair cannot supply this chain. Preserve Lotus controls while that dependency remains unresolved.

## Reading the historical inventory

**148 global slots** include 145 identified classes and three unresolved IDs (12, 69, 139). **11 per-display slots** in two groups have ten distinct IDs because Layout Manager appears twice. Z and N denote the zero and nonzero argument branches, respectively. No primary/secondary interpretation is assumed. Slots are zero-based within each table. They are candidates subject to filters, not an Explorer runtime trace.

| State | Meaning in this snapshot |
| --- | --- |
| Live | Selected and created in the successful sign-in trial. Individual effects are qualified below. |
| Private | Dependency published inside the monitor wrapper only. |
| Probe | Published in isolation. Subscription results, where known, are given above. |
| Subscribed | Snap accepted isolated subscription. UI and input remain untested. |
| Failed | A disposable process terminated during this class’s creation or subscription. |
| Hold | Excluded from the trial. No working Lotus integration established. Evaluate only for a specific need. |
| Skip | Intentionally leave out because of ownership overlap or irrelevant scope. |
| Unknown | Class identity unresolved. Leave disabled. |

Only **Live** and **Private** describe active trial objects. The conditional pair describes wallpaper mode. **VM trial** marks later evidence for the seventh limited service. Names come from registrations or symbols. For untested classes the last column describes the likely role and potential benefit inferred from the name, not a verified contract. Each class ID is included to allow comparison after servicing.

### Session infrastructure and display services

| Slot | Component and CLSID | State | Role, benefit or limitation |
| --- | --- | --- | --- |
| 1 | Immersive Window Message Service <br>`0363215c-3b87-4c3d-8300-ff3fd3e02b91` | Live | Receives system messages so policy consumers can react to composition and power changes. |
| 2 | Immersive Shell Hook Service <br>`f94cdf40-02d6-4e79-89f7-b5357f3b1a39` | Private | Supplies the monitor manager’s hook lookup. Global window events for Snap remain unavailable through this instance. |
| 3 | Immersive Monitor Manager <br>`205447d9-4af1-4f97-a773-e10ff2e44ead` | Live | Publishes monitor objects so the picker can target each of three screens. |
| 11 | WindowingEnvironmentManager <br>`8f70ded9-9e4e-4cd1-8547-c83666d055e3` | Live | Provides windowing environment context for display-aware clients. No separate UI test. |
| 17 | Immersive Settings Cache <br>`a919ea73-490e-4d5c-9ba7-97cbc73119fe` | Live | Caches shell settings for consistent policy lookups. Refresh after settings changes remains untested. |
| 32 | Immersive Monitor Notification Service Proxy <br>`a894ca92-2e31-4af2-bc7e-41079a8e5be9` | Live | Relays monitor changes to clients. Hot-plug and resume still need testing. |
| 119 | AcrylicPolicyManager <br>`85d88658-cfdb-4f51-ad06-4dac60cb5afb` | Live | Evaluates transparency policy for app and dock blur. The dock also needs its explicit accent. |
| 0 | PrivilegedOperationsService <br>`e7a8f97b-ca27-413b-851b-af50345ecc63` | Probe | Brokers operations restricted to the desktop owner. Needed in the Snap probe, denied in a separate helper. |
| 7 | WindowEventDispatcher <br>`6230c68e-f9ae-40d7-93b8-dd4a8e9ad2bb` | Hold | Dispatches window events to shell consumers. Could duplicate Lotus window tracking. |
| 8 | UwpWindowEventDispatcher <br>`9e2ad4fa-d9d8-40ee-9e07-60e08d76c49f` | Hold | Alternative UWP event dispatcher for packaged windows. Opposite gate to 7. |
| 9 | CShellExperienceDispatcher <br>`be47f3f2-56c0-40dd-a5ad-ba88325ea0ce` | Hold | Routes shell experience events so UI hosts can react to requests. |
| 14 | AssignedAccessControllerProxy <br>`1dec43b5-da90-42ad-8c2a-904640ed2091` | Skip | Relays assigned-access policy for managed kiosks. No kiosk requirement here. |
| 15 | CustomShellManager <br>`e4f1b173-acb1-4170-959d-33030db41e92` | Hold | Coordinates custom shell behavior. No evidence it is needed to select Lotus at sign-in. |
| 19 | ImmersiveShellStressTool <br>`fc97f3a6-096f-4649-84e5-df22a101258c` | Skip | Exercises the shell under stress. No desktop feature benefit. |
| 21 | ImmersiveShellBrokerHost <br>`4075b76f-fcdc-43b6-b0b9-5a005b38b335` | VM trial | Restored delayed WinRT image delivery in the [paired guest trials](native-clipboard.md). The user confirmed a real paste on the trial shell. Repeat on the embedded host. |
| 24 | Immersive Shell Notifier <br>`0f7650ee-9afa-47b4-9be7-f74d9d3c41d7` | Hold | Sends shell notifications to listeners. Does not establish toast delivery. |
| 29 | Immersive Session Idle Detector <br>`4bb24bc2-abfd-433d-935f-5950b42a4b3f` | Hold | Detects inactivity for idle-sensitive features. No observed idle defect. |
| 43 | Projection Manager <br>`3a66787a-8b15-4321-a09d-6e862d2dd2d4` | Hold | Coordinates display projection for presentation or external screens. Optional for the current monitor path. |
| 83 | ShellExperienceManagerFactory <br>`2e8fcb18-a0ee-41ad-8ef8-77fb3a370ca5` | Hold | Creates experience managers for shell UI. Broad activation surface for a single missing flyout. |
| 143 | ThemeCoordinator <br>`eee7ee4e-1e69-41b1-bdd5-a2fa3af1279f` | Hold | Coordinates appearance changes so surfaces can follow a theme. Test theme changes first. |

### Window placement, switching and desktop organization

| Slot | Component and CLSID | State | Role, benefit or limitation |
| --- | --- | --- | --- |
| 5 | Raw Input Provider <br>`43a1bb0e-2ce9-405c-8799-12e7d7550d3f` | Probe | Feeds raw device input to native interactions. Avoid parallel handling of the same drag. |
| 6 | Application View Manager <br>`fddb1402-6a7d-4044-b85b-3ac449824be8` | Probe | Tracks application views so the shell can select and arrange windows. |
| 10 | Window Management Events <br>`0cd069cf-ac9b-41f4-9571-3a95a62c36a1` | Probe | Exposes window-management events to placement and switching clients. |
| 34 | EdgeUI Device Manager <br>`e388f56a-d03b-4a08-adc3-e44ca937ad91` | Skip | Manages edge UI devices. Edge gestures may compete with Lotus reveal and tiling. |
| 38 | Switch Controller <br>`9c33c4ab-bc91-4a79-bf47-7c90cebc3aa3` | Skip | Controls window switching. Lotus supplies its own switcher. |
| 39 | Global Rude Window Manager <br>`8e871b70-0f3d-4605-8919-89a7acba199c` | Hold | Tracks fullscreen or covering windows globally so shell surfaces can stay out of the way. |
| 44 | Snap Component <br>`19227dc0-fc88-4aaa-8c2d-a0db913aa2ff` | Subscribed | Implements native snapping. Potential layout picker and second-window suggestions require a working host. |
| 45 | Tablet Mode Controller <br>`5c9ea9aa-5541-49c5-97c4-781b1e720f5c` | Probe | Provides tablet-mode state for placement decisions. Retain only as a verified dependency. |
| 46 | App Transition Manager <br>`aca965c4-d406-4531-b6d9-c099d5d8edea` | Hold | Manages app transitions for smoother switches. Check for overlap with Lotus animations. |
| 56 | Switch Thumbnail Device Manager <br>`f0db4512-0e25-4a1f-a88b-8ff40351bfcd` | Skip | Supplies switcher thumbnails. No native switcher is selected. |
| 66 | Window Size Converter <br>`fa996453-47cf-4e5a-8df6-67f93a046ebb` | Hold | Converts window sizes between coordinate contexts for correct sizing across displays. |
| 67 | Shell Positioner Manager <br>`99acf7f6-ef55-4ef9-8e27-3b784a6b4639` | Hold | Coordinates positioners for different window modes. Could override Lotus placement. |
| 68 | Desktop Positioner <br>`9c15e692-86da-4ab8-8b5e-6ac79deb6f20` | Skip | Positions ordinary desktop windows. Keep a single owner of moves and restores. |
| 70 | SurfaceHub Positioner <br>`a8616fb9-1d84-4f32-b46b-5d7b80214b8a` | Skip | Positions apps on Surface Hub hardware. |
| 71 | HolographicPositioner <br>`395671b6-129e-4e7a-a2d8-204cd8e72d6a` | Skip | Positions holographic views for mixed-reality displays. |
| 72 | KioskPositioner <br>`b594bf2f-ae03-4d2b-a789-bd06b589aa84` | Skip | Constrains windows to kiosk layouts on managed devices. |
| 73 | Gaming Posture Positioner <br>`788bb45f-69b9-4583-89e5-ebe6df8edb5b` | Skip | Places windows in gaming posture. No dedicated handheld mode requested. |
| 74 | VoiceAssistant Positioner <br>`b01106ad-25a5-4e11-a68a-bb880287df53` | Skip | Positions voice assistant UI when that experience is present. |
| 75 | Full Screen Manager <br>`19198abd-d4b9-4e14-b156-725f85205f0f` | Hold | Coordinates fullscreen windows so games can occupy the display. Test dock hiding first. |
| 76 | Compact Overlay Manager <br>`0c657d21-ce8e-4d86-aeeb-63ffbc70846d` | Hold | Manages compact overlay mode for floating video or other small views. |
| 77 | Compact Overlay Positioner <br>`7b134486-8b58-4802-a6ae-1a5e708dbcc6` | Hold | Places compact overlays so they remain on screen. |
| 78 | Chrome Controls <br>`d8a04f01-4570-45cc-bffa-37c79cf7208c` | Hold | Coordinates window frame controls. No evidence this alone supplies Snap hover UI. |
| 79 | Virtual Desktops <br>`186cda7f-de22-4b95-99b7-49efba0a08f4` | Hold | Manages virtual workspaces for separating tasks. Requires corresponding dock filtering. |
| 80 | Multitasking View <br>`4d56df98-e082-4bf4-9a09-df655d8427b6` | Failed | Provides multitasking views and visibility state. Subscription terminated a probe. |
| 86 | Override Scaling <br>`ec05b81f-ec57-47c9-a6ce-eebc9b35861b` | Hold | Overrides scaling for compatibility where applications size incorrectly. |
| 103 | Transition Coordinator <br>`0794b86d-0158-4ec1-8d52-e4025dce746a` | Hold | Coordinates mode transitions so windows move between layouts coherently. |
| 104 | Joint Resize <br>`242a95a9-8d6c-4974-a5da-d9b6c9e619b8` | Hold | Resizes adjacent windows together so a split stays filled. Needs compatible grouping. |
| 113 | VirtualDesktopDataSourceComponent <br>`58c061d5-8c8f-4439-b50a-bb5f7356e621` | Hold | Exposes virtual desktop data for workspace-aware clients. Evaluate with 79. |
| 115 | ViewPresentationMediator <br>`188890a9-efc6-4b11-8e76-d8579f739e86` | Probe | Mediates presentation of app views for native placement and switching. |
| 116 | EmulatedFullScreenManager <br>`ef30ffee-87d2-414c-985d-473ca38d707e` | Hold | Handles fullscreen-like windows for apps that emulate exclusive presentation. |
| 135 | GamingPostureController <br>`946dcf6a-f83a-4b31-8227-a37e42ca8574` | Skip | Selects gaming posture for supported devices. Distinct from ordinary fullscreen detection. |
| 137 | TabletModePositionerManager <br>`c5d947c2-55c7-496c-9eaa-878702941b7e` | Probe | Coordinates tablet positioners in the Snap dependency set. No tablet UX verified. |
| 140 | WindowTabHost <br>`d274437f-cb24-4d9d-9dfc-e17ac3902a47` | Hold | Exposes app tabs to window-management UI so individual tabs could be selected. |
| 141 | TaskGroupsComponent <br>`716be2a0-d1cd-4fdb-9528-785c2866c6a5` | Hold | Maintains task groups for related windows. Native group restore remains unverified. |

### Application lifetime, activation and compatibility

| Slot | Component and CLSID | State | Role, benefit or limitation |
| --- | --- | --- | --- |
| 4 | Immersive Application Manager <br>`50fdbb99-5c92-495e-9e81-e2c2f48cddae` | Failed | Coordinates immersive app lifecycle and window management. Creation terminated a disposable process. |
| 13 | Process Lifetime Manager <br>`374ee8e8-dea6-4db7-b14a-b43ee3e8948e` | Hold | Manages process lifetimes for background and resumed apps. Avoid changing suspension behavior speculatively. |
| 31 | Immersive App Crusher <br>`405ec9ab-0c64-4b9f-b726-3a858a9e2bd6` | Skip | Handles forced closure of immersive apps. Risk of ending user work. |
| 33 | Activation Error Popup Factory <br>`e7de514c-bbbc-41d4-8838-4bb0fe21229a` | Hold | Builds activation error dialogs so failed launches have visible feedback. |
| 35 | SplashScreen IconicBitmap <br>`7c48d08b-0da5-4ba4-9c6e-4bb65deb2005` | Hold | Supplies splash imagery for iconic previews while an app starts. |
| 36 | HostedApplicationExperienceManager <br>`d29f1d89-3cd1-4b52-bb5d-7c59b122dbb4` | Hold | Coordinates hosted application experiences so hosted views can be presented. |
| 40 | Synchronous IAM Event Handler (global) <br>`4e3c6645-b839-4a06-a27b-0190f9e6a0af` | Hold | Handles synchronous application-manager events. Requires a healthy lifecycle path. |
| 42 | ImmersiveSplashScreen <br>`c985df59-a91b-446b-93c3-fb2705d529bc` | Hold | Shows a launch splash while a packaged app becomes ready. |
| 57 | Application PreLaunch Notifications <br>`ad7572ad-86a5-4211-bc54-a438e550a740` | Hold | Reports prelaunch activity so consumers can distinguish warming from visible startup. |
| 58 | Application Data Persistence <br>`727af81a-cacf-4e37-9df7-a22ed974f298` | Hold | Persists application state for later reuse. Exact saved fields unverified. |
| 59 | Applicability Cache Monitor <br>`72d633ff-401e-4ab4-bf80-143e4e907407` | Hold | Watches applicability data so cached eligibility decisions can be refreshed. |
| 60 | Application Targeting Tracker <br>`c5b454cd-3ca1-4b3a-a1d0-2cb5cd6bd985` | Hold | Tracks app targets for routing to the intended application. |
| 61 | ActivationHints <br>`0dc1ab8b-a52d-4ba8-bd76-e2819386fb2f` | Hold | Supplies activation hints to guide how an app opens. No protocol fix established. |
| 63 | Microsoft Support App Window Manager <br>`f54309bb-0afa-4be0-b6d9-810f01f4dee6` | Skip | Manages Microsoft support app windows for support sessions. |
| 85 | Compatibility Policy Manager <br>`def065bd-a9fa-402b-8775-ab48d88775db` | Hold | Applies compatibility decisions for apps that need special shell behavior. |
| 100 | ShellTargetingTracker <br>`39472c07-79c6-4924-96e6-41f699cbad9c` | Hold | Tracks shell targets for routing requests to the intended surface. |
| 108 | StoreFront Helper <br>`cc2eb4a6-2558-43e2-860a-552196f58157` | Hold | Assists Store-related flows. Verify a failing Store action before adding. |
| 114 | RemoteLauncherForegroundHandler <br>`136bfd13-0c9e-49b3-8c4e-74a235afea37` | Hold | Handles foreground requests from remote launches so the intended window can surface. |
| 120 | AppBackupListener <br>`2eea1178-e9d9-45a1-8d5c-aff70a8187f8` | Hold | Listens for app backup events to support restoring application state. |
| 121 | FamilyAppUsageManager <br>`5a1826af-f5a9-4495-88cd-a04a6cf07b2d` | Skip | Tracks application usage for family features. Leave account controls to Windows. |

### Launcher, taskbar, search and navigation

| Slot | Component and CLSID | State | Role, benefit or limitation |
| --- | --- | --- | --- |
| 16 | Immersive Hotkey Notification <br>`00722f5f-cb8f-44d3-ac27-cc37f76cfe92` | Skip | Routes shell shortcuts. Could double-handle Lotus key bindings. |
| 18 | Immersive Launcher <br>`44a50f5f-78e2-4d17-930c-68bb9f69ec9e` | Skip | Provides the immersive launcher. Lotus already owns application search and launch. |
| 22 | ImmersiveLightDismissProvider <br>`600f8139-d614-4700-bf13-b0ccf9818c73` | Hold | Dismisses transient shell UI when focus moves away. Check interaction with Lotus popups. |
| 30 | Settings Flow <br>`3c4059b0-fb29-4eba-9947-289e0d824e64` | Hold | Coordinates settings flows so users can reach a requested preference. |
| 37 | Connected Search Shell Service <br>`3dbfef35-6f15-4453-bc19-d7ad5cc04756` | Skip | Connects search services to shell UI. Lotus supplies its search surface. |
| 41 | SearchSuggestionsService <br>`8eb9ba6e-ceed-4d06-b7f6-ea6047221299` | Skip | Supplies suggested search results for a native search experience. |
| 62 | Pin to Start immersive service <br>`499e58ea-40c6-4601-9730-a046d0451f98` | Skip | Pins apps to Windows Start. Would not populate Lotus pins. |
| 84 | Shell Feedback Service <br>`4f37e3a9-1d2b-42ab-a5b0-31fc05627def` | Hold | Handles shell feedback. Exact presentation and trigger remain unverified. |
| 97 | SoftLandingManager <br>`4020d514-e884-42e9-91dc-e1f09004d3f0` | Skip | Presents onboarding tips. No missing core desktop action. |
| 98 | PeoplePaneViewManager <br>`3a57cb65-1857-4239-b130-fa0f8f06522a` | Skip | Manages the People pane for contact shortcuts. |
| 101 | Shell Drop Target <br>`4bf684f8-3d29-4403-810d-494e72c4291b` | Hold | Accepts shell drops for drag-and-drop actions. Test a specific destination first. |
| 102 | BackComponentServiceProvider <br>`1992be97-5290-45a1-897c-4e69431a1803` | Skip | Supplies Back navigation for shell views. Avoid intercepting app navigation. |
| 110 | TaskFlowImmersiveShellBroker <br>`b6b199fb-078b-46f6-8af9-d067567e9376` | Hold | Brokers task-flow requests across shell clients. No specific missing workflow verified. |
| 117 | CortanaStoreAppExperienceManager <br>`c2d67532-d0fa-4022-89f7-8c1df8a0c412` | Skip | Hosts the Cortana Store app experience. No requirement for this assistant. |
| 122 | Dashboard Manager <br>`4b0e9bfe-e74c-44ac-bf2f-fa65ee303b64` | Skip | Manages dashboard UI for quick information. No Windows dashboard button in Lotus. |
| 123 | MeetAndChatManager <br>`247824cf-9066-4314-b89b-f9edfc8d9358` | Skip | Coordinates Meet and Chat entry points for quick communication. |
| 128 | PinManager <br>`a5c8d635-b4ed-452b-8109-9501781096d1` | Skip | Manages shell pinning. Lotus stores its own dock choices. |
| 129 | CopilotHotkeyManager <br>`3e836d29-9a10-4af3-a00b-2d524afd6265` | Skip | Routes the Copilot shortcut. Avoid duplicate accelerator handling. |
| 131 | SearchServicesProvider <br>`9440861a-25ca-4bc2-833e-866a6191d110` | Skip | Supplies Windows search services to shell clients. No dependency established for Lotus search. |
| 132 | Notes Manager <br>`e2decfdb-ba0a-46f9-9452-8218c1a9ae45` | Hold | Manages notes integration for quick note access. |
| 138 | DragDropSimulatorComponent class <br>`9b1d2710-8aee-4b64-b5db-0f1086a63877` | Hold | Simulates drag-and-drop interactions where an input path needs them. No verified need. |
| 147 | DashboardTaskbarButtonSettingsManager <br>`2a2637f2-f5c1-495a-b26e-41cf92cf03f1` | Skip | Manages dashboard taskbar button preferences. There is no Explorer taskbar to configure. |

### Notifications, audio, capture and sharing

| Slot | Component and CLSID | State | Role, benefit or limitation |
| --- | --- | --- | --- |
| 25 | Audio Flyout Controller <br>`a1ebdbd0-e4ba-4db3-8df6-c91534061ef4` | Hold | Presents native audio controls. The earlier isolated multitasking path failed. Later guest volume clicks opened Quick Settings without establishing which component presented it. |
| 26 | Playback Manager <br>`e19ff627-4c38-406d-9b4a-7973e0f539ba` | Hold | Coordinates playback for media consumers. Verify missing transport controls independently. |
| 27 | Notification Manager <br>`1add3454-9cd8-449b-8777-341dac8a3b0a` | Hold | Manages shell notifications for user alerts. Separate from tray icon callbacks. |
| 28 | Running Share Manager <br>`7db875bd-1b88-4c5f-9e4c-ed23eaff24e1` | Hold | Tracks active sharing so an in-progress share can be coordinated. |
| 53 | PlayToReceiver Manager <br>`631e88e6-45c5-40dc-b2d4-28b732e45f96` | Hold | Manages receiving cast media so this PC can act as a playback target. |
| 54 | Quiet Hours Manager Shell Service <br>`ca80be9f-02db-4b14-9b52-a72d27b5fbf5` | Hold | Coordinates quiet-hours settings for suppressing interruptions. |
| 55 | Broadcast DVR Component <br>`817f98c4-c9d9-4b8f-b8d0-413c8e5dbbb7` | Hold | Integrates broadcast and game recording. Unnecessary for still snips. |
| 64 | Share Platform Core <br>`e317d729-81b0-4257-926b-b8de5f3b0288` | Hold | Supplies sharing infrastructure for sending content to another app. |
| 65 | Share Platform Host <br>`586d1936-bc46-4f9c-bf65-77c95ad9d9ad` | Hold | Hosts the share experience so a user can choose a destination. |
| 87 | ScreenShooter <br>`92e86c6f-d59a-4c1e-b3db-177ea0b5394a` | Hold | Shell screenshot component. Rectangle selection already works without selecting this class. |
| 89 | EDP Notification Host <br>`f42f750a-64a8-4190-951d-c6f7ef4e4ba1` | Skip | Hosts enterprise data protection notices explaining restricted actions on managed devices. |
| 107 | Desktop Blue Light Reduction Manager <br>`bf3408bb-e44d-43ce-9267-03e2bd9ea52d` | Hold | Coordinates desktop blue-light reduction for warmer evening colors. Check Night light separately. |
| 118 | Quiet Hours (Focus Assist) Shell Service <br>`157d9a5f-5139-4ad7-ac07-6e8b996fe99f` | Hold | Integrates Focus Assist with shell notification suppression. |
| 127 | FocusSessionComponent <br>`7cefd1e5-502a-428c-a8c2-6d31dae7008f` | Hold | Coordinates focus sessions for timed work with fewer distractions. |
| 134 | GamingOverlayExperienceManager <br>`7ab267ea-2def-418f-9751-37f9c3fff9cd` | Skip | Manages gaming overlay UI. Avoid competing overlays during fullscreen play. |
| 144 | NPSMDesktopShellComponent <br>`1a9a3900-6bc7-497f-86fe-36f6d2814c24` | Hold | Connects desktop shell to media session management for playback controls. Exact UI untested. |

### Input, accessibility and modal UI

| Slot | Component and CLSID | State | Role, benefit or limitation |
| --- | --- | --- | --- |
| 20 | Accessibility Dock <br>`b11cd547-573e-4d53-8719-d55634e3f458` | Hold | Provides docking for accessibility surfaces. Check work-area interaction with the dock. |
| 23 | Input Host Layout <br>`4ff787e6-9a86-4ba3-bed9-8019a2b4be1c` | Hold | Arranges input host UI so text entry surfaces fit the display. |
| 82 | CKeyboardOcclusionMitigation <br>`b50649d6-d2fb-462f-97f0-60b664a47703` | Hold | Mitigates keyboard occlusion so the active field stays visible. |
| 88 | PenSignalManager <br>`1d78abf5-19b5-4290-a7e3-620748b8307e` | Hold | Receives pen signals to trigger supported stylus actions. |
| 90 | Touchpad Gesture Provider <br>`3e6147c9-902b-48ba-b1b8-5b1ffd874fb2` | Hold | Supplies touchpad gestures for navigation. Check for duplicate switch actions. |
| 94 | TouchKeyboardExperienceManager <br>`f580a09b-ea6e-4d83-9a03-add6cb756ab3` | Hold | Hosts touch keyboard experiences including clipboard history. Direct activation remains disabled in Lotus. No proof of basic paste responsibility. |
| 95 | AccessibilityExperienceManager <br>`d69df9c0-ded9-4290-958f-93e82ea6a146` | Hold | Coordinates accessibility experiences for assistive UI. Verify required shortcuts independently. |
| 96 | ModalWindowExperienceManager <br>`3279762a-c6c8-4274-a2fb-fd390daeb7e7` | Hold | Coordinates modal windows so prompts can retain attention and focus. |
| 99 | DialogManager <br>`ae6c819b-3a9b-4261-b4e5-14285ec46705` | Hold | Manages shell dialogs so users can respond to prompts. |
| 106 | Pen Workspace Discover Broker Factory <br>`04af2416-5f4c-4feb-a9a8-bbf9893a4e6b` | Skip | Brokers pen workspace discovery for stylus users. |
| 111 | Ink Workspace hosted Apps Manager <br>`06946266-393a-456e-92bc-91dddbf6893c` | Skip | Hosts apps in the ink workspace for pen workflows. |
| 112 | TouchpadActionsComponent <br>`29b82ee3-fee0-4b58-b489-4ed66cdb7774` | Hold | Maps touchpad input to shell actions such as switching tasks. |
| 124 | InputSwitcherManager <br>`2e836d29-9a10-4af3-a00b-2d524afd6265` | Hold | Manages input switching for changing keyboard languages or layouts. |
| 125 | ImeContextMenuManager <br>`24e3dedc-5e43-4441-86a9-8e008a4fc7d1` | Hold | Provides IME context menus for composition settings and input options. |
| 126 | PenMenuSystemTrayManager <br>`d66cad63-a993-48b7-bc69-1c5bccb86f36` | Skip | Supplies the pen menu tray entry. Would need a compatible notification-area host. |
| 133 | SttExperienceManager <br>`960d0147-eeda-499f-8fc6-8254234e23ce` | Hold | Manages speech-to-text UI for dictation. No end-to-end voice input check. |
| 142 | Touch Gesture Component <br>`2a40e1f0-4d5f-4169-a4df-fa1cf553ced2` | Hold | Handles touch gestures for direct navigation on touchscreens. |

### Lock, setup, enterprise and remote sessions

| Slot | Component and CLSID | State | Role, benefit or limitation |
| --- | --- | --- | --- |
| 47 | LockScreen Call Broker Factory <br>`a896fd50-87be-449a-9149-d10ba1faaee2` | Skip | Brokers call experiences at the lock screen. Leave secure experiences to Windows. |
| 48 | LockScreenViewManager <br>`76dae2c2-5444-469f-9b1f-a853a5d565e2` | Skip | Manages lock-screen views for a locked session. |
| 49 | AboveLockViewManager <br>`fe2bea70-520d-470e-a69f-f75f245a7581` | Skip | Coordinates views permitted above the lock screen. |
| 50 | LockScreenAppPositioner <br>`27f86e83-f66e-455b-be1f-1ed899c48a2b` | Skip | Positions apps shown while locked. |
| 51 | LockAppHostManager <br>`15dbe5ad-317f-4271-a72f-d73d34b26559` | Skip | Manages the lock app host for lock-screen presentation. |
| 52 | LockScreenDirectorServiceProvider <br>`caa1b979-07a6-439c-a38c-2be2b99c3b4a` | Skip | Provides services for directing the lock-screen experience. |
| 81 | RDXHost <br>`8a89cb2c-1ed0-4709-a39c-fc34115dd660` | Skip | Hosts retail demo experiences for display machines. |
| 91 | OOBEExperienceManager <br>`8aeff2c9-c97f-47b6-b27c-bd5969fe94d0` | Skip | Manages initial device setup screens. |
| 92 | OOBEContinuationExperienceManager <br>`86fe515e-706f-4316-ae31-f106e3f38fbd` | Skip | Continues setup after interruption or a later sign-in. |
| 93 | CredentialResetExperienceManager <br>`4a698512-80cc-4b0e-8ae6-f394ef39f9d0` | Skip | Coordinates credential reset UI for account recovery. |
| 105 | Enterprise Chrome <br>`418dfbfa-4de8-41c0-a272-727307252dbd` | Skip | Supplies enterprise-specific window chrome for managed experiences. |
| 109 | RemoteApp Broker Factory <br>`bb002029-dc5f-45fc-a8d9-a6be23a748ab` | Skip | Brokers RemoteApp integration so remote windows can appear locally. |
| 130 | RdpShellExtensionHost <br>`97203e53-3e7a-5424-c1b4-a4978b7e6ade` | Skip | Hosts shell extensions for Remote Desktop sessions. |
| 136 | Retail Demo Experience Manager <br>`a5890610-900c-4115-baff-767e05e10f1f` | Skip | Manages retail demonstration mode for showroom devices. |
| 145 | CloudPCComponent <br>`7e72904e-3243-439d-919c-c6d5ca5d49e7` | Skip | Integrates Cloud PC experiences for remote workspace access. |
| 146 | DiscoverabilityManager <br>`b2f053b6-daf6-403a-882b-e0fa5a93d3d6` | Hold | Manages wireless app discoverability for finding available targets. |

### Unresolved global entries

| Slot | Component and CLSID | State | Role, benefit or limitation |
| --- | --- | --- | --- |
| 12 | Unresolved <br>`15e4b498-dcd4-474b-a2c5-4f6eeccb1d6d` | Unknown | No verified identity or benefit. Descriptor flag 0x01. |
| 69 | Unresolved <br>`d4833e76-ec83-4e0c-af91-06a5bc5adaa5` | Unknown | Gated by IsAILPositionerEnabled. This suggests placement relevance but does not identify the class. |
| 139 | Unresolved <br>`8455b3c1-59c5-4dbb-a80b-be6aaa7a67e1` | Unknown | No verified identity or benefit. Descriptor flag 0x01. |

### Per-display group Z — zero argument

| Slot | Component and CLSID | State | Role, benefit or limitation |
| --- | --- | --- | --- |
| Z0 | Layout Manager <br>`7e08e268-cd23-4e97-b433-ab31d5bfb6ae` | Hold | Manages local layout for views on this display. Could alter Lotus placements. |
| Z1 | Immersive Backstack Manager <br>`70a92fa3-7fd8-4808-9a05-6b2fd19aa5b3` | Hold | Maintains navigation history so an immersive view can go back. |

### Per-display group N — nonzero argument

| Slot | Component and CLSID | State | Role, benefit or limitation |
| --- | --- | --- | --- |
| N0 | Layout Manager <br>`7e08e268-cd23-4e97-b433-ab31d5bfb6ae` | Hold | Same layout class as Z0. Separate entry in this group. |
| N1 | EdgeUI Manager <br>`0e1487f2-9865-4cd5-b99a-9c5eb063a2bc` | Skip | Manages edge UI on this screen. Conflicts with dock reveal and edge gestures. |
| N2 | Rude Window Manager <br>`b9a160be-0eb0-46a4-9942-30eb90bd792d` | Hold | Tracks display-covering windows so local shell UI can yield to fullscreen content. |
| N3 | Per Monitor Desktop Visibility Service <br>`72422aa4-3536-41fa-965e-d5d9dd130297` | Hold | Reports whether the desktop is visible here for monitor-specific UI visibility. |
| N4 | Per Monitor Shell Positioner Manager <br>`021812bc-ae59-4f3c-9e04-72adc0ac9da5` | Hold | Coordinates local positioners for arranging windows on this monitor. |
| N5 | FullScreen Positioner <br>`d46443f6-133b-4938-9c52-23b9edd62cc3` | Hold | Places fullscreen windows on the intended monitor. Check game and dock ownership. |
| N6 | Tablet Mode Positioner <br>`0a4b5474-4226-4d28-b4fc-369cc68a7211` | Skip | Positions tablet-mode windows on this display when tablet mode is enabled. |
| N7 | TabletModeViewManager <br>`7db59e09-ffbf-4d2c-ab22-3d97890be96b` | Skip | Coordinates tablet-mode views for this screen under the same mode gate. |
| N8 | Launcher Tip Context Menu <br>`51d1268c-d0a5-47cc-a514-547f346f45e8` | Skip | Provides the launcher tip context menu for quick system actions. Lotus has its own menus. |

## Evidence and refresh procedure

- [Standalone sign-in and experiments](standalone-shell.md) records the earlier default failure, separate inactive-desktop probes, wallpaper, tray, acrylic and interactive checks. The successful limited sign-in above supersedes its pending real-session check. Inspect local `Lotus/logs/lotus.log` by timestamp, process and context (`shell.native_trial`, `shell.material`, `shell.snap_probe`). Match the external capture check to the same sign-in. Keep personal logs out of source control.
- [Supervisor](../shell/app/src/supervisor/event_loop.rs), [helper lifecycle](../shell/app/src/supervisor/material.rs), [material components](../windows/native/src/desktop/host/material/components.rs), [private registry](../windows/native/src/desktop/host/material/services.rs), [trial controller](../windows/native/src/desktop/host/native_trial.rs), [selection](../windows/native/src/desktop/host/native_trial/selection.rs), [monitor adapter](../windows/native/src/desktop/host/native_trial/monitors.rs), [registration and hash checks](../windows/native/src/desktop/host/verified.rs), [capture launch](../windows/native/src/applications/activation.rs) and the former Lotus placement module in `archive/standalone-custom-tiler` establish ownership. Source baseline `2a3677e`.
- All three installed System32 binaries reported **10.0.26100.8875**. Their SHA-256 values matched the source guards. The OS build number alone is insufficient.

| Binary | SHA-256 |
| --- | --- |
| twinui.pcshell.dll | `72D8178D3F27C65B7365EC23ECDAAB80DE6F6D3B70B36B4048344DB7050B9506` |
| twinui.dll | `7517676F7CB1024E86B61F5ECCA2C9489F841EE695F6FCD5B0932D49C71DE2B4` |
| Windows.ImmersiveShell.ServiceProvider.dll | `F0D9730171F5E07A8386A3E4A8987D0F296D0891D5B980BEC987893DE88ED4D0` |

1. Recheck the installed versions, registrations and hashes. Match PE CodeView GUID and age to the [Microsoft public symbols](https://learn.microsoft.com/en-us/windows-hardware/drivers/debugger/microsoft-public-symbols). PC shell PDB key for this snapshot is `06D692620003180BB9EE4DE2222CB6CF1`.
2. In twinui.pcshell, follow `CImmersiveShellCreationBehavior` methods GetMaximumComponentCount, ShouldCreateComponent, CreateComponent and their per-monitor counterparts. This build uses 32-byte descriptors with a leading pointer to a class GUID. The table RVAs are 0x73D130 (148), 0x905670 (Z, 2) and 0x905190 (N, 9). Read the referenced GUIDs in Windows byte order. Adjacent GUID constants alone give the wrong order and omit entries.
3. Join by GUID value to the 64-bit HKCR CLSID display name, named CLSID symbols and WRL COM creator-map class pointers across the three binaries. Equal GUIDs can have different addresses. A predicate alone is insufficient to name a class. For example, 7 and 8 have opposite UWP dispatcher gates. The configurable `ImmersiveShellComponentsConfiguration` path and machine filters can change selection.
4. Compare by group and GUID, then check selection order and mode guards against source. Revalidate trial, isolated and visible results independently. Never reuse these offsets as an activation list or infer working features from registration alone.
