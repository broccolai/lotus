# Win+period and Win+V in the Windows input panel

Leave both shortcuts unclaimed in Lotus. The [earlier guest experiment](../windows-shell-components.md#input-panel-investigation-19-december)
combined two requests and observed desktop exits. It did not isolate the cause.
The [controller](../../vendor/nickel-uwu/src/controller.rs) excludes the touch
keyboard experience (component 94). Registering a shortcut without a working
receiver could consume input without opening a picker.

## Static trace on x64 26300.10253

The local Explorer and twinui.pcshell SHA-256s match both pins in
[emoji-service.ps1](../../scripts/diagnostics/lotus-lab/emoji-service.ps1).
Explorer reports file version 26100.8875 even though its code moved. Its
CodeView key is `06F7DA195EDB38AC371D37E9884D086B1`. The local twinui.pcshell
public PDB matches `21EBF8C7535EEFCFFBA43869628C0C281` by GUID and DBI age
1 (summary age 2). These are offline observations, never activation targets.

1. The service GUID below occurs at Explorer RVAs 0x210d50 and 0x214498.
   Following paired RIP-relative references finds three calls through the
   returned interface at offset 0x20. The call sites at 0xfea97, 0xfe9a3
   and 0xfe72e pass 1, 2 and 3 respectively. Do not infer key assignments
   from their order.
2. In twinui.pcshell the adjacent GetIsSystemInputApp and OnShellHotKey
   pointers start at 0x795ce8 and 0x7bc480. Both managers forward to
   TabTipAdapter::OnShellHotKey at 0x4d62ac. The first manager's null
   adapter branch at 0x4b45ba logs E_FAIL and returns zero at 0x4b45d6.
3. The value 1 branch at 0x4d6374 selects internal view 2 for emoji.
   Both ShowClipboardView implementations load **3** at 0x4b65c2 and
   0x4a7896 before calling that same adapter. At 0x4d649b the adapter
   maps 3 to view 3 and 2 to view 4. The common state-change path
   (0x4d6c78 then 0x4d69b0) calls EnsureInputAppIsReady at 0x4d6a87
   and branches away on failure. The private clipboard selector 3 matches the
   public API's emoji value numerically. Keep the two enums separate.

A usable shell provider, manager, adapter and ready input app are distinct
checks. For Win+V also record the history setting and
[history policy](https://learn.microsoft.com/en-us/windows/client-management/mdm/policy-csp-experience#allowclipboardhistory).
Policy controls storage. A disabled-history prompt can demonstrate a working
panel without proving that an item can be pasted. A running clipboard user
service, ordinary paste or a successful snip proves none of the UI chain.

## Historical Explorer route on the 26100.8875 guest

All addresses below are image-relative. They identify observations in the
inspected binaries, never call targets for Lotus.

1. At `explorer.exe+0xdd869` Explorer reads its service provider. It passes
   the same GUID, `9516d866-ca0f-40ca-8997-efa618b50f99`, as service and
   interface to QueryService. The two constants are at 0x216440 and 0x21ac30.
   The call at 0xdd8cf uses vtable offset 0x20 with argument 1.
2. In the matching `twinui.pcshell.dll` symbols, both TouchKeyboardExperienceManager
   (0x485390) and TouchKeyboardExperienceManager2 (0x477f30) have OnShellHotKey
   immediately after GetIsSystemInputApp in the IUnknown table. Both forward to
   KeyboardHosting::TabTipAdapter::OnShellHotKey (0x49fc04). An absent adapter
   can log a failure and still return S_OK.
3. The hotkey value 1 selects internal view 2, modality 4, reason 1.
   OnShellRequestedStateChange (0x4a0564, then 0x4a02c0) checks input app
   readiness and handles caret tracking, deferred requests and display.
   Explorer passes no editor HWND. Keep focus in the original editor and
   verify the actual insertion there.

## App-facing API

Windows supports [CoreInputView.TryShow](https://learn.microsoft.com/en-us/uwp/api/windows.ui.viewmanagement.core.coreinputview.tryshow)
with [CoreInputViewKind.Emoji](https://learn.microsoft.com/en-us/uwp/api/windows.ui.viewmanagement.core.coreinputviewkind)
(public value 3). [CoreInputView](https://learn.microsoft.com/en-us/uwp/api/windows.ui.viewmanagement.core.coreinputview)
is acquired for the current view or a UIContext. Neither overload takes
the foreground window of an unrelated process.

In `Windows.UI.Core.TextInput.dll` 26100.8875, CCoreInputView::TryShowWithKind
(0xb9610) uses the current text input host or a feature-dependent notification
path with focus and capability checks. There is no direct QueryService call
to the Explorer interface here. CCoreKeyboardManager::OnInputPaneTryShowRequested
(0xa4864) raises the request event. On the shell side,
TabTipAdapter::OnInputPaneTryShowRequested (0x49ee40) checks policy, maps
public kind 3 to internal view 2 (0x49efaf), and calls the same state-change
routine at 0x49f107 with reason 5. This identifies a shared downstream
handler. It does not establish that every app request reaches it or that
another host can receive the request when component 94 is absent.

## Guest result, 19 December 2026

On a fresh offline 26100.8875 guest running `7e9b1bc` without Explorer and
with component 94 excluded, the query-only probe reached ImmersiveShell.
QueryService returned `0x80004001` (E_NOTIMPL). The external caller could
not obtain the interface in this configuration. The run stopped before any
hotkey, picker request or insertion attempt.

The desktop owner (3440) remained responsive. Its start time and those of
the supervisor (4196) and dock (672) were unchanged across the query.
The result comes from stdout in `snap-site-20261219T164233662451Z/control`
(`serial.log` and `show.log`). The child exit field was blank.

## Passive guest check for a desktop exit

The combined trial lacked a per-gesture timeline and a faulting call chain.
The reported general failure path cannot distinguish startup, a request,
or another desktop failure. Keep the exclusion restored in `0bebae2`.
No production wiring or private calls are needed for this baseline.

Use [input-ui-watch.ps1](../../scripts/diagnostics/lotus-lab/input-ui-watch.ps1)
only in an offline disposable LOTUSLAB\\Tester session with the ordinary
guest marker, unchanged component filter, no Explorer and a settled Lotus
desktop. Run hidden from the guest harness with a 25-second outer timeout,
capture stdout and exit status, and keep a disposable editor focused.

```powershell
powershell.exe -NoProfile -NonInteractive -File .\\input-ui-watch.ps1 -Trial Idle
```

Run Idle first. Use a fresh checkpoint per subsequent trial. After Ready,
record the gesture time in UTC and perform just the labelled action once
within two seconds. The watcher never sends input or reads clipboard data.

| Trial | Independent observation |
| --- | --- |
| Idle | No gesture during the ten-second window |
| Emoji | Win+period, pick one emoji and confirm insertion in the original editor |
| History | Pre-copy two distinct test strings, Win+V, select the older one and verify insertion. Record a prompt separately without changing settings |
| Paste | Ctrl+V inserts a pre-copied test string |
| Snip | Win+Shift+S, capture a test region and verify image paste in a scratch canvas |

Stop on owner change, exit, hang, timeout, missing Ready or unexpected UI.
Survived means only that the original processes and sampled owner persisted.
Check responsiveness separately. Stop (exit 2) allows three seconds for
Application Error 1000 and reports only desktop PID and creation-time matches
among the latest 32 events since Ready. Late or missing records remain
unknown. Correlate with [supervisor exit reports](../local-crash-reports.md)
before attributing a failure. Never retry against the replacement child.

## Historical service query

The separate [emoji-service.ps1](../../scripts/diagnostics/lotus-lab/emoji-service.ps1)
uses CoCreateInstance and is outside the passive check. Its original protocol ran
in a fresh x64 Windows PowerShell STA as the interactive LOTUSLAB tester.
Use a disposable checkpoint, unchanged component exclusions, no Explorer
process and an external 15-second timeout. Record the desktop and dock
process IDs and start times before and after each operation.

```powershell
powershell.exe -NoProfile -STA -NonInteractive -File .\emoji-service.ps1
```

The default operation asks the local ImmersiveShell server for the interface
and exits. It does not call OnShellHotKey. Stop on an unavailable provider,
failed query, timeout or process change. A failed external query alone cannot
distinguish a missing component from a publication or marshaling problem.

The 26H2 probe is query-only. The old activation experiment was retired.
