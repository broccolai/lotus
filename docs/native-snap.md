# Native Snap in Lotus

The recurring native sign-in starts the embedded Windows controller on a dedicated STA before the wallpaper and dock. The dock forwards window lifecycle events to its own supervisor. Windows handles edge drags, layout selection and arrow placement. Lotus keeps Win+D, Win+E and Win+Shift+S. The old tiler is preserved locally on `archive/standalone-custom-tiler` at `d65c012`.

This is an experimental local build. It uses a process-local compatibility change in the supervisor and private Windows interfaces. It requires the exact Windows binaries verified in `host/verified.rs` and `native_trial.rs`, plus the two matching PDBs under `%LOCALAPPDATA%\Lotus\native-symbols\<pdb>\<key>\<pdb>`. The resolver checks their digests in memory. It never downloads files during sign-in. A build mismatch can leave ordinary Lotus without Snap. Early startup failure retains Explorer recovery.

Win+Z is reserved and intentionally ignored because opening its XAML flyout crashed the guest shell. Maximize hover has no verified picker. The seven-component diagnostics and the older results below describe separate experiments.

## Historical dependency check

See the [dependency tree and test order](native-snap-tree.md) for the services behind each path.

## What the Windows controller supplies to Snap

The 17 December investigation used 26100.8875 binaries. The previous probe matched the expected failure during cleanup reporting. Windows itself checks for success. A zero process exit from that probe only confirms the diagnostic reached its expected endpoint.

### Direct requests from slot 44

The successful path through `CShellSnapComponent::SubscribeToServices` contains 14 checked provider calls plus two conditional calls. They are not 16 distinct components. Counts exclude calls inside helpers and queries on objects the method already holds.

| Provider | What Snap obtains | Call RVAs |
| --- | --- | --- |
| 6 | Application view collection | 2698f3 |
| 3 | Monitor manager and monitor notifications | 26994b, 269f41 |
| 17 | Shell settings cache | 2699a3 |
| 45 and 137 | Tablet mode controller and positioner manager when the RLTM feature branch takes this path | 269a07, 269ac3 |
| 80 | Multitasking view provider for Assist | 269a5f |
| 10 | Window management events, then a second interface on that object | 269b28, interface query 269d1a |
| 0 | Arrangement, windowing, tablet-mode and presentation operations | 269b8d, 269bf2, 269c57, 269cbc |
| 1 and 5 | Window messages and raw input | 269d83, 269dec |
| 115 | View presentation mediator | 269ef3 |
| 2 | Shell hook service | 26a069 |

### Subscription and the site

