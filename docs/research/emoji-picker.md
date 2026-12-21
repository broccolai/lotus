# Win+period and Win+V in the Windows input panel

Leave both shortcuts unclaimed in Lotus. The [earlier guest experiment](../windows-shell-components.md#input-panel-investigation-19-december)
combined several actions and observed desktop exits. It did not isolate the cause.
The [controller](../../vendor/nickel-uwu/src/controller.rs) excludes the touch
keyboard experience (component 94). Registering a shortcut without a working
receiver could consume input without opening a picker.

## Paired service check, 21 December 2026

The parent ran the original query in two fresh offline 26300.10251 sessions
as Tester in hidden x64 Windows PowerShell STA. Both reached ImmersiveShell.
The keyboard SID/IID returned S_OK under Explorer (2,956 ms) and E_NOTIMPL
under unchanged pre.13 native Lotus without Explorer (1,450 ms). Both probes
exited 0 without timeout. The parent reported stable owners and processes.
Source is the two query.txt reports under emoji-pre13-20261221-214541.
These elapsed times include probe setup. No key or activation was attempted.

The follow-up reports under `services-pre13-20261221-215443` compare the
same build and pinned pre.13 configuration. All six query processes exited
0 without timeout. Shell owners and processes remained stable across the
checks. No activation was attempted.

| External query | Explorer | Filtered Lotus |
| --- | --- | --- |
| Monitor | S_OK | S_OK |
| Frame (IApplicationFrameFactory) | 0x80040155 | 0x80040155 |
| Identity (keyboard SID, IUnknown) | S_OK | E_NOTIMPL |

Monitor confirms both providers can return a known service. Asking for
IUnknown on the keyboard SID preserves the difference seen with the exact
keyboard IID. That points to the service being unavailable on filtered
Lotus, consistent with the SID lookup miss described below. A problem
specific to marshaling the keyboard IID alone would not explain both misses.

Frame returned REGDB_E_IIDNOTREG (interface not registered) even under
Explorer. This external check cannot establish whether either in-process
manager can obtain the factory or create a frame. It supplies no evidence
of a Lotus-specific frame failure or a cause for the earlier desktop exits.

* **Win+period** has a known Explorer receiver and selector. The same external
  caller cannot obtain that receiver on filtered Lotus. No picker or insertion
  has been verified there.
* **Win+V** hits the same boundary and has an additional registration gate.
  Neither the history panel, the disabled-history prompt nor older-item
  insertion was tested by this comparison. Ordinary paste is independent.

The positive Explorer control rules out a general inability of this client
to marshal the keyboard interface on that image. The two shells differ in
more than their component filters. This is no test of unfiltered Lotus.
Do not retry the request via a private vtable, launch TextInputHost directly,
or register either key on this evidence.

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
   and 0xfe72e pass 1, 2 and 3 respectively. The registration and dispatch
   tables below identify the keys.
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

## From registration to the two handlers

In this Explorer image the loop starts at ID 0x1f4 with eight-byte records
at 0x20d550 (key, modifiers). It adds MOD_NOREPEAT at 0x79406 and calls
RegisterHotKey at 0x7940f. The switch at 0xfefaf indexes DWORD RVAs at
0xff1b8 by ID minus 0x238. These entries agree with the handler strings.

| Key | Record | ID | Dispatch call | Handler | Selector |
| --- | --- | --- | --- | --- | --- |
| Win+period | 20d7b0 | 240 | ff063 | fea00 ExpressiveInput | 1 |
| Win+V | 20d7c0 | 242 | ff08a | fe688 ClipboardHistory | 3 |

Addresses and IDs are hex. Win+H lies between them (241, ToggleVoiceTyping).
Explorer also checks DisabledHotkeys. Specifically for 242, the jump at
0x793c1 skips registration if ESI is zero. ESI starts at zero. A zero cached
IsCloudAndHistoryFeatureAvailable value under HKLM Software\Microsoft\Clipboard
skips the policy checks. Otherwise a successful AllowClipboardHistory policy
read contributes its Boolean value (default true on lookup failure).
AllowCrossDeviceClipboard affects the call at 0x79371, not the value copied
into ESI at 0x79365. This static gate does not establish the guest's settings.
Only after a nonnegative hotkey return does Explorer request the internal
ClipboardSettings factory (0xfe755) and issue a further call with argument 1
(0xfe7e9). That sequence cannot rescue a failed service query. Its side
effect is unverified. Neither probe invokes it.

## What the controller would need

The exclusion matches class F580A09B. TouchKeyboardExperienceManagerCF
tests TouchKeyboardExperienceManagerRefactoring at 0x49ebb7 and constructs
manager 2 at 0x49ebd6 or manager 1 at 0x49ec95. Both manager
implementations register IID_ITouchKeyboardExperienceManager (0x80dbf0)
at 0x1fa5ce and 0x4a6ffd. Each also registers C9969D8D on the same object.
Their component tables at 0x795e28 and 0x7bc400 share PublishServices
(0x194660) before subscription and delayed initialization. A second SID on
this component does not provide an independent host.

In Windows.ImmersiveShell.ServiceProvider.dll (preflight SHA-256,
PDB 2A31853F6F12197771A606FD8E9F08571), ImmersiveShell::QueryService
forwards ordinary SIDs at 0x3836. AgileProfferServiceImpl compares both
halves of the SID and returns E_NOTIMPL on a miss at 0x38fc **before**
using the requested IID. A hit forwards the query at 0x396f and can pass
through the same error. The filter and this lookup explain the observed
result without identifying the exact return instruction in the guest.

The fixed names below are also the query probe's -Check values. These are
service calls in the matched PC shell image, not component numbers or an
instruction to start these services separately.

| Check | Manager 1 | Manager 2 |
| --- | --- | --- |
| Lifetime | 775f3 | 4a4024 during delayed lifecycle setup |
| Frame (IApplicationFrameFactory) | 77647 | 4a7bfb |
| Monitor | 776a2 | 4a7c40 |
| Layout | 7770e | 4a7cac |
| InputLayout | 77811 | 4a7bbd |
| Messages | 778a7 | 4a7a8d |
| RudeWindow | 77955 | 4a7ae8 |
| ViewEvents | no equivalent lookup established here | 4a7cee |
| Lifetime2 | no equivalent lookup established here | 4a4094, failure logged and tolerated |

Subscription also installs listeners. An external lookup cannot check those
registrations. PerformDelayedInitialization calls InitializeTabTipAdapter
at 0x4b5799 or 0x4a5da0. The shared Initialize at 0x4d3210 sets up the
remote adapter and core keyboard event handlers. Remote setup can schedule
a retry (0x1ee58e). Manager 1 creates a message-only KBEMWndClass window
at 0x4b54d0 **before** this work and can terminate stale input apps at
0x4b57d8. Manager 2 initializes its lifecycle controller at 0x4a5dde.
This makes manual startup of a second manager a poor isolation control.

The show path checks XAML availability (0x4d69ef). EnsureInputAppIsReady
selects activation or ensure-activated at 0x1015f8/0x10160a depending on
whether the current ID is empty. Manager 1 can queue modal creation via
OnInputAppChangeApproved at 0x4b41bd. Deferred and pending requests exist
at 0x4d6b09 and 0x4d6c3a. A live app process alone proves none of these.

## Separating the old crash from frame creation

The parent identified a 26100.8875 event in snap-site-20261219T003457399458Z,
PID 3264, exception C000027B, twinui.pcshell+5b87c6 during a combined
history, emoji and Run trial. The historical public PDB
06D692620003180BB9EE4DE2222CB6CF1 places it at
wil::details::FailfastWithContextCallback+0xb6 (next public symbol 0x5b8820).
There is no caller stack or originating HRESULT. This location cannot
distinguish keys, delayed startup, frame creation or teardown.

A concrete failure boundary on the **new** image is frame creation.
Manager 1 stores the Frame result at component +0x190 (object +0x1c0).
InitializeViewInfoIfNeeded tests TKEMQueuedTaskShutdownRace at 0x37328.
One path copies the factory under a lock and returns a failure (0x4b195f,
0x3735f). The other calls 0x4b168c and can fail fast for a missing factory
(0x4b171c) or failed CreateFrameWithWrapper (0x4b1756). Further fail-fast
sites exist during chrome setup at 0xf1910. Manager 2 explicitly returns
0x8007139f before factory resolution at 0x4a28e3. No feature branch was
observed running. The documented GamingOverlay destruction crash is separate.

The FrameFactory table at 0x7a1510 points to CreateFrameWithWrapper
(0xf2c40). Initialization at 0x2ed4cf requests CLSID DDC05A5A, IID A914F499.
The local x64 class registration resolves to ApplicationFrame.dll (CodeView
63CC48559FE197C69FBFCB62A1C12E0C1, SHA-256 pinned in the watcher).
Its manager table at 0x76170 leads through CreateFrame (0x3c7b0) to
CreateInstanceOnNewThread (call 0x7923). CApplicationFrame creates an
ApplicationFrameWindow using CreateWindowInBandEx with band **1**, flags 3
(0x1b3fd) and reports last error on null (0x1b4fa). This differs from the
[band 12 IAM case](../application-manager-startup.md). There is no evidence
for extending the existing band adaptation to this call.

A future isolated failure needs the first symbolized caller above WIL, its
HRESULT and the lifecycle phase, correlated to a single gesture or idle
control. Keep raw dumps and private data out of reports. No production
adapter can be validated while the common receiver remains unavailable.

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
(public value 3) and Clipboard (5). [CoreInputView](https://learn.microsoft.com/en-us/uwp/api/windows.ui.viewmanagement.core.coreinputview)
is acquired for the current view or a UIContext. Neither overload takes
the foreground window of an unrelated process.

On 26H2 the matching Windows.UI.Core.TextInput PDB is
4626A6DD4F49754AEDBC53574B9200C51. TryShowWithKind at 0xcba20 obtains
the current host (0xcba79). The notification branch checks capability or
app focus (0xcbb22) and sets the result byte after publishing (0xcbb85).
That byte cannot establish receipt. In PC shell, when a request reaches
TabTipAdapter::OnInputPaneTryShowRequested and passes policy, public
kind 3 maps to view 2 at 0x4d4e13 and kind 5 to view 3 at 0x4d4e03.
Emoji calls OnShellRequestedStateChange at 0x4d4f47. Clipboard takes
the other branch at 0x4d4e9f through table 0x788560 + 0x18 to
OnShellRequestedShow, which checks EnsureInputAppIsReady at 0x4d66f9.
Both still use the adapter in this path. Neither establishes a global
replacement for the Explorer handler from a background Lotus process.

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
guest marker. Use a settled Lotus desktop with unchanged component filter
and no Explorer. For the separate Explorer baseline add -ExplorerControl
and run without Lotus. Run hidden with a 25-second outer timeout,
capture stdout and exit status, and keep a disposable editor focused.

```powershell
powershell.exe -NoProfile -NonInteractive -File .\\input-ui-watch.ps1 -Trial Idle
```

Ready and subsequent Windows changes report counts owned by the original
shell PID. KBEM counts message-only KBEMWndClass windows and Frames counts
top-level ApplicationFrameWindow windows. Minus one means an enumeration
race or cap. A zero sample cannot rule out another manager, a short-lived
window or a frame in another process. An increase cannot identify a picker.
Only fixed class names and process IDs are used for counting.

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

## Query-only guest comparison

The separate [emoji-service.ps1](../../scripts/diagnostics/lotus-lab/emoji-service.ps1)
uses CoCreateInstance and is outside the passive check. Use the same two
offline disposable configurations, one fresh x64 Windows PowerShell STA per
query as the interactive LOTUSLAB tester and an external 15-second timeout.
Record shell owner and process identities before and after each operation.

```powershell
powershell.exe -NoProfile -STA -NonInteractive -File .\emoji-service.ps1
```

The default Keyboard check requests the exact Explorer pair. For independent
controls append -Check Monitor (known service), -Check Frame (shared factory)
or -Check Identity (keyboard SID with IUnknown). A positive Identity with a
failed Keyboard would direct attention to the specific interface. Compare
each against Explorer first. Use other checks in the table only to localize
a specific failure. Private dependencies may be accessible only in-process.
The probe releases the result without invoking a feature. Read the HRESULT
in stdout even on exit 0. End the trial on an unavailable provider, failed
query, timeout or process change. Never advance to activation on a miss.

The 26H2 probe is query-only. The old activation experiment was retired.
