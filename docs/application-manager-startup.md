# Application Manager in Lotus

## Removal checklist

Before replacing a Windows feature, record whether removing Application Manager (slot 4) actually breaks it. Keep the last working configuration and the evidence for each decision. Update this table when a feature changes or a comparison resolves a dependency.

| Capability | Current assessment | Evidence or missing check |
| --- | --- | --- |
| Native Snap and Snap Assist | Current path depends on it | [Application View Manager requests slot 4 services](native-snap-tree.md). Native snapping works on the daily PC. A standalone alternative has not been demonstrated. |
| Windows Settings and other hosted app windows | Removal risk | [Settings opened, restored and accepted input after dock replacement](windows-shell-components.md#window-events-and-hosted-apps-18-december) with the embedded host and presenter. Disabling the presenter alone left the splash screen up. Compare the same workload with only slot 4 removed before attributing this to Application Manager. |
| Volume and network flyouts | Unknown | [Quick Settings works with the embedded host](windows-shell-components.md#embedded-desktop-checks). Lotus currently chooses that route based on shell ownership. That check does not prove a Windows dependency on slot 4. |
| Snipping and image paste, acrylic, Lotus wallpaper and tray callbacks | Previously worked without slot 4 | The earlier shell supported these. Preserve the [clipboard broker](native-clipboard.md) and other necessary services when comparing configurations. |
| [Windows desktop view and native wallpaper](windows-shell-components.md#desktop-view-and-wallpaper) | Works without slot 4 in the guest | With the entire immersive controller off and no Explorer, Shell32 displayed the icons, moved a file icon and changed wallpaper live. This required the desktop browser to receive shell messages. The supervised child also hosted the desktop and controller together in the recovery drill. |
| Lotus dock, search and startup | Separate Lotus code paths | Check the launched app separately. Dispatch success does not establish that a window appeared or that background startup stayed quiet. |

Replacing Snap alone would leave the hosted-window question open. Remove the compatibility change only after the remaining required workflows pass without it.

## What the embedded host adds

On recurring native sign-in the Windows desktop child starts [the embedded controller](../crates/lotus-windows/src/desktop/host/controller.rs) on a dedicated thread. The browser keeps dispatching messages while the controller verifies the Windows build and starts. Its readiness callback publishes the desktop to the supervisor. The supervisor allows 45 seconds for the child to become ready. If the desktop child cannot start, the supervisor can host the controller locally with a 40-second startup wait. It runs a different controller configuration from the original component trials. The [host](../vendor/nickel-uwu/src/host.rs) includes a process-local compatibility change. Windows still enforces the constraint described below.

The following observations came from disposable Windows 11 build 26100.8875 sessions. The host changed as a unit, so these comparisons cannot isolate slot 4 alone.

| Workflow | Observed behavior | Limit |
| --- | --- | --- |
| Packaged app presentation | On the earlier seven-service shell, Settings started a process without a usable window. With the embedded host, Home appeared within a second. The fixture minimized, restored and closed it, reopened Display via `ms-settings:display` and closed it again. | The first frame had caption and sizing issues. A successful launch request alone cannot establish that an app became usable. |
| Window identity and focus | Windows returned matching views for two foreground windows as focus changed. The old view lookup stopped resolving after close. | Lotus still uses its own tracker for the dock and switcher. |
| Window arrangement | Dragging to the top displayed Windows layouts. Snap Assist accepted a second window and both remained arranged. | [Win+Z stays disabled](native-snap.md). These results do not establish hover picker support. |

The [clipboard broker](native-clipboard.md) already restored delayed image delivery in the earlier configuration. Startup task selection and search activation are separate operations. The [embedded desktop checks](windows-shell-components.md#embedded-desktop-checks) verified native Alt+Tab with the Lotus switcher disabled. Notification banners remain unconfirmed.

## Historical direct-start diagnosis, 16 December

**Keep slot 4 out of the Lotus controller.** On the inspected Windows 11 Pro 25H2 build (26200.8875), Microsoft's Immersive Application Manager creates a window in Z-order band 12. Windows denies that request for an ordinary Lotus process, including one that owns the desktop shell window. The failing API on this path is `USER32!CreateWindowInBand`. Changing the order of the six [selected components](../crates/lotus-windows/src/desktop/host/native_trial/selection.rs), waiting for monitors or moving to the input desktop cannot supply the required process identity.

This is a **static diagnosis** of the installed code and the reported `appmanager.cpp:4999`, `0x80070005` record. The record was shared and undated. There is no matching stack or timestamp tying it to the [earlier sign-in failure](standalone-shell.md#one-session-monitor-service-trial). The disposable probe's exit code alone cannot identify a component. No failing class was retried.

## Where the denial originates

All addresses below are x64 RVAs for this build, for offline inspection only. The first four steps are in `twinui.pcshell.dll`.

1. **Construction.** The Application Manager factory at `0x588b0` reaches `CApplicationManager::RuntimeClassInitialize` at `0x57474`. There is a real ordering requirement. `InitializePrivilegedOperationsForIam` at `0x96a78` needs the in-process Privileged Operations Service (slot 0). An absent instance gives `E_FAIL` at an earlier check (line 4893). `InitApartmentId` and creation of `ApplicationManager_DesktopShellWindow` follow. That window requests band **1** at `0x5764f`.
2. **Failure site.** `_InitializeIAMSubcomponents` calls `CFallbackWindow::s_CreateInstance` at `0x57d29`. Its failed HRESULT reaches `CCriticalFailureHandler::HandleFailure` at `0x57d6a` with source line `0x1387` (4999). This covers the whole factory. Setting the site has a separate check at line 5002. Classic Window Manager creation (`0x57eae`) and IAM service registration (`0x57b41` in the caller, after the subroutine returns) come later. This explains why the [Snap diagnostic](native-snap.md) cannot satisfy the view manager's IAM query by subscribing Snap first.
3. **Window request.** Follow `s_CreateInstance` (`0x2b6f44`) through WRL `MakeAndInitialize` (`0x5a428`) to `CFallbackWindow::RuntimeClassInitialize` (`0x59bbc`). It supplies `ApplicationManager_ImmersiveShellWindow` and band **12** (`0x0c`) to the same `CIAMSpecialWindowBase::InitializeSpecialWindow` helper used for band 1. The helper calls `RegisterClassExW` without checking its return, then `CreateWindowInBand` at `0x59dd7`. A null HWND leads directly to `ResultFromKnownLastError` at `0x2be54`. Win32 error 5 becomes `0x80070005`.
4. **Other possible HRESULT.** Only a successful HWND reaches the checked virtual call at `0x59c57`. The presentation interface stored by `CApplicationManager::InitializePrivilegedOperations` at `0x6dd79` maps to `CPrivilegedPresentationOperations::SetShellCloak` (vtable `0x7527a0`, method `0x13df10`). It returns the result of `DwmSetWindowAttribute` for [DWMWA_CLOAK](https://learn.microsoft.com/en-us/windows/win32/api/dwmapi/ne-dwmapi-dwmwindowattribute) with false. This cannot explain a rejected band request. `SetPropW` and `ShowWindow` results are ignored and a subsequent holographic factory error is logged separately.
5. **Windows enforcement.** `user32!CreateWindowInBand` (`0x2c6d0`) forwards the band through `CreateWindowInternal` and `VerNtUserCreateWindowEx` to `NtUserCreateWindowEx`. In `win32kfull!xxxCreateWindowEx`, band 12 passes the general `IsValidBand` list. For this unowned popup, `IsValidBandForProcess` (`0x2af2a8`, called at `0x38bbd`) admits 12 only through `IsImmersiveBroker`. Both nonbroker branches exclude 12. Rejection sets error 5 at `0x38bc6` via `UserSetLastError` and returns null. The separate desktop access check for `DESKTOP_CREATEWINDOW` comes later at `0x38c8f`.

### Why owning the desktop is insufficient

`win32kbase!IsImmersiveBroker` (`0xc5a70`) checks USER's process classification and special system process identities (DWM and CSRSS). The latter comparisons match `UserIsCurrentProcessDwm` and `UserGetCSRSSProcess`. The classification is established in `xxxUserProcessInitCallout` through `UserProcessImmersiveType` and `xxxInitProcessInfo` / `SetProcessType`. The image and token checks run during process initialization. The local debug and release `lotus-shell.exe` files (SHA-256 prefixes `ca758415d8c2b3be` and `c670344c0ba8965f`) both lack the image section checked on the broker branch. These are build samples, with no claim that either is the exact earlier crash image. Loading a Microsoft DLL does not change the host executable.

`win32kfull!RegisterShell` (`0x2bb82c`) records a desktop's shell process. `win32kbase!IsShellProcess` (`0x122470`) checks that separate association. Registration does not grant broker identity. This reconciles the earlier success of slot 0 in a shell-owning probe with slot 4 failing in that same role. The band check has no dependency on monitor count, foreground state, input desktop name or a later service subscription.

### Why the process can disappear

The SDK's `sherrors.h` calls `0x80270233` `IMSC_E_SHELL_COMPONENT_STARTUP_FAILURE`. The PC shell handler at `0x6a8fe8` checks for a previous matching failure. Its fatal path records the failure and calls `_RaiseFailFastException` (`0x6a93b4`). The exception code comes from `0x905728` (`0x80270233`) and its first parameter carries the underlying HRESULT. A repeated failure can take a different path returning `0x8027ffff`. Neither a different repeat result nor a COM error handler makes retry safe. [RaiseFailFastException](https://learn.microsoft.com/en-us/windows/win32/api/errhandlingapi/nf-errhandlingapi-raisefailfastexception) can terminate the entire supervisor.

## Supported choices for actual Microsoft Snap

- **On this Pro installation**, the known Windows host is the normal Explorer shell with Lotus as a companion. Leave Windows in charge of Snap gestures and shortcuts in that arrangement. Microsoft's [desktop Snap guidance](https://learn.microsoft.com/en-us/windows/apps/desktop/modernize/ui/apply-snap-layout-menu) covers how application windows participate in existing layouts, including maximize-button hit testing. It offers no initialization contract for a replacement shell. [Custom User Interface policy](https://learn.microsoft.com/en-us/windows/client-management/mdm/policy-csp-admx-winlogon#customshell) chooses the sign-in program. No supported way to start IAM inside that replacement program was found.
- **A separate Microsoft host worth evaluating on an eligible edition** is [Shell Launcher v2](https://learn.microsoft.com/en-us/windows/configuration/shell-launcher/). Microsoft lists Enterprise, Education and IoT Enterprise families. Pro is excluded. In the installed `CustomShellHost.exe`, `ShellObject::RunShellToCompletion` (`0x16704`) has a path that creates desktop and taskman windows, calls `CreateImmersiveShell` (`0x14f48`), starts the resulting controller (`0x16b4a`) and conditionally creates a tray window. The [built-in table](windows-shell-components.md#evidence-and-refresh-procedure) gives slots 4, 6, 44 and 80 zero scenario exclusion masks and no per-entry predicates. Configuration and profile filtering can still change the set. This is evidence for a Microsoft-owned initialization path, **no proof of Snap UI in that mode**. Lotus would need to run as the managed application and avoid taking over the host's desktop, controller or input. File presence alone does not establish support.

For a future authorized evaluation of a Microsoft-owned session, check hover and Win+Z on a standard resizable window, portrait top/bottom placement, landscape layouts, Snap Assist and group restore. The current six-class trial and successful monitor discovery establish none of these. No change to sign-in, input routing or the existing trial follows from this investigation.

## Verification and limits

On 16 December 2026 a disposable process created a uniquely named inactive desktop with read, write and [create-window rights](https://learn.microsoft.com/en-us/windows/win32/winstation/desktop-security-and-access-rights). A fresh worker used [SetThreadDesktop](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-setthreaddesktop) and verified the desktop name before creating any window. [CreateWindowExW](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-createwindowexw) succeeded with the standard STATIC class, no owner, zero size and the same popup, no-activate and no-redirection styles. The HWND was hidden and belonged to that thread. Initial cleanup returned `ERROR_BUSY` after window destruction. A repeat explicitly restored thread associations and verified both destruction and [desktop closure](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-closedesktop). This controls for ordinary popup creation in isolation only. It cannot measure the earlier probe's rights or exercise band 12. No desktop was switched into view, no private API was invoked and no shell service or hook was started.

Match each installed image's CodeView identifier to the GUID and age in its [Microsoft public symbols](https://learn.microsoft.com/en-us/windows-hardware/drivers/debugger/microsoft-public-symbols) before following these branches. All five files reported 10.0.26100.8875. Recheck after servicing. The keys and RVAs are evidence, never runtime entry points.

| Image | PDB key | SHA-256 |
| --- | --- | --- |
| twinui.pcshell.dll | `06D692620003180BB9EE4DE2222CB6CF1` | `72D8178D3F27C65B7365EC23ECDAAB80DE6F6D3B70B36B4048344DB7050B9506` |
| user32.dll | `1622FA8BA268948EAB8F7DEE3DF9DF581` | `6FCD82185566DB70CA0A7BC5CF08FBE448D407928990FD58EEC32C06B240B1BC` |
| win32kfull.sys | `46D014748B6F4F7316B6D630CC02A5391` | `DFE1B9F1448713ADACA72913A580A14D1C4B7D1AA00971C79BB548EBDC30344E` |
| win32kbase.sys | `99EC4C04DD8DB69374A0773B6E05CA271` | `AE1E883D42407C1F610795B8CCDFC9C01547FEF736182E22EB8A7664D0F413F0` |
| CustomShellHost.exe | `57ECB9B8B1C5A92B5F084D02FBA847131` | `8D247741A13BBAD797C440770D0A167258154EEF68A6B48BE6753528F42F9DFB` |