The Windows controller subscribes a component, then queries it for [IObjectWithSite](https://learn.microsoft.com/en-us/windows/win32/api/ocidl/nn-ocidl-iobjectwithsite) and supplies its provider before delayed initialization. See Windows.ImmersiveShell.ServiceProvider.dll at 4cbe, 499d and 4d3b. Cleanup clears the site at 41a7. Passing a provider into PublishServices and SubscribeToServices alone left Snap's site empty in the manual probe.

During delayed initialization Snap retrieves its site twice. It tolerates a missing virtual desktop manager at 269284. It checks the visibility notification service AF6EEC2F from slot 6 at 2692d3. With no site, the installed SHCore implementation of IUnknown_QueryService returns E_NOTIMPL without invoking the provider. That explains why a missing-service trace can be empty.

Two disposable inactive-desktop runs with only 6 and 44 published confirmed that the visibility lookup succeeded directly, failed through the absent site, succeeded after attaching the same provider, then failed again after detachment. One run used the normal tracing wrapper. Neither subscribed to input or invoked delayed initialization.

### Full guest comparison on 17 December

A single offline VM boot ran two processes from the same guest-only build, each on a fresh inactive desktop with 1/1 monitor. Both used the same 15 publications. The first left Snap without a site. The second attached the tracing provider between Snap subscription and completion, checked COM identity and detached it before teardown.

| Probe result | Original | With site |
| --- | --- | --- |
| Snap subscription | S_OK | S_OK |
| Virtual desktop manager via site | No request logged | E_NOINTERFACE, tolerated |
| Visibility notifications via site | No request logged | S_OK |
| Snap delayed initialization | E_NOTIMPL | S_OK |
| Application View Manager subscription | E_NOINTERFACE | E_NOINTERFACE |
| Successful unsubscribe / shutdown | 9 / 15 | 9 / 15 |

The missing site explains the observed difference in Snap completion. Both runs still failed the same request for application presentation from slot 4. No picker, hotkey ownership, working view collection, placement or Assist was tested. Check for `snap complete with site HRESULT(0x00000000)` in the corrected debug diagnostic on LOTUSLAB with the guest-only marker. Outside the guest, the original unsited control remains in place. Neither path changes sign-in.

## Running the diagnostic

Build with `cargo build --locked -p lotus-app --bin lotus-shell` and run `target\debug\lotus-shell.exe --check-native-snap` as a separate disposable process. Release builds omit this command. Inspect `shell.snap_probe` for that PID in `%LOCALAPPDATA%\Lotus\logs\lotus.log`. The probe also writes to redirected stderr. A successful diagnostic means the known blocker was reproduced and cleanup succeeded. Unexpected success of the view manager needs investigation and does not enable anything.

The worker attaches to a newly named desktop before creating its STA, dispatcher or windows. It compares desktop names with the input desktop and checks that its own thread owns the private shell window. It never switches desktops. It uses a local service provider and the existing monitor wrapper. It does not start the Microsoft controller, create Immersive Application Manager, subscribe Multitasking View, subscribe Raw Input or Shell Hook services, or change sign-in configuration. Keep this check out of the supervisor. A private Windows component can terminate the calling process.

## Standalone comparison, 17 December 2026

The isolated probe and the interactive desktop answer different questions.
On an offline Windows 11 Enterprise LTSC evaluation guest, attaching the service
site before Snap completion changed E_NOTIMPL to S_OK with no Explorer process.
Both runs failed Application View Manager subscription with E_NOINTERFACE.
The probe detached the site and shut down on its own desktop. No gestures were
sent to that instance.

The interactive comparison used two ordinary captioned windows at 800 × 1280
and 96 DPI. Both Lotus runs used the seven-service shell without a resident Snap
component. The second run also verified the keyboard worker was skipped in the
same dock process that logged the tiler exclusion.

| Gesture | Explorer | Lotus without tiler | Lotus without tiler or keyboard worker |
| --- | --- | --- | --- |
| Win+Z | Layout picker | No picker | No picker |
| Maximize hover | Layout picker | Tooltip only | Tooltip only |
| Win+Alt+Down | Lower half and Assist | Unchanged | Unchanged |

Explorer arranged the window at (0, 616)–(800, 1232). The Lotus work area ended
at y = 1216, so its expected lower half began at y = 608. The window stayed at
(107, 76)–(693, 449) and IsWindowArranged returned false in both Lotus runs.
Disabling Lotus input alone did not restore the picker or shortcut.

Window arranging, dock moving and snap sizing were enabled in both shells.
SPI_GETMOUSEDOCKTHRESHOLD differed across all four samples per shell, including
before rotation and after restoring landscape. Explorer reported 64 and Lotus
reported 1. This setting concerns mouse dragging only.

With both Lotus handlers off, a caption drag reached (0, 910) in portrait
at threshold 1 without a preview or arranged window. In run `171410407129Z`
the guest setter returned success for 64, but the getter still returned 1.
The operator skipped the second drag and verified restoration to 1.
The effect of matching Explorer's threshold remains unknown.

Lab evidence under `results/snap-site-20261217T*/control` uses run suffixes
`162358435409Z` (Explorer gestures), `163021344334Z` (Lotus and isolated site),
`164542041349Z` (Explorer settings) and `165114814424Z` (both exclusions).

### Interactive side drag and service availability

On 17 December, the same guest fixture dragged its caption to (0, 910) on
an 800 × 1280 portrait display. A separate unelevated client queried the
session's shell provider. It released the returned interfaces without using
their methods. Each row below held for three samples with the cursor at
the edge on both sides of the query and GetGUIThreadInfo reporting the active
fixture window in a move loop before and after. This measures service lookup
during movement. It does not trace delivery to the Snap handler.

| Query or outcome | Explorer | Lotus, seven components, tiler and keyboard worker off |
| --- | --- | --- |
| Shell provider and monitor lookup | S_OK | S_OK |
| Application view collection and visibility notifications | S_OK | E_NOTIMPL |
| Application presentation and window management events | 0x80040155 | E_NOTIMPL |
| Release | Arranged at (0, 616)–(800, 1232), Assist visible | Unarranged at (−194, 888)–(392, 1261), no preview or Assist |

The working Explorer control also failed the two external interface lookups
with 0x80040155, so these cannot establish whether a receiver is registered.
The view and visibility results identify a real availability difference. The
seven-service selection omits the view manager and Snap. The isolated site
test above published both, but its view manager failed subscription. Neither
experiment demonstrates a populated collection with a live Snap consumer.
The work areas and mouse thresholds still differed. No setting was written
by this comparison.

Evidence under the same lab root uses `172310796994Z` (Explorer),
`172629916808Z` (staging) and `173043032303Z` (Lotus). Compare the DELIVERY
records in serial.log with the cursor samples, held images and release frames.
Require a working view provider in the interactive session before repeating
the gestures. A successful monitor lookup or isolated initialization alone
does not meet that condition.

## Original probe evidence on the inspected machine

Both twinui DLLs reported 10.0.26100.8875. The probe requires the same registration and SHA-256 checks as the limited trial plus the additional registered classes in [classes.rs](../crates/lotus-windows/src/desktop/host/native_trial/snap/classes.rs). Two unregistered CLSIDs came from the Microsoft WRL creator maps in the installed twinui.pcshell.dll. The matching public PDB key was `06D692620003180BB9EE4DE2222CB6CF1`. The Privileged Operations Service map was at RVA 0x76bc30 and Tablet Mode Positioner Manager at 0x783b08. The Snap map at 0x7ad220 agreed with the installed CLSID. Activation uses the verified module's DllGetClassObject export. No symbol offsets are called at runtime.

1. Window messages, wrapped monitor manager, settings cache, windowing environment and monitor notifications subscribed and completed. The monitor service reported 3 objects for 3 Win32 displays. Acrylic was excluded.
2. The ten additional components published successfully. Tablet Mode Positioner Manager, Privileged Operations Service and View Presentation Mediator each returned S_OK for subscription and completion. Some individual privileged consumer lookups failed despite the overall success.
3. Snap returned S_OK for subscription and E_NOTIMPL (0x80004001) for completion. A published service can answer a query without its event source running.
4. Application View Manager subscription returned E_NOINTERFACE (0x80004002). The trace recorded service BF63999F-7411-40DA-861C-DF72C0FFEE84 and requested interface A63390E7-2828-46FB-9AF0-FE36EAE5BAE0. The PDB identifies the service at RVA 0x7c4f40 as IID_IImmersiveApplicationManager. The diagnostic checks this exact failed request as well as the subscription result.
5. All nine successful subscriptions were reversed and all fifteen publications shut down with S_OK.

Separate inactive-desktop experiments found that Window Management Events subscribed but completion returned access denied (0x80070005). Tablet Mode Controller initially lacked IImmersiveSessionIdleDetector. Publishing that detector allowed subscription, then completion returned 0x80070490. These extra experiments are excluded from the repeatable diagnostic.

The earlier [December 15 investigation](standalone-shell.md#native-snap-investigation-december-15) recorded fatal failures in Application Manager creation and Multitasking View subscription. Those paths were not retried. A viable live trial still needs working application management, window events, the Classic Window Manager hook path, and a safe handoff of input ownership. Verify actual placement and layout UI on portrait and landscape displays before changing Lotus shortcuts or drag handling.
