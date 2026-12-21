# Can the Lotus dock use Windows application views?

21 December 2026 · x64 · Lotus `d4c03a66d8d021b586275baebd5a66b1ab0edc3e`

**Keep the dock tracker.** Explorer's task band consumes Windows views for
specific decisions, especially virtual desktop inclusion. It also handles
window creation, destruction, activation, matching and attention itself.
The Windows collection is real, has classic and hosted producers, and has
live consumers in the design of the shell. **Population and freshness in a
recurring Lotus 26H2 session are unverified.** The dock has no existing
collection subscription, snapshot or supported enumeration contract.

The best next measurement is a paired, documented desktop query on known
fixture windows, followed by a real Snap Assist choice. On these bytes a
failed view lookup can produce **success and true** from
`IsWindowOnCurrentVirtualDesktop`. The sibling `GetWindowDesktopId`
propagates the lookup error. This difference makes the second call much
more informative. Neither certifies the complete collection.

## Evidence boundary and reproduction

**Static observations** below refer to local files on a machine reporting
26H2, 26300.10253 (CurrentVersion registry values). The repository's
[port baseline](windows-26h2.md) is 26300.10251. File versions and OS
servicing numbers differ. Use the hashes, even when repeating on 26H2.
No live process, shell, private interface, guest, build or session was used
for this investigation. No claims about which branches executed at sign-in.

| Image under Windows | Embedded file version | CodeView symbol key | SHA-256 |
| --- | --- | --- | --- |
| explorer.exe | 10.0.26100.8875 | `06F7DA195EDB38AC371D37E9884D086B1` | `D01D48A0FA6FA89FA408B1927EEE1C3793ECF75B13E2C35C4DC2E5FA043AC3D5` |
| System32/Taskbar.dll | 10.0.10011.16384 | `786A3A161D8FA48D74B7D7EE48508A9D1` | `479688851A51BF02C208F60DF97EF2C4A4001FE4020A3B6E1B73186DFD6EAF0B` |
| System32/twinui.pcshell.dll | 10.0.26100.9278 | `21EBF8C7535EEFCFFBA43869628C0C281` | `9F86CDEA28FAB3AB287EBC93EA70F4E9BFFFE44095B14FC29E973E48F857C00E` |

