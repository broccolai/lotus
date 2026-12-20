# Native Snap dependency tree

Windows x64 26100.8875 shell binaries, updated 17 December 2026. Read each branch as what the parent uses, not as a startup order. Numbers are global [catalogue slots](windows-shell-components.md). A published service can answer a lookup before it can deliver events. The same provider can appear under several parents.

## What has to work

~~~text
44  Microsoft Snap                                    completed in isolated VM, UI unverified
├─ 6   Application View Manager                       focus, window lookup, candidates
│  ├─ 4  Immersive Application Manager                first failed lookup in probe
│  │  └─ Windows immersive broker process identity    not granted by owning desktop
│  ├─ 4  Classic Window Manager                       registered by Application Manager
│  ├─ 3  Monitor service                              available
│  ├─ 0  Privileged operations                        arrangement and related queries
│  └─ 4  Immersive app notifications                  registered by Application Manager
├─ 80  Multitasking View                              provider required, scheduler for Assist
│  ├─ 6  Application view collection                  same upstream dependency
│  ├─ 3  Monitor service                              available
│  ├─ Virtual desktop switcher                        checked even for a single desktop
│  ├─ Touchpad settings manager                       checked service, not a hardware test
│  └─ 6  Application view switcher                    separate from virtual desktop switcher
├─ 10  Window Management Events                       drag, hover, arrangement
│  ├─ 0  Privileged arrangement operations            first checked service, absent in VM set
│  ├─ 2  Shell hooks                                 conditional at subscription
│  └─ 6  Application view collection                  needed for dispatch
├─ 0   Privileged operations                          positioning and flyout enablement
├─ 2   Shell hooks                                    needs a real event source
│  └─ Classic Window Manager                          private monitor hook is insufficient
├─ 5   Raw input                                      started in VM, delivery untested
└─ 1, 3, 17  Messages, monitors, settings             working foundation
~~~

This is a map of identified requirements. It is not an exhaustive list of every COM interface or feature branch. In particular, the earlier probe also published 45, 115 and 137. That alone does not make each mandatory. Slot 21 hosts a clipboard broker, not the process identity required by 4. Slot 94 is unrelated to the established Snap path.

## Evidence and remaining uncertainty

