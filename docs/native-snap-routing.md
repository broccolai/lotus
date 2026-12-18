# Where Windows 11 Snap runs

**Keep the six-component sign-in unchanged.** On the inspected x64 build I found no independently usable Microsoft picker, portrait stacking, edge-zone preview or Snap Assist under that selection. The picker and Assist have different UI hosts, but the stock Snap component couples their initialization. Windows can draw a drag preview independently of the picker. It still needs a target rectangle for the requested zone.

This is a static trace from 16 December 2026. The [isolated diagnostic](native-snap.md) supplies the earlier runtime results. The [component numbers](windows-shell-components.md) refer to the global table in this build. Application View Manager (6) supplies views. Immersive Application Manager (4) is a separate upstream blocker covered in the [standalone investigation](standalone-shell.md#native-snap-investigation-december-15).

## Which parts need the view services?

| Path | Application View Manager (6) | Multitasking View (80) |
| --- | --- | --- |
| Win+Z opens the picker | Direct. Opening needs a focused view that resolves to an eligible HWND. | Provider required by Snap (44) startup. No task queued to 80 in the toggle itself. |
| Maximize button hover and top drag bar | The initial eligibility checks use the HWND. Snap still requires the collection at subscription. | Same startup dependency. The flyout has its own XAML host thread. |
| Edge drag and preview | Window Management Events (10) requires a collection pointer to dispatch the arrangement callout. An individual view lookup may fail. | No scheduler call identified in rectangle calculation or DWM animation. Stock service setup still goes through 44. |
| Portrait rows and choosing a zone | Layout generation uses work-area geometry. Applying a choice goes back to the shell. The basic position call can precede a view lookup. | No evidence that generating rows needs 80. The picker commit path starts guided Assist before positioning. |
| Snap Assist candidate thumbnails | Direct. Enumerates and filters application views. | Direct. Queues work to the Multitasking View scheduler and uses its XAML view host. |

Here “provider required” means an interface lookup must succeed. It does **not** prove that 80 must already have a running thread for every operation, or that an unsubscribed provider is safe. Similarly, a published collection is insufficient evidence of tracked windows, focus or notifications.

## Why the existing probe stops short

Addresses below are RVAs in `twinui.pcshell.dll` unless another module is named. RVAs, offsets, message numbers and virtual-key codes are hexadecimal. Component and hotkey IDs are decimal.

1. **Publication and subscription.** `CShellSnapComponent::RuntimeClassInitialize` creates its Assist controller at `1fe7b3` and registers service information including a shell-thread dispatcher. `SubscribeToServices` requires `IApplicationViewCollection` (service and IID `1841C6D7-4F9D-42C0-AF41-8747538F10E5`, call `2698f3`) and `SID_MultitaskingViewServiceProvider` (IID `90ADBAB9-CDB8-43DD-8DAA-BA1180BE5215`, call `269a5f`). Both propagate failure. The nearby `RLTM` branches skip other lookups, neither of these. Monitor, settings, Window Management Events, privileged operations, messages, raw input and shell hook lookups are also checked. The hook registration at `26a0d3` is distinct from connecting the hook service itself to an event source.
2. **Completion is delayed initialization.** Vtable `78aca8` entries +20 and +28 are `SubscribeToServices` and `PerformDelayedInitialization`. They correspond to [Lotus subscribe and complete](../crates/lotus-windows/src/desktop/host/material/components.rs). The [probe](../crates/lotus-windows/src/desktop/host/native_trial/snap.rs) already called this phase and accepted Snap's `E_NOTIMPL` for diagnostic purposes. There is no extra initialization step to add after it.
3. **Partial registration is possible.** This phase creates a layout provider, requests hotkeys (`268e3e`), adds the drag callback (`268f16`), registers for settings, installs the arrangement handler (`268ff2`), then adds arrangement-complete and hit-test callbacks (`269082`, `269127`). Each of these registrations has a failure exit. Later it ignores the result of the virtual desktop manager lookup at `269284`, but checks the next site query at `2692d3` for `AF6EEC2F-C097-4F4A-B536-3CB918550CB3`. This does not settle virtual desktop requirements elsewhere.
4. **The host comes late.** Assist initialization (`269565`), `SnapServiceProvider::Initialize` (`26964b`) and `SnapHotkeyHandler_CreateInstance` (`269740`) precede the settings callback for ID 11 (`2697fc`). `OnSettingChanged` checks the flyout and bar settings. If either is enabled and a host is absent, it calls `InitializeSnapFlyout` at `5ccaf0`. That method checks `CPrivilegedTabletModeOperations::EnableShellWindowManagementBehavior` (`1f66f4`, vtable `76bb08`) before creating the host. This operation belongs to the privileged service. Its name alone does not imply that tablet mode must be active. The caller at `2697fc` does not test the callback's HRESULT.

The recorded `E_NOTIMPL` does not identify the failed operation, prove no hotkeys were requested or establish that the flyout was created. The inspected `SnapServiceProvider::Initialize` body (`fbb70`) simply retains three interfaces and returns success, so that particular implementation is an unlikely source. Even a successful return would leave input ownership and UI unverified. Keep this phase off the live desktop.

## Input to Microsoft UI

### Win+Z and vertical keyboard placement

The five records at `7ee140` are four Win+Alt arrows (IDs 103–106) and Win+Z (ID 101, modifiers `4008`, key `5a`). In `twinui.dll`, `CImmersiveWindowMessageService::RequestHotkeys` registers for [WM_HOTKEY](https://learn.microsoft.com/en-us/windows/win32/inputdev/wm-hotkey), filters requests and calls [RegisterHotKey](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-registerhotkey) at `35cb47`. It proceeds to bookkeeping without testing each BOOL. A request is weak evidence of ownership.

* ID 101 reaches `OnMessage` → `ToggleSnapFlyout` (`1fbfbc`). The open branch checks the host, calls `GetViewInFocus` at `5cf9d5`, resolves the HWND, checks `CanSnapWindow` and calls `ShowFlyoutAsync` at `5cfa16`. A visible bar or existing flyout changes the branch. Raw input and the generic hotkey component (16) are not the identified source of this shortcut.
* IDs 103–106 dispatch to `OnHotkey` and then call `RegisterRawInput`. A second path is the Windows arrangement hotkey notification through 10. When starting a mode, `OnHotkey` obtains the foreground HWND and checks `GetViewForHwnd` at `213ac6`. `HotkeyHandler::HandleHotkey` determines current and next state, then calls `DetermineRectForSnapAction` at `5dc09a`. That function has explicit `GetRectForRow` calls at `5dae27` and `5dae7a`. Microsoft documents [Win+Alt+Up and Down for top and bottom halves](https://support.microsoft.com/en-gb/accessibility/windows/keyboard-shortcuts-in-windows). This is distinct from the picker choosing layouts for a portrait work area.

### Drag outline, top bar and hover

**Event source.** In `twinui.dll`, `WindowManagementEvents::RegisterArrangement` (`f3a40`) retains one local callback. The service's subscription checks privileged arrangement operations and conditionally requests shell hooks when the `HSHELL_IAM_Delivery` variant equals 2 (`9fe8c`). Its own `PerformDelayedInitialization` (`a4910`) creates a message-only window and calls privileged arrangement operations at `a4a19`. The corresponding PC shell method (`b3840`) calls USER32's `RegisterWindowArrangementCallout`. The kernel registration path checks shell and thread ownership. This explains why local registration alone cannot establish delivery. The earlier access denial for 10 has no confirmed failing instruction.

**Synchronous rectangle request.** In `win32kfull.sys`, `xxxSizeOrMoveRect` can call `xxxUpdateArrangeDataForMove` → `xxxGetArrangeRectFromHitTarget` → `xxxGetArrangeRectFromShell` → `CallShell::xxxArrangementInfoHandler`. The request uses a timed send (`147b40–147b58`). The matching `twinui.dll` window procedure (`41720`) routes message `341` to `OnShellWindowManagementCallout` and `342` to `OnShellWindowManagementNotify`. These private message numbers describe the observed routing only.

* In 10, the initial collection query (`9fe23`) is unchecked. The arrangement branch (`425ef–42678`) explicitly skips dispatch if either the handler or collection is missing. It calls `GetViewForHwnd` but forwards the resulting pointer without testing the HRESULT. In 44, `OnGetWindowArrangementRects` skips model creation for a null view (`268946`). With a view it can construct a snapped-window model. The path includes `GetSnapRegionAndSafetyRectForPoint` and `SnapLayoutProvider::CalculateSnapRegion`. A missing single view and an absent collection therefore have different effects.
* On success Windows stores a preview rectangle (`243790`). On a failed shell lookup, `262ffa–26305b` returns false for a nonzero fourth argument. For zero it takes the monitor work rectangle and clamps width and height to window limits. There is no half, row or quadrant calculation in this fallback. Failure clears the preview at `24370b`. No live reachability or final placement was tested.
* The move/size drawing path in `xxxDrawDragRectEx` calls `bMoveDevPreviewRect` or `bSetDevPreviewRect`, which send arranging data to DWM. In `uDWM.dll`, `CWindowList::OnWindowArrangementStart` ensures an acrylic sheet, and the start and continue transitions call `CAcrylicSheet::AnimateRect` (`8274f`, `3acb2`). This is a compositor visual. Enabling acrylic policy in Lotus supplies no zone geometry.

**Notifications.** `xxxMoveSize` calls `NotifyShell::DragSizeInfo` and `xxxTrackMouseMove` calls `NotifyShell::HitTestPartUpdate`. The notify path uses `342` (`147cae`). In 44, `OnDragSizeInfoEvent` checks the bar setting and window eligibility and can call `ShowSnapBarAsync` (`2687e2`). The rectangle callback can also call `ShowSnapBarOnMonitorAsync` (`268a1f`). Hover goes through `OnHitTestPartNotifyEvent`, which checks hit-test value 9, window eligibility and cursor state before `ShowFlyoutAsync` (`a63ff`). Microsoft documents [HTMAXBUTTON and minimum-size compatibility](https://learn.microsoft.com/en-us/windows/apps/desktop/modernize/apply-snap-layout-menu). The shell hook handler separately handles foreground changes and dismissal.

### Portrait layouts and committing a zone

`SnapFlyoutHost::InternalShowFlyout` and `InternalShowBar` both reference `StartXamlExplorerHostThread` and `CreateSnapFlyoutInstanceAsync`. The thread helper calls `SHCreateThreadWithHandle`. Its name alone does not imply launching Explorer. `SnapFlyoutInstance::Initialize` calls `TryLoadSnapLayoutPickerExtension` (`f3ea4`), which creates a manager for the work area and requests the extension's flyout.

The installed `MicrosoftWindows.Client.Core_cw5n1h2txyewy` manifest maps `WindowsUdk.UI.Shell.SnapLayoutPickerExtension` to `SnapLayout.SnapLayoutPickerProvider` in **SnapLayout.dll**. Both the picker and bar view models call `SnapModel::LoadLayoutModels` (`39f4e`, `44b52`) and filter layouts by policy. The model reads the work area, compares scaled width and height (`90930`), considers flags and size bands, then loads defaults and suggestions. The binary contains `Portrait, 50/50`, `Portrait, 50/50, FocusTop` and `Portrait, 33/33/33` among other labels. These corroborate [Microsoft's orientation support](https://learn.microsoft.com/en-us/windows/apps/desktop/modernize/apply-snap-layout-menu). They do not predict the exact menu on a particular display.

1. In that package, `SnapController::ActivateZone` calls the WindowsUdk layout manager's `SnapWindow` at `5108`. In `windowsudk.shellcommon.dll`, `SnapLayoutManager::SnapWindow` (`4596ac`) resolves a platform extension. `IsSupported` checks extension availability.
2. Back in PC shell, `DesktopSnapLayoutManager::GetForWorkArea` has a local extension cache and a branch querying the immersive shell. Both inspected constructors obtain the shell-thread dispatcher (`5e599c`, `5e5b59`). `SnapWindow` validates rectangles and constructs a dispatcher callback. Its body (`5e76b0`) queries `ISnapComponent2` and calls slot +30, matching `SnapWindowWithGuidedSnapAssist` in vtable `78aaf8`. The packaged picker and WindowsUdk are not standalone placement services.
3. The guided method checks `StartGuidedSnapAssist` before forwarding to `SnapWindow` (`5ce1b4`, `5ce225`). The latter uses privileged `ShellSetWindowPos` (`94250`, vtable `74a608`), with a subsequent view lookup and event conditional on a flag. A lower-level placement operation does not establish picker, suggestion or group support.

The other apparent entry point, `SnapServiceProvider::SnapToLocation` (`5d6760`), sends desktop requests to `HandleDesktopModeSnapping`. It calculates a rectangle and constructs an `ApplicationViewOperation` (`5d6280`). Its initialization receives the collection, monitors and settings from 44. I found no independent picker host on that path.

### Snap Assist

On drag completion, `ReportMoveSizeCompletionToShell` can send `ArrangementCompleted`. In 44, `OnWindowArrangementEvent` resolves the view and can pass explicit regions or the arranged view to the Assist controller (`5ccf02`, `5ccf55`). Both paths reach `_SnapAssistTriggered`. It collects candidates through `GetViews` (`1fdab6`), filters them and can call `GuidedSnapAssistControl::Show` at `5d5441`.

During Assist initialization, the Multitasking View provider is queried for `IMultitaskingViewTaskScheduler` (`26a8da`) and passed to the guided control. Show builds an `IMultitaskingViewTaskCallback` and calls `QueueTask` (`28824c`). The provider checks its internal state and has an explicit `8007139f` failure branch (`3f319`, `3f565`). The queued callback sets regions and calls the host's Show slot (`219cd6`, `219d52`). `XamlSnapAssistViewHost::Show` calls `CreateSnapAssistControl` at `f91c0`. Disabling visible suggestions does not remove 44's earlier provider lookup.

## Verification and limits

Matched PE CodeView GUID and age to [Microsoft public symbols](https://learn.microsoft.com/en-us/windows-hardware/drivers/debugger/microsoft-public-symbols) using the PDB GUID and DBI age. Checked direct calls, branches, data records, constructor interface offsets and vtable targets against image bytes. For example, 44's component interface starts at +30, arrangement callback at +90 and message callback at +98. Its subscription destination +b0 and the arrangement callback's +50 both refer to the collection at object offset +e0. Manager vtable `75ca70` has `GetViews`, `GetViewForHwnd` and `GetViewInFocus` at +18, +30 and +48. Shared compiler-generated helpers can have multiple symbol names.

| Image | Public symbol key |
| --- | --- |
| twinui.pcshell.dll | `06D692620003180BB9EE4DE2222CB6CF1` |
| twinui.dll | `D591EE0B360356732E5D07ECA5AB16481` |
| win32kfull.sys | `46D014748B6F4F7316B6D630CC02A5391` |
| user32.dll | `1622FA8BA268948EAB8F7DEE3DF9DF581` |
| uDWM.dll | `993A0CCD0262FFD078E6F68B829401B71` |
| windowsudk.shellcommon.dll | `E5B8A03EFACF54B194DEA4DCDAA565961` |
| SnapLayout.dll | `8EF03118E5774CB796DED954D9855B0B1` |

System files reported 10.0.26100.8875. The Client.Core DLL reported 2605.27000.0.0. No controller, desktop, registered hotkey, hook, private interface or live window was exercised. No evidence here resolves which feature branches ran, the first failing completion call, visual output, group persistence or another build's behavior.

The independently useful public pieces are app-side caption compatibility, [arrangement policy queries](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-systemparametersinfow) and [IsWindowArranged](https://learn.microsoft.com/en-us/windows/win32/winmsg/winuser/nf-winuser-iswindowarranged) for later state verification. Bounds alone cannot prove Windows recorded a snap. None of these APIs hosts the Microsoft UI. Keep Lotus placement and shortcut ownership until a separately authorized trial can show real focus, event delivery, a portrait choice, an arranged window and Assist independently.