1. Use Get-FileHash and the PE debug directory (e.g. llvm-readobj
   --coff-debug-directory). Retrieve the corresponding
   [Microsoft symbols](https://learn.microsoft.com/en-us/windows-hardware/drivers/debugger/microsoft-public-symbols)
   from `https://msdl.microsoft.com/download/symbols/<pdb>/<key>/<pdb>`
   using explorer.pdb, Taskbar.pdb and twinui.pcshell.pdb respectively.
   Match RSDS GUID to PDB stream 1 and age to **DBI stream 3 +8**.
   DBI age is 1 for all three. Info stream ages are 3, 3, 2.
2. Map S_PUB32 segment (one-based PE section) and offset to RVA, retain
   aliases, and inspect x64 bytes at image base plus RVA. I used pefile,
   the public record stream indexed by DBI and Capstone. All addresses
   below are hexadecimal RVAs within the named image. For indirect calls
   follow the loaded vtable offset before CFG dispatch, including any
   guarded comparison against a known function. For callbacks follow the
   constructor's RIP-relative table address and the relocated code pointer.
   A shared thunk or nearest public name alone cannot identify a call.
3. In particular search for the little-endian GUID
   `1841C6D7-4F9D-42C0-AF41-8747538F10E5` and RIP-relative references.
   The GUID is at Taskbar `1d9340` and PC shell `7fd6b8`. Offsets in
   [earlier Snap notes](../native-snap-routing.md) belong to another image.
   The following tables describe compiled code, with no ABI stability claim.

## What Explorer consumes

**explorer.exe.** CTray::_StartImmersiveShellAndTaskbar at `101460`
tail-jumps to _StartImmersiveShell at `85888`. GetImmersiveShellServiceProvider
at `26e44` calls EnsureImmersiveShellPointer at `26e90`. The important
collection consumer is in **Taskbar.dll**. Searching the executable alone
misses it. These entry points do not establish startup timing.

* CTaskBand::Exec loads the collection GUID as both service and IID
  (`2262e–2263f`), then moves on to another query without checking that
  result there. ApplicationViewHelpers::GetViewForApplication independently
  calls IUnknown_QueryService at `8f3cf`, checks failure and uses +38
  at `8f408` to resolve an immersive application.
* CTaskBand::_UpdateVirtualDesktopInclusion (`75a74`) skips a null
  collection, calls +18 at `75acf`, checks HRESULT, iterates an
  ObjectArrayAdapter of IApplicationView (`75b2c–75c2e`) and calls
  _ViewVirtualDesktopChanged at `75c0c`. The latter calls
  _MatchApplicationView at `75ec0`, tests visibility against desktop
  objects (+18, `75f49`), compares task state (`75f6f–75f77`) and has
  a changed-state path through GetTaskGroupTaskItemIdentities (`76051`).
  CTaskItem::IsVisibleOnCurrentVirtualDesktop (`68930`) delegates or
  reads a byte at +dc, written by SetVisibleOnCurrentVirtualDesktop
  (`14fed0`). See also ViewVirtualDesktopChanged (`546f0`) and
  CurrentVirtualDesktopChanged/Animated (`11e160/11e190`).
* Matching crosses models. _MatchApplicationView (`760c4`) tests
  interfaces beginning F3527610 and D8B456D0 (`76121/761d2`).
  Paths include _IsImmersiveAppWindow and CTaskGroup::DoesWindowMatch
  (`76289/76315`) or _MatchApp (`7622c`). The result concerns task
  groups and items already tracked. A collection row is insufficient to
  determine the button or the grouping key.
* Separately, CTaskBand::_HandleShellHook (`44100`) contains _MatchWindow
  (`4420e`), _HandleOtherWindowDestroyed (`44328`), _OnWindowActivated
  (`443fd`), ShowFlashing (`4440a`) and _HandleOtherWindowCreated
  (`444c5`). See ShouldAddWindowToTrayHelper (`45794`), ShouldAddWindowToTray
  (`45848`) and _ProcessWindowDestroyed (`664b4`). This is positive
  evidence for separate window bookkeeping. I did not establish every
  task-band input or the complete preference logic for all desktops.

## How Windows builds and consults views

All RVAs in this section are **twinui.pcshell.dll**. The numbers 4, 6
and 44 in the [catalogue](../windows-shell-components.md) are component
indices, independent of COM method numbers.

**Dependencies.** CShellSnapComponent::SubscribeToServices queries the
collection at `6146c3–6146d3` and returns failure on the negative path
through `6146f9`. CApplicationViewManager::SubscribeToServices requests
IID_IImmersiveApplicationManager as service with interface A63390E7…
at `338101–338115` and checks failure at `33811c–338138`. Conversely
CApplicationManager::SubscribeToServices references the collection at
`57572`. Publication and subscription are distinct phases. This is a
cooperating service graph. Successful activation cannot be inferred from resolving
one service. Collection references also occur in the MTV provider startup
(`151d9d/152a74`) and CVirtualDesktopComponent subscription (`5ae27c`).

**Collection layout.** At `7a23f8` the manager's chained collection
management table has the following prefix after IUnknown. The service
interface does not thereby grant access to management operations.

| Byte offset | Public names in order | Consequence |
| --- | --- | --- |
| +18, +20, +28 | GetViews, GetViewsByZOrder, GetViewsByAppUserModelId | Separate general, ordered and grouped queries |
| +30, +38, +40 | GetViewForHwnd, GetViewForApplication, GetViewForAppUserModelId | Distinct keys with different multiplicities |
| +48, +50, +58 | GetViewInFocus, TryGetLastActiveVisibleView, RefreshCollection | Focus, recency and refresh differ |
| +60, +68 | RegisterForApplicationViewChanges, UnregisterForApplicationViewChanges | An internal listener mechanism exists |
| +70 through +a8 | AddWin32ApplicationView, AddWinRTApplicationView, AddApplicationView, RemoveApplicationView, SetViewInFocus, SetViewPendingFocus, HandleWindowReplaced, RaiseApplicationViewChanged | Producer-side operations on the extended table |

### Creation, removal and changes

1. CApplicationManager::OnShellHookMessage (`272b0`) calls
   _AnalyzeShellNotification at `27533`. Analysis includes ghost, shell
   frame, band, modern and shell-managed checks (`28bdb–28c47`), tray
   style, visible root owner and application ID (`28e05–28ff3`). Follow
   the **analyzed** code at `27553`. Value 11 hex reaches
   _HandleWindowCreation (`27b8d`), 13/17 can reach _HandleActivation2
   (`27a40`), 14 reaches _HandleMonitorChanged (`27b9f`). Values 19/1c,
   1a/1d and 1b/1e have owned, unowned and owner-change paths
   (`27c4c/27b7b/27de0`). Do not assume a one-to-one wire encoding.
2. _HandleWindowCreation calls CClassicWindowManager::HandleCreation at
   `1d38e`. That path checks existing HWND, owner, tray and visibility
   (`83b89/83c3d/83ee0/83f21`), then CClassicWindow::ShouldHaveAppView
   (`83f79`, internal state flags at `84560`). The true path reaches
   `83fb2 → 85514 → 1ea11c`, with SHTaskPoolQueueTask at `1ea15f`.
   The object constructed at `1ea1a4` gets table `794e90` at `1ea216`.
   Its +18 thunk `2440a0 → d26b4` constructs CClassicWindowExternal,
   calls AddWin32ApplicationView on the matched fast path (`d27d2`)
   and SetApplicationView (`d27fc`). The manager initializes the
   CWin32ApplicationView at `d2c32`, takes an exclusive lock and raises
   change kind 0 at `d2cf0`. There is a real asynchronous boundary.
3. _HandleDestructionOrHide (`178360`) can change type, recompute owners
   or remove a view (`178741/17880d`). _ChangeWindowType (`845ac`)
   also checks removal, ShouldHaveAppView and ShouldShowInSwitchers.
   CClassicWindowManager::RemoveApplicationView (`855a4`) reaches
   `1788e4`, table `7914b0` at `178999`, queue at `1789bb`, +18 thunk
   `21be00 → d30b8`. It fetches the associated view, calls the manager's
   RemoveApplicationView (`d3130`) and conditionally clears the classic
   association (`d3135–d3157`). The manager locks, compacts storage
   (`d3274`) and has a kind 1 notification path (`d32e8`).
   HandleWindowReplaced (`cfbd0`) separately consults GetThumbnailWindow
   and raises a change. A hide, removal, replacement and process exit
   cannot be treated as interchangeable events.
4. For hosted apps, WindowEventDispatcher has WindowAdded/Removed
   (`44ec50/44f5c0`), wrapper caching, HandleFrameWindowChange (`449bb0`)
   and RecoverViews (`44bab0`). IAM's _HandleViewEvent dispatches
   _HandleViewCreation and _HandleTaskWindowDestruction (`12c4d3/12c512`).
   _RecoverApplicationViews calls the former at `22a09d`. Creation can
   create an immersive app and add a view to a group (`d8f55/d9195`).
   _HandleCreation_EnsureApplicationView consults GetViewForApplication
   (`e4962`) and has a waiter (`e4a98`). AddWinRTApplicationView
   constructs and initializes CWinRTApplicationView (`e28de/e292f`)
   then calls _AddApplicationView (`e2987`, change at `d2aed`).
   Destruction searches by task window and can remove a window from
   a group (`12c9d5/12cac9`). The complete asynchronous handoff and
   exact last-frame retirement rule remain unresolved.

Registration at `18bfb0`, unregistration at `1aff40`, RaiseApplicationViewChanged
at `29ea0` and FlushChangeNotifications at `337820` establish a change
mechanism. They give no supported ordering, initial replay, cross-process
marshalling, retry or shutdown guarantees. The class named CAppViewManager
and the WindowEventDispatcher also have their own methods. Matching a
substring such as “view” does not identify this collection.

### Snapshot, identity, liveness and focus

* GetViews (`5c9d0`) creates a CEnumerableObjectCollection, locks shared,
  walks +190/+198 storage, adds references, releases the lock and calls
  RefreshCollection at `5caea` **after copying**. Its result is not
  checked before returning the array. GetViewsByZOrder (`1b5e90`)
  itself calls EnumWindows (`1b5f0e`, callback `28d530 → 2fa174`,
  IsEqualByHwnd at `2fa1be`) then refreshes. Neither proves an atomic
  current window list. Even the apparent read paths can initiate work.
* GetViewForHwnd (`34330`) scans under a shared lock. It considers
  different interfaces and an immersive ContainsWindow path (`346df`).
  The null result returns `0x8002802b` at `34613–34637`. See also
  IsEqualByHwnd (`34870`, ContainsWindow at `34b54`). A view can
  encompass multiple native windows. An HWND need not resolve.
* GetViewForAppUserModelId (`24b2a0`) walks until a first match,
  reads +88, calls CompareStringOrdinal with ignore-case set (`24b34d`)
  and returns the selected reference or `0x8002802b` (`24b393`).
  GetViewsByAppUserModelId (`244040`) is separate. Two documents with
  the same identity need independent action targets.
* Compare the classic and WinRT view tables at `785ca0/788f28`.
  Thumbnail HWND (+48), visibility (+58), cloak setter (+60), AUMID
  (+88), last activation (+b8), virtual desktop ID (+c8) and switcher
  inclusion (+d8) are separate. Classic GetVisibility calls
  DwmGetWindowAttribute with attribute 14 and tests for zero
  (`29350–293af`). WinRT GetVisibility delegates (`1f82a0`), and
  GetThumbnailWindow jumps to v_GetNativeWindow (`2f2540 → 1f6cf0`).
  Classic GetShowInSwitchers also checks popup, visibility and enabled
  state on some paths (`838b0–83a2e`). A COM reference protects the
  object lifetime. It cannot guarantee attached content or a live HWND.
* GetViewInFocus (`89ce0`) reads a locked reference at +1b0 and
  rejects null or bit 0 set at +1b8 with `0x80070490`. SetViewInFocus
  and SetViewInFocusHelper have change paths (`1a4d04/1a4d54`,
  `1a395b/1a3992`). This is maintained state. In CShellSnapComponent,
  ToggleSnapFlyout calls +48 (`61503d`) before GetWindowForView,
  CanSnapWindow and ShowFlyoutAsync. OnHotkey instead starts with
  GetForegroundWindow (`245cf1`) then checks +30 (`245d59`). A
  foreground event does not guarantee view focus or interactive content.

### Desktop visibility and the two public probes

CVirtualDesktopVisibilityPolicy::IsVisible (`33740`) has branches for
GetShowInSwitchers, IsAppBarView, IsInHighZOrderBand, desktop GetID and
view +c8 (`3379b/337e0/3380a/3384d/338c7`). CVirtualDesktop::IsViewVisible
calls it at `c43d5`. Comparing two GUIDs alone misses policy. I did not
establish every pinned, remote or monitor-specific exception.

CSnapAssistControllerBase::_SnapAssistTriggered calls _CollectItemsForSnapAssist
(`61a710`). The latter calls GetViews (+18 at `1ad3ce`) and
_ShouldShowViewInSnapAssist (`1ad4e2`). That predicate tests exclusions
before IsSnappableWindow (`1ad699`). The latter can obtain the current
desktop (`ceb85`), check resize/maximize, test desktop visibility
(`cea86`, false rejected at `ceb5a`), input and switcher/owner policy
(`cead0/ceb09/cebc5`). A missing desktop or failed visibility query
can continue to other tests. The trigger can construct a filtered
collection and show Assist (`61a76d/61a8b4`). A selectable thumbnail
is meaningful positive evidence for that candidate. An omitted window
alone does not establish a collection miss.

The two **VirtualDesktopsApi** implementations make a useful distinction.
These details apply to this provider, with no promise that COM activation
will reach it from a replacement shell.

| Condition | IsWindowOnCurrentVirtualDesktop, `34040` | GetWindowDesktopId, `168cf0` |
| --- | --- | --- |
| Missing collection field +60 | Error `0x8007139f` at `34265` | Same at `168de6` |
| Non-null HWND, lookup fails | +30 fast path scans using IsEqualByHwnd at `340e1`. Negative result at `34121` goes to `34192`, writes TRUE, returns S_OK at `341c8` | +30 calls GetViewForHwnd at `168d62` or indirect equivalent. Failure at `168d69` returns the HRESULT at `168d9d` |
| Lookup succeeds | Obtains current desktop, can call visibility policy at `34214` | Calls view +c8 at `168dbe` and checks the result |

Record both HRESULTs. Ignore out parameters on error. A successful
desktop ID from this implementation supports an individual mapping at
sample time. It gives neither the view's identity nor general access to
the list. A failed ID query can also come from the getter or provider.
An off-desktop positive control is crucial to detecting an always-true
membership result.

## What Lotus actually owns

**Source observations at the revision above.** Paths below are relative
to the repository. The recurring route differs from the isolated component
probe and ordinary daily sign-in.

| Owner | Source and responsibility |
| --- | --- |
| Supervisor | [Session::begin](../../shell/app/src/supervisor/session.rs#L61) selects DesktopChild when recurring native mode obtains a Windows desktop, otherwise Local via begin_desktop. [Dock::start](../../shell/app/src/supervisor/dock.rs#L44) launches a separate payload with `--standalone-shell`. first_frame, poll, desktop_changed, tick and finish govern distinct lifetimes. |
| Shell owner | [view_process.rs](../../windows/native/src/desktop/host/view_process.rs) supervises the [browser child](../../windows/native/src/desktop/host/desktop_view.rs). [controller.rs](../../windows/native/src/desktop/host/controller.rs#L61) runs the verified embedded host on an STA in the child or locally in the supervisor. [host.rs](../../vendor/nickel-uwu/src/host.rs#L269) reserves Win+Z and enables automatic presentation. The existing band adaptation and [symbol-checked builder](../../vendor/nickel-uwu/src/controller.rs#L22) remain part of startup. Windows chooses components with the touch keyboard exclusion. A catalogue entry is not an execution log. |
| Dock to shell owner | [minimize.rs](../../windows/native/src/desktop/notification_area/minimize.rs#L32) obtains taskman/shell-hook registration. [notification_area.rs](../../windows/native/src/desktop/notification_area.rs#L348) passes selected events to [owned_shell and forward_view_event](../../windows/native/src/desktop/host.rs#L207). The shell PID must be the supervisor or recognized child. The Lotus.ViewEventReceiver property must point to a window with the same PID as the shell. The dock posts a registered message carrying code and window value. The subject may already have died. |
| Controller STA | [Host pump](../../vendor/nickel-uwu/src/host.rs#L526) obtains the shell-hook service, publishes the receiver if possible, then signals ready even when disabled. [is_view_event](../../vendor/nickel-uwu/src/host.rs#L973) allows only `0x11..=0x18, 0x23, 0x24, 0x26`. post_lifecycle dispatches to the shell-hook service. The sender discards the post result and the pump does not use the downstream HRESULT to validate state. This is one-way input, with no acknowledgement, snapshot or return feed for the dock. |
| External health client | [ServiceCheck](../../shell/app/src/supervisor/session/service_check.rs) runs [check_native_services](../../windows/native/src/desktop/host/native_trial.rs#L149). Positive matching monitor counts and capture item sizes establish neither view service availability nor population, focus or subscription. [Isolated Snap probe](../../windows/native/src/desktop/host/native_trial/snap.rs#L287) expects a dependency failure in a different configuration. |

**A concrete gap to test.** The forwarded set excludes ordinary public
create/destroy/activation codes and the numeric owner-change cases seen
after IAM analysis above. Analysis can translate inputs and Windows can
have other sources. That difference warrants an owner-transition and
dock-restart test. It does not prove loss or justify broadening the relay.
The dock can be absent while its controller survives.

**Existing private consumer.** [AutoPresent](../../vendor/nickel-uwu/src/auto_present.rs#L114)
obtains the local-server shell provider on the host STA, queries the
collection and uses the singular AUMID method, then SetCloak on the view.
The [recovery path](../../vendor/nickel-uwu/src/auto_present.rs#L591)
checks discovery, visibility, layout, attachment and ambiguity before
uncloaking. That path mutates presentation and only runs under particular
conditions. Its local uniqueness checks cannot prove collection uniqueness.
The [Settings switch helper](../../vendor/nickel-uwu/src/host.rs#L894)
is another targeted operation. Neither is a read-only observer. A working
hosted app could bypass the lookup if no cloak repair was needed.

**Dock's independent model.** [Worker refresh](../../windows/native/src/applications/window_tracker.rs#L560)
applies retirement evidence, enumerates, assigns incarnations, suppresses
stale targets and hydrates identity. [Events](../../windows/native/src/applications/window_tracker/events.rs#L20)
cover foreground, destroy, show, hide, location and name with out-of-context
hooks, a message loop and periodic reconciliation. [Enumeration](../../windows/native/src/applications/window_tracker/enumeration.rs#L74)
uses process creation time, thread and hosted content. For ApplicationFrameHost
it retains the frame target and records a direct cross-process CoreWindow
child and PID. That test can miss a detached or differently nested client.
The [filter](../../windows/native/src/applications/window_tracker/enumeration.rs#L186)
checks visibility, root, owner, tool/app styles and class, excludes every
known nonzero cloak and allows failed cloak reads. No explicit public
virtual desktop membership query was found in this path.

[Window properties](../../windows/native/src/applications/identity.rs#L56)
and [catalogue resolution](../../windows/native/src/applications/catalog/resolver.rs)
feed the [local ApplicationView](../../shell/app/src/applications.rs#L26)
and [refresh](../../shell/app/src/applications/refresh.rs). This Rust
snapshot serves [dock](../../shell/app/src/features/dock.rs) and
[switcher](../../shell/app/src/features/switcher.rs). It contains no
Windows view reference. [Foreground/fullscreen](../../windows/native/src/applications/window_tracker/foreground.rs)
and [restore targeting](../../windows/native/src/applications/activation/restore.rs)
have separate reasons to inspect real windows. [with_live_tracked_window](../../windows/native/src/applications/window_tracker.rs#L151)
checks the current key, HWND and PID before and after an operation. Even
these checks cannot eliminate all reuse races.

### Prior results and their limits

* [Earlier isolated comparison](../native-snap.md) distinguishes S_OK
  from E_NOTIMPL and publication from subscription. Neither isolated
  test demonstrated a populated Lotus collection driving Assist.
* [Embedded guest and hosted-app notes](../windows-shell-components.md#window-events-and-hosted-apps-18-december)
  record 28 events misdirected in desk18aj and 28 reaching the controller
  with S_OK in desk18ak. A later run still froze a second Settings window.
  Disabling presentation left a splash. Reattachment and a navigation
  click distinguished real content from stale pixels. The same document's
  older 26100.8875 embedded checks include visible Assist and a native
  thumbnail switcher that switched test windows. These support some
  functioning consumers historically. There is no per-window inventory
  or attribution of every result to a particular service.
* The [26H2 guest report](windows-26h2.md#first-sign-in-on-enterprise-evaluation)
  tested ordinary daily permission only. The [IAM audit](../application-manager-startup.md)
  describes the recurring dependency. Neither supplies the missing
  current-build runtime evidence. No inference about this user's active
  session can be made from these artifacts.

## Documented contracts and deletion decision

**Microsoft guarantees and limits**, distinct from the implementation
observations above.

* [EnumWindows](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-enumwindows)
  covers desktop-app top-level windows on Windows 8 and later.
  [SetWinEventHook](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-setwineventhook)
  supports queued out-of-context events with a pumping thread. Reentrancy
  matters. These are useful for snapshot plus invalidation. They do not
  promise every hosted application view. Microsoft expressly cautions
  against general reliance on [RegisterShellHookWindow](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-registershellhookwindow).
* [GetWindowDesktopId](https://learn.microsoft.com/en-us/windows/win32/api/shobjidl_core/nf-shobjidl_core-ivirtualdesktopmanager-getwindowdesktopid)
  reports the desktop hosting a top-level HWND.
  [IsWindowOnCurrentVirtualDesktop](https://learn.microsoft.com/en-us/windows/win32/api/shobjidl_core/nf-shobjidl_core-ivirtualdesktopmanager-iswindowoncurrentvirtualdesktop)
  answers current membership. Neither documents collection-population
  semantics, enumeration, change delivery or standalone provider startup.
  [DWM cloak flags](https://learn.microsoft.com/en-us/windows/win32/api/dwmapi/ne-dwmapi-dwmwindowattribute)
  distinguish app, shell and inherited cloak. A shell cloak alone does
  not establish the desktop. Preserve the distinction between unknown
  membership, hidden content, minimized windows and an off-desktop window.
* [SHGetPropertyStoreForWindow](https://learn.microsoft.com/en-us/windows/win32/api/shellapi/nf-shellapi-shgetpropertystoreforwindow)
  exposes window properties. [AppUserModelID rules](https://learn.microsoft.com/en-us/windows/win32/shell/appids)
  allow window-level overrides of process identity. [IsWindow](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-iswindow)
  explicitly warns about recycled handles. [ITaskbarList](https://learn.microsoft.com/en-us/windows/win32/api/shobjidl_core/nn-shobjidl_core-itaskbarlist)
  supplies taskbar operations to callers, with no readback of Explorer's
  task inventory. No documented general shell-view enumeration and
  notification substitute was identified among these contracts.

**Recommendation and inference.** No complete tracking subsystem is
safe to delete on this evidence. The narrow opportunity is to replace a
desktop-membership guess with supported per-HWND queries when available,
keeping cloak as a separate presentation signal. There is no existing
desktop enumeration subsystem here to remove. If measurements later show
reliable membership and notifications, reduce redundant full sweeps or
identity retries selectively, retaining initial enumeration, reconciliation
after gaps and a fallback for sessions without the controller. A private
collection would itself require compatibility checks, owner-generation
tracking, a disconnected state and resynchronization. An owner-side
snapshot, if ever justified, should send immutable observations with an
epoch and sequence, never raw interface pointers. Keep task eligibility,
grouping, pins, hosted repair, attention, action validation and foreground
handling independent. Removing the dock's event relay could starve the
very producer intended to replace it.

## Minimal discriminating checks for a future authorized run

No tests below were run. Use matched images and synthetic fixtures only.
Compare an Explorer reference and recurring Lotus with the same display
and desktop settings. Record owner mode, relative times, anonymous fixture
IDs, HRESULTs and equality of desktop IDs, never titles, account data or
screenshots of unrelated windows. No private invocation is needed.

1. **Presence versus a permissive answer.** Sample two ordinary resizable
   windows A and B, same AUMID, one already present when tracking begins
   and one created later. Record both documented queries at first sight
   and after settling, alongside WinEvents, cloak flags and foreground.
   Include a known off-desktop window where available. Distinguish COM
   activation failure, missing provider, per-HWND miss, transient lag and
   success. True alone earns no mapping credit. Require repeatable ID
   success and the negative membership control for desktop filtering.
2. **Usable consumer versus lookup alone.** Arrange A by normal edge
   drag, verify B appears in Assist, choose it and confirm resulting
   placement, focus and input. Reverse A and B. Close and recreate B,
   change owner on a fixture, then check the stale item disappears and
   the new target alone responds. Do not use the reserved Win+Z shortcut.
   Successful placement alone is weaker than selection. If lookups work
   but Assist omits B, first compare eligibility and the Explorer control.
3. **Hosted content and recovery.** Repeat with a synthetic hosted frame,
   minimize and restore, verify child attachment and an actual content
   response, then repeat across a planned dock restart with a surviving
   controller and fixture churn during the gap. Compare the old and new
   dock inventories, both public queries and Assist after settling.
   Observe a local fallback separately if available. Without that run,
   leave fallback coverage unknown. If desktop switching or a fixture is
   unavailable, report that case untested.

These checks can demonstrate specific usable mappings and expose divergence.
They cannot establish complete private enumeration, lossless notification
delivery or a supported cross-process subscription. Those remain open even
if every fixture passes.