- **44 → 6 → 4.** The [isolated probe](native-snap.md) got through Snap subscription with published objects. Delayed initialization returned E_NOTIMPL without a site and S_OK with the [controller site attached](native-snap.md#full-guest-comparison-on-17-december). View Manager subscription returned E_NOINTERFACE for the Immersive Application Manager service. The [process identity analysis](application-manager-startup.md) describes a separate Windows restriction on the required window. Extra component order cannot confer that identity.
- **6 has other consumers to satisfy.** On the matching PC shell binary, CApplicationViewManager::SubscribeToServices checks Classic Window Manager at RVA 0x22a77a and immersive application notifications at 0x22aa10. These calls are downstream of the measured failure. They have not been shown to succeed in Lotus.
- **80 shares the view dependency.** CMultitaskingViewServiceProvider::SubscribeToServices checks the collection at 0x24e87d, monitors at 0x24e8d2, SID_VirtualDesktopSwitcher at 0x24e978, SID_TouchpadSettingsManager at 0x24ea20 and IApplicationViewSwitcher (E0FE7384-5482-4659-AB2C-4FF038948779) at 0x24ead4. The separate SID_VirtualDesktopManager lookup at 0x24ea96 can fail and continue to 0x24eab7. These are static branches, not proof of which call ended the previous probe. Do not assume the switcher is slot 79 or touchpad settings is slot 90 based on names.
- **10 has two distinct failures.** A fresh diagnostic VM boot with 35 working components plus 10 created all 36, then failed in SubscribeToServices with E_NOTIMPL (phase 5, class prefix 0CD069CF). In twinui.dll the collection query at 0x9fe23 is unchecked, followed by a checked request for 4AA32B90-A324-4D8B-AA7E-C8A4B13E5B90 at 0x9fe4c. Slot 0 publishes that service in PC shell at 0x96cf0. The dump identifies the phase, not the exact lookup. In an earlier isolated configuration with 0 available, subscription succeeded and delayed initialization returned access denied. These setups differ in more than one variable.
- **No independent picker established.** See [routing evidence](native-snap-routing.md). Win+Z needs a focused view. Hover and the top bar can begin with a window handle, but still rely on 44. Portrait layouts come from SnapLayout.dll and commit back through the shell dispatcher. Assist needs live views and a working scheduler.

## Can the Lotus tracker supply the views?

On 17 December a disposable Rust adapter used the existing [tracker](../windows/native/src/applications/window_tracker.rs) and [enumerator](../windows/native/src/applications/window_tracker/enumeration.rs). It retained only tracked keys, resolved HWNDs against the current incarnation and PID, and checked visibility again before returning each window. It kept focus separate from eligibility. No shell component received these objects.

- Three passive samples of the interactive desktop each resolved 5/5 tracked windows, gave the same focused key as the independent foreground check and found three other windows matching the style and enabled checks. Window arranging was on. These are sample counts, not a claim about the real Assist list.
- On a newly created inactive desktop the harness included its own process in enumeration so that two windows with identical titles and PID could be distinguished. Thread activation followed A → B → A. A minimized B retained its key but could not be the focused choice. Restore preserved it. Hiding B through a reconciliation and showing it again gave it a new incarnation. Both the old snapshot and a closed window were rejected. This did not force HWND recycling between reconciliations.
- The tracker excluded a hidden window, a tool window and an owned popup. The adapter additionally rejected a disabled window, a fixed window and a resizable window without a maximize button. The isolated focus check used thread activation, not global foreground changes. No hooks, shortcuts or sign-in changes were needed.

### What the Microsoft consumer actually needs

On the matching PC shell build, ToggleSnapFlyout calls GetViewInFocus, then ApplicationViewHelpers::GetWindowForView (0x229bc). Its Win32 branch queries IWin32ApplicationView and calls GetWindow. The WinRT branch takes a different route through an immersive application. CanSnapWindow (0x168390) checks SPI_GETWINARRANGING, IsWindowEnabled, WS_THICKFRAME and WS_MAXIMIZEBOX before ShowFlyoutAsync. The experiment reproduced those input checks in Lotus. It did not call into the Microsoft picker.

The service graph has a cycle. Slot 4 registers 19 service entries (0x578df–0x57b41), including classic window management and app notifications. Its own subscription requests collection management from 6 (0x53d5f). Slot 6 first requests IImmersiveApplicationPresentation from 4 (0x22a725), then IClassicWindowPresentation (0x22a77a). Both expose SetCloak. Later it queries the first object for IApplicationViewReconstitution and calls WaitForReconstitution (0x22a99e–0x22a9bb). A list of HWNDs cannot complete this handshake.

Slot 6 registers four services (0x10663f–0x10669a), including the collection, the switcher used by 80 and a visibility notification service queried by 44 at 0x2692d3. The E0FE7384 interface resolves to the switcher in the class's interface map and its implementation is SwitchTo. Slot 115 registers a different service. A successful startup of 115 does not fill any of those roles.

For a future native experiment require a real provider that can track two windows through focus, switch, position, notifications and removal. Check these before enabling any input. Returning a partial COM object as a full system interface would leave unimplemented calls reachable. The tracker can supply inputs to a Lotus layout picker independently of that work.

## Test order

1. In an offline guest, record which required services are published and which interfaces they return. Start with the arrangement service and conditional hooks for 10. Separate subscription from delayed initialization and actual event delivery.
2. Establish whether an existing Windows host can supply the view collection and its upstream services in a standalone session. Without a working collection, pause full Snap trials. Do not retry the fatal Application Manager or Multitasking View paths on the host.
3. Only with working views, validate the additional lookups for 80 and scheduler readiness. A successful query does not verify a working UI thread.
4. Only after those checks, test 44 with exclusive input ownership in the VM. Verify Win+Z, maximize hover, edge drag, portrait top/bottom placement, arranged state and Assist separately. Preserve Lotus shortcuts and tiling until each path is demonstrated.
