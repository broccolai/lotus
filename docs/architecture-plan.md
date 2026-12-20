# Lotus shell architecture plan

Lotus started as a dock. It now manages a desktop session. The goal is for
someone changing a feature to understand that feature and its inputs without
having to understand the Windows machinery that keeps the shell running.

Based on a source review of `v2` at `e0295d7` on 20 December 2026. The examples
below describe that revision. Recheck them against the current branch before
editing. The order is a recommendation. Keep the numbers stable so a request
like “go through part 3” stays meaningful.

## Source layout after the nine passes

The paths below follow the reorganized workspace. Cargo package names and
executable names stay the same. For example, `cargo test -p lotus-search`
uses [features/search](../features/search). The portable feature owns the
query model, ranking, history, controller and scene. The shell owns the
live window, user actions and delivery of worker results.

- [Shell composition](../shell/app/src/main.rs) owns the live services.
  [Startup](../shell/app/src/startup.rs) builds them in lifetime order.
  [The supervisor](../shell/app/src/supervisor/main.rs) runs in a separate
  process so its session survives a shell restart.
- [Shared models](../shell/core/src/lib.rs) hold application identities,
  launch entries, settings and input contracts shared across crates.
  [Settings coordination](../shell/app/src/settings.rs) owns the IPC session
  and persistence. [Settings UI](../features/settings/src/main.rs) owns the
  editor and uses the [wire protocol](../shell/settings-protocol/src/lib.rs).
- [Feature adapters](../shell/app/src/features) connect each feature to live
  shell services. Status has an adapter for [observations and items](../shell/app/src/features/status/items.rs).
  The dock and separate status zones both draw those items with the same scene.
- [Presentation](../shell/app/src/presentation.rs) coordinates live frames,
  surfaces and monitor replicas. [UI primitives](../presentation/ui/src/lib.rs)
  remain portable. [Graphics](../windows/native/src/graphics/mod.rs) owns the
  native device and composition targets.
- [Windows adapters](../windows/native/src/lib.rs) group window procedures,
  input capture, desktop integration, application discovery, COM and diagnostics.
  Both shell binaries forbid unsafe Rust. Platform dependencies are checked by
  [the CI matrix](../scripts/ci/check-architecture.ps1).

## How to work through a part

**Selecting a part means investigating it, implementing the fixes in depth,
and verifying the result.** Finish the selected part and stop for review.
Leave other parts for separate requests.

1. Trace the real callers from startup or user input through state changes,
   native effects, failure handling and cleanup. Identify which behavior must
   survive and where ownership is unclear. Use the examples below as starting
   points and look for the same problem elsewhere in the selected area.
2. Capture important existing behavior with focused tests. Where a product
   decision would change visible behavior or compatibility, settle it with the
   user before building around an assumption.
3. Make coherent changes in reviewable steps. Migrate the callers and remove
   superseded paths. Follow dependencies far enough to finish the fix. Record
   unrelated discoveries under their own part.
4. Review the full diff, run the relevant checks below and update this file.
   Record what changed, evidence, remaining risks and any Windows checks still
   needed. Leave work local and unstaged unless asked otherwise.

Prefer ordinary Rust ownership, functions and enums. An abstraction should
hide a real implementation detail, enforce an invariant or eliminate repeated
decisions. Keep the existing crate boundaries where they work. Avoid a generic
plugin system, a global event bus or one enormous platform trait.

## Progress

| Part | Area | Status |
| --- | --- | --- |
| 1 | Shell ownership | Needs Windows verification |
| 2 | Settings and persistence | Needs Windows verification |
| 3 | Runtime and event processing | Needs Windows verification |
| 4 | Windows boundaries | Needs Windows verification |
| 5 | Dock and multiple monitors | Needs Windows verification |
| 6 | Application identity and resolution | Needs Windows verification |
| 7 | Presentation and graphics recovery | Needs Windows verification |
| 8 | Search and switcher | Needs Windows verification |
| 9 | General cleanup and diagnostics | Needs Windows verification |

Use **In progress**, **Needs Windows verification** or **Done** as appropriate.
Keep dated notes under the relevant part so later sessions can resume from evidence.

## 1. Shell ownership

Start with [application startup](../shell/app/src/startup.rs),
[ShellRuntime](../shell/app/src/main.rs),
[feature lifecycle](../shell/app/src/lifecycle.rs) and the
[supervisor](../shell/app/src/supervisor/event_loop.rs).

At the review revision, the dock owned the live settings while application
services, desktop services and other features lived under a host called
`auxiliary`. A feature often needed the whole dock just to read one preference.

- Identify the authoritative owner of session state, settings, tracked windows,
  application assignments, input readiness and presentation resources. Separate
  shared shell state from per-feature state and derived snapshots.
- Give consumers the narrow inputs they use. Start with a vertical example
  such as checking for updates without borrowing `DockRuntime`. Apply the
  resulting ownership rules consistently across the other consumers.
- Review `Session`, `StartupMode`, `DesktopServices` and repeated supervisor
  discovery. Keep live capability checks live. Preserve distinct preview,
  rehearsal and sign-in behavior, including profile isolation.
- Separate native parent-window requirements from logical feature ownership.
  Preserve COM destruction order, supervisor recovery, first-frame reporting
  and the stricter post-install readiness check.

**Acceptance.** Trace startup, opening Search, opening Settings and shutdown.
Each shared value has an identifiable owner. Unrelated features can read shell
preferences without navigating the dock. Hiding app icons leaves shell services
available. Verify restart and supervisor loss on Windows.

### 20 December 2026 · Implementation on v2

| Owner | Responsibility |
| --- | --- |
| [SessionProfile](../shell/core/src/session.rs) | Selects preview, rehearsal or sign-in preferences and enforces shell Search policy. |
| [Session](../shell/app/src/session.rs) | Holds the inherited supervisor for the UI thread. Checks attachment, flyout support and readiness live. |
| [ShellRuntime](../shell/app/src/main.rs) | Owns applied preferences, persistence, application services, desktop services and feature lifecycles. |
| [WindowTracker](../windows/native/src/applications/window_tracker.rs) and [ApplicationServices](../shell/app/src/applications.rs) | The tracker publishes windows and their revision. Application services resolve them against the catalog and publish shared assignments. |
| [DockModel](../features/dock/src/model.rs) | Owns projected items and a pending order while a save is in flight. |
| [InputRuntime](../shell/app/src/input/worker.rs) and [presentation](../shell/app/src/presentation/surfaces.rs) | Input owns shortcut readiness. Features own their surfaces and report availability against the shared graphics device. |

The shell publishes an immutable preferences snapshot after a successful write.
The dock, Search and switcher take shared references when applying preferences.
Search still consumes projected pins and the Settings app list still consumes
dock items. Opening Settings and checking for updates no longer require a
`DockRuntime`. The primary dock window remains the native parent and first-frame
signal. The installer worker and post-shutdown recovery check independently
verify the supervisor outside the UI session's lifetime.

The old `SettingsImpact` and `DockSettingsChange` paths were removed with the
dock's settings ownership. Part 2 takes over the remaining refresh work after Apply.

**Verified on macOS.** Six tests passed across [session policy](../shell/core/src/session.rs)
and [dock preferences](../features/dock/tests/preferences.rs), including
a new window arriving during reorder rollback. Formatting, diff checks and
Windows-target workspace Clippy with warnings denied passed. Compared Cargo
metadata with the CI dependency matrix for all 14 crates separately because
PowerShell was unavailable. Cross-built all three Windows executables and
compiled all workspace test binaries with `--no-run`. The linker reported
missing Microsoft runtime debug symbols (LNK4099).

**Windows checks still required**

1. Run `scripts/ci/verify.ps1`. Follow the isolated rehearsal guide. Check that
   preview and rehearsal edits stay in their respective profile directories.
2. Hide app icons, open Search with the Windows key, open Settings from Search,
   and exercise Alt+Tab with the replacement enabled. Check update availability
   against the session and installation mode.
3. Pin, unpin and reorder while opening and closing windows. Verify successful
   changes survive restart and a failed write restores the previous order.
4. In a disposable session, exercise supervised restart, supervisor loss and
   normal shutdown. Verify the tray receiver is released before recovery.
   Check that a lost graphics device delays first-frame reporting until a
   successful presentation. On an authorized test installation, also verify
   sign-in profile selection, onboarding and post-install readiness.

## 2. Settings and persistence

Follow [draft merging](../shell/app/src/settings/draft.rs),
[the write coordinator](../shell/app/src/settings/persistence.rs),
[completion handling](../shell/app/src/settings/events.rs),
[settings application](../shell/app/src/settings/commit.rs)
and [the dock model](../features/dock/src/model.rs).

At the review revision, changing only the update channel reaches dock scene
reconstruction, clears custom images and reloads the mascot. `SettingsImpact`
contains a single boolean. Settings and item lists are copied repeatedly during
preparation and commit.

- Define where validation, normalization, conflict detection, durable writes
  and publication occur. Remove redundant conversions and discarded copies.
- Let each feature react to the values it consumes. Keep the on-disk schema,
  migrations, backups, defaults and Settings protocol compatible.
- Cover Apply, onboarding, pinning, optimistic reorder and reset. Preserve
  queued draft edits, generation checks, save failure rollback and the
  distinction between a failed write and a failed refresh after a successful write.

**Acceptance.** Test unchanged drafts, stale baselines, overlapping writes,
failed reorders and reset followed by restart. A channel-only change leaves
dock assets and animation untouched. Layout, icon and input changes still
reach every affected surface. Verify that shell Search remains available.

### 20 December 2026 · Implementation on v2

1. [Settings and setup drafts](../shell/settings-protocol/src/draft.rs)
   compare the fields exposed to the window with the latest preferences. An
   unchanged Apply skips the write unless there are pending app icon edits.
   The shell merges those edits, enforces Search policy and validates dock
   metrics on the normalized candidate. The wire format is unchanged.
2. [PreparedSettings](../shell/core/src/settings/store.rs) owns the
   normalized value for Apply, onboarding, pinning and reordering. The UI
   accepts one write at a time. The worker writes that value atomically and
   returns it for publication. A failed reorder restores the last saved order
   against the latest tracked windows. A successful reset blocks further
   writes until restart, even if the first restart attempt fails.
3. [SettingsChanges](../shell/core/src/settings/changes.rs) selects
   consumers for each commit. A channel change updates the preferences used
   by the next update check and pin operation without rebuilding a scene.
   Layout changes preserve mascot playback. Icon results must match the
   current window, override and size. Search refreshes its catalog after pin
   and order changes. A refresh error after a successful write is reported
   separately and the Settings process still receives its saved reply.

**Verified on macOS.** Fourteen portable tests passed, covering session policy,
draft conflicts and rebasing, onboarding, migration and recovery backups,
refresh selection, pinning and reorder rollback. Two additional app tests
passed in a temporary macOS harness with Windows notifications, diagnostics
and icon services stubbed. These exercised real worker writes, rejection of
overlapping requests, failed saves, backup and reload after reset, and a late
icon result. Formatting, diff checks and Windows-target workspace Clippy with
warnings denied passed. Cross-built Lotus, the supervisor and Settings, and
compiled all workspace tests with all features. The linker reported missing
Microsoft runtime debug symbols (LNK4099).

**Windows checks still required**

1. Run [verify.ps1](../scripts/ci/verify.ps1) and use a disposable rehearsal
   profile. Switch only the update channel with an animated mascot and custom
   icons. Check for uninterrupted playback, then pin an app and restart to
   confirm both changes persist.
2. Change icon size, app artwork, clock format, media placement and theme.
   Check the primary and secondary docks, status strips, Search, the window
   picker and Alt+Tab. Hide the app dock and verify Windows-key Search.
3. Exercise a failed reorder while a window opens. Check that a Settings
   window reopened during a write keeps its own draft. Test a refresh failure
   after a durable save and verify the saved reply and restart warning.
4. Reset in an isolated profile, exercise a failed restart and retry, and
   compare defaults after restart with the backup. Check first-run setup
   separately in an authorized sign-in test session.

## 3. Runtime and event processing

Start with the [message loop](../shell/app/src/message_loop.rs),
[wake handlers](../shell/app/src/message_loop/wakes.rs)
and [dock actions](../shell/app/src/features/dock/events.rs).

- Move visible-item lookup for numbered shortcuts into dock behavior. Preserve
  the exclusion of exiting items and the difference between keyboard activation
  and a pointer click that can open a window picker.
- Compare normal messages, input wakes, heartbeats and recovery wakes. Consolidate
  the repeated decisions about activity, monitor sync, pending frames and graphics
  health. Keep early returns where ordering or latency requires them.
- Make it clear who schedules the next pass and when pending work is cleared.
  Preserve bounded draining, continuation priority and shortcut claim/reject
  behavior. Check that nested phase timers do not count the same work twice.

**Acceptance.** Exercise busy queues, a quiet desktop after recovery, delayed
persistence completions and input arriving during a pending frame. Verify no
lost work, duplicate dispatch or continuous idle redraw. Compare input latency
and frame diagnostics on Windows before and after.

### 20 December 2026 · Implementation on v2

- [Dock interaction](../shell/app/src/features/dock/interaction.rs) resolves
  numbered shortcuts directly from scene order, skipping departures without
  constructing a layout. Shortcuts activate directly. A pointer release with
  an anchor can still open the picker for a group.
- [Event draining](../shell/app/src/message_loop/events.rs)
  reads the queues after dispatch. It keeps the four-round, 64-event and
  two-millisecond limits, checking time between batches. An interrupted round
  resumes with the next source. The loop checks for remaining work after
  presentation and coalesces continuation posts. Hardware input and timers
  retain priority at continuation boundaries.
- [The message loop](../shell/app/src/message_loop.rs)
  finishes tracker, input, heartbeat and recovery work through one presentation
  path. A pending animation tick survives other frame requests. The loop clears
  the request after a healthy pass. Recovery invalidates the monitor snapshot
  and requests a frame on the recovery wake itself. Ordinary Settings requests
  wait for publication before requesting a frame.
- A due heartbeat shares the native message's frame pass. Its wake timing
  excludes persistence and integration. Icon wakes have their own asset phase.
  Event-drain counts now reflect consumed events instead of window targets.

**Verified on macOS.** Fourteen existing portable tests passed. A temporary
harness exercised the queue and presentation code with simulated services.
It checked departing items, the event cap, a slow window batch followed by
a waiting Settings request, delayed completion, input priority with a pending
animation tick, recovery and 1,000 idle passes without another frame. No tests
were added to the repository. Formatting, diff checks and Windows-target
workspace Clippy with warnings denied passed. Cross-built all three executables
and compiled all workspace tests with all features. The linker reported missing
Microsoft runtime debug symbols (LNK4099).

**Windows checks still required**

1. Run [verify.ps1](../scripts/ci/verify.ps1). In rehearsal, compare input
   latency, frame counts and slow-message phases against the previous build
   with the same monitor layout and workload. Check idle counters separately.
2. Flood pointer and window events while applying settings, using Windows-key
   Search and cycling Alt+Tab. Verify one delivery per action, correct
   fallback on failed presentation, and completion of pending saves.
3. Use numbered shortcuts while an icon exits, then click a multi-window
   group. Check direct keyboard activation and pointer picker behavior.
4. Exercise graphics loss during animation and leave the desktop quiet.
   Confirm that recovery presents every visible surface, restores input
   readiness and stops drawing when animations settle.

## 4. Windows boundaries

Compare [system actions](../shell/app/src/desktop/actions.rs),
[desktop services](../shell/app/src/desktop.rs) and the
[notification area](../windows/native/src/desktop/notification_area/registry.rs).

- Move Windows executable paths, command arguments, URI schemes and native
  message interpretation behind operations named for their purpose. Keep
  confirmation policy, feature availability and user feedback explicit.
- Check both directions of the boundary. Pass calculated tray icon bounds
  into the native adapter so it can stop reproducing the popup's 20 DIP size.
- Review the transitional dependencies in the [architecture check](../scripts/ci/check-architecture.ps1).
  Keep useful native types where they express real ownership or lifetime rules.
  Avoid wrappers that merely rename a call.

**Acceptance.** Trace the same action from a desktop shortcut and a menu.
Both use the same Windows implementation where semantics match. Test command
selection and cancellation without executing disruptive system actions. Check
tray anchors at different DPIs and verify native failures reach the caller.

### 20 December 2026 · Implementation on v2

- The Files shortcut and Search menu both select OpenFiles. The desktop
  supervisor also uses the same [HomeFolder command](../windows/native/src/desktop/command.rs).
  Windows owns executable paths, arguments, URI handlers, preview icon sources
  and the synchronous Explorer recovery sequence. Restart and shutdown now
  resolve shutdown.exe explicitly under System32.
- [System actions](../shell/app/src/desktop/actions.rs) keep the
  distinction between a Search command that needs confirmation and a power
  menu choice that already has it. The app chooses available flyouts and keeps
  the operation name through asynchronous failure reporting. Shared launch
  tickets retain Search attribution.
- [Native messages](../windows/native/src/window/interaction/message.rs)
  distinguish thread wakes from window messages. The timer, graphics scheduler
  and lifecycle observer check their own identities. The app schedules work
  and records timing.
- The [tray grid](../features/dock/src/popup/tray.rs) supplies one physical
  icon rectangle for rendering and callback geometry. Tooltips use the full
  cell and refresh on DPI changes. Failed callback posts reach the app.
- Removed the Windows adapter's switcher dependency. Core already owns cycle
  direction. Kept dock types used for appbar layout, auto-hide, taskbar activity
  and gestures. Native tooltips no longer need the popup scene.

**Checked on macOS.** Fourteen existing tests passed. A temporary harness
substituted native calls and checked ten commands, cancellation, confirmation,
launch failure and 425 rendered tray anchors at 96–192 DPI, including scrolling
and a negative screen origin. Windows Clippy, executable linking and workspace
test compilation passed. Checked all 14 crates against the dependency matrix
using Cargo metadata. PowerShell and live Windows behavior remain unverified.

**Windows verification**

1. Run the CI verification script. Compare Files from the shortcut, Search and
   desktop menu. Exercise available and fallback flyouts. Cancel power prompts.
2. Move the tray between monitors with different scaling. Scroll, use keyboard
   selection and right-click, then compare tooltips and client menu positions.
3. In an isolated rehearsal, check worker wakes during display changes and
   graphics recovery. Verify the supervisor's Explorer recovery separately
   in a disposable sign-in session.

## 5. Dock and multiple monitors

Compare [DockRuntime](../shell/app/src/features/dock.rs),
[the primary dock](../shell/app/src/features/dock/primary.rs) and
[monitor replicas](../shell/app/src/presentation/monitors/replica.rs).

- Identify which data is shared, projected per display or local to a window.
  Keep DPI, hover, drag, visibility and animation independent where necessary.
- Trace pointer actions, context menus, reorder, activation, auto-hide and
  fullscreen occlusion through both paths. Share equivalent decisions and
  document intentional differences.
- Check revision invalidation when tracked windows, pins, topology or settings
  change during an interaction. Preserve rejection of stale replica actions.

**Acceptance.** Test stale actions and reorder rollback. On Windows, use
mixed-DPI displays, disconnect a monitor mid-interaction, move fullscreen
windows and open Search while the dock is hidden. Verify correct targeting,
placement and work-area restoration.

### 20 December 2026 · Implementation on v2

- [DockRuntime](../shell/app/src/features/dock.rs) owns the application
  order, pending reorder, tracked windows and shared artwork. Each
  [replica](../shell/app/src/presentation/monitors/replica.rs) projects its
  scene directly from its own window and DPI. All displays reuse the artwork
  sampled for the primary dock (updated in Part 6). Status observations follow the destination window.
  Replacements are published together after successful creation.
- [Dock input](../shell/app/src/features/dock/pointer.rs) resolves presses,
  releases, drag moves and menus against the originating scene. Both kinds
  of dock anchor a group picker above the item, including during auto-hide.
  Each window supplies its native drag threshold. Search and standalone
  status strips remain on the primary display. Search temporarily reveals
  that dock. Each replica follows its own fullscreen and auto-hide state.
- [Action dispatch](../shell/app/src/features/dock/events.rs)
  checks the interaction revision before using an index. Source identity
  includes tracked window incarnations. A title change alone keeps a press.
  Display recovery invalidates input before draining events. Queue cleanup
  preserves resize, DPI, timer and render work. A failed reorder still
  projects the latest snapshot using the saved order.
- Each window owns its presenter, hover, drag and surface. The
  [shared frame path](../shell/app/src/presentation/render.rs) builds
  a presentation only when scheduled. A visible replica can drive the last
  departure tick while the primary is hidden. Appearance changes update
  native materials separately from ordinary content refreshes.

**Checked on macOS.** Temporary harnesses used the real dock model, input
resolver, presenter and frame scheduler with stand-ins for native calls.
They covered 30 click and context-menu anchor comparisons at five DPIs,
negative coordinates, ten drags, cancellation, recycled window identities,
stale queued input, reorder rollback with a new item, independent auto-hide
and a hidden primary with a visible replica. No permanent tests were added.

**Windows verification**

1. On mixed-DPI displays, compare click, Shift+right-click, picker placement
   and reorder on each dock. Unplug a display during a drag and during an
   open picker. Check for stale actions, stranded windows and work areas.
2. Change pins and settings during a press. Force a failed reorder save in
   rehearsal, change running apps and verify the saved order on every dock.
3. Move a fullscreen window between displays. Open Search with the primary
   hidden, dismiss it, then check edge reveal, animation and restoration of
   work areas after disabling replicas and exiting Lotus.

## 6. Application identity and resolution

Start with [core identity](../shell/core/src/application.rs),
[application services](../shell/app/src/applications.rs) and
[the Windows resolver](../windows/native/src/applications/catalog/resolver.rs).

- Trace native evidence through matching, grouping, pinning, launch targets,
  Search, Alt+Tab and icon selection. Distinguish a window instance, a running
  group and a persistent application identity.
- Give each matching rule one owner. Keep legitimate differences between
  grouping, deduplication and launch behavior explicit.
- Check catalog generations, binding revisions and late icon results across
  window closure, handle reuse and background discovery.

**Acceptance.** Build table-driven cases for shared executables, browser
profiles, packaged apps, shortcuts with arguments, missing IDs and stale
windows. Verify consumers agree where intended and distinct targets stay
distinct after a catalog refresh.

### 20 December 2026 · Implementation on v2

- [The core catalog](../shell/core/src/application/catalog.rs) owns
  matching and pin bindings. Windows discovers shortcuts, decodes native
  command lines and caches observations by window incarnation and catalog
  generation. Search uses the snapshot published with the dock's pins.
- A reliable registered ID, relaunch command or provider match takes priority
  over the executable. An exact path can distinguish installations with the
  same filename. Unmatched arguments keep their own launch identity. A shared
  host alone cannot group unrelated windows. Search can retain several
  launch commands for one app, including links that supply their own arguments.
- Dock and Alt+Tab share grouping and presentation fallbacks. A missing
  assignment keeps a window separate and prevents pinning. Dock icon results
  carry their original request. The switcher drops pending work for closed
  windows. A change in visible dock targets cancels pending pointer input.
- Replicas scale the primary dock's artwork, sampled at twice its icon size.
  Looking up a different size that was never requested hid icons on secondary
  displays. Check sharpness when the secondary scale exceeds twice the primary.

**Checked on macOS.** Fourteen existing tests passed. Temporary checks ran
12 resolution cases in both catalog orders, then checked pin changes, handle
reuse, missing assignments, shortcut invocation and Search. The harness used
unquoted arguments and a substitute command-line parser. Six stale icon
requests were rejected. A raster icon remained visible in five replica scenes
from 96 to 192 DPI. Windows Clippy, both executable builds and workspace test
compilation passed. No permanent tests were added.

**Windows verification**

1. Pin two browser profiles, a packaged app and shortcuts with quoted or
   embedded arguments. Refresh discovery, compare dock and Alt+Tab names and
   icons, then launch each target from Search and the dock.
2. Close and reopen windows while icons load. Change an override and dismiss
   Alt+Tab during loading. Check for stale artwork or activation of an old window.
3. On mixed-DPI monitors, press an item while nearby icons arrive. Check
   visibility, sharpness and that releasing cannot activate a different app.

## 7. Presentation and graphics recovery

Read [frame scheduling](../presentation/ui/src/frame.rs),
[feature presentation](../shell/app/src/presentation/surfaces.rs),
[graphics recovery](../shell/app/src/message_loop/graphics_recovery.rs)
and [the dock presenter](../features/dock/src/scene/presentation.rs).

- Trace creation, resize, invalidation, animation, hiding, device loss and
  recreation for every surface. Build on `FramePass` and `ScheduledSurface`
  where they can enforce the same behavior.
- Check which failures affect one popup and which invalidate the device.
  Preserve retry limits, readiness gating and the first successful frame after
  recovery. Review repeated layout calculations and animation deadlines.
- Inspect icon hydration and asset cache ownership. Keep stale results from
  replacing newer assets and avoid unnecessary reloads.

**Acceptance.** Test frame transitions and animation boundaries with controlled
time. Verify hidden surfaces stop animating, visible replicas keep needed
animations alive and device recreation restores all surfaces. Compare native
renders and idle frame activity on Windows.

### 20 December 2026 · Implementation on v2

- [Device recovery](../windows/native/src/graphics/device.rs) publishes
  a new generation after the required surfaces bind successfully. Every live
  target releases its previous composition binding before recreation, even
  when a sibling or the device poll detected loss. The latest pending size
  survives an interrupted rebuild. A failed rebuild stays within the existing
  three-attempt budget. Only a completed frame resets that budget automatically.
- Device loss interrupts the frame and disables input interception and animation
  timers. A local render or recovery error retires only the affected popup.
  Search and Alt+Tab warm up again before accepting shortcuts. A recreated
  Direct2D target stays dirty for another pass.
- The dock, replicas and external status zones share a scheduled render path
  and sample time. Each uses its own target dimensions. The dock measures media
  and scaled metrics once per layout. Hidden docks stop animating, and a visible
  replica can still drive departures. Disabling the app dock pauses the mascot.
- Static popup surfaces share the dock's native renderer. GPU bitmap caches
  belong to that renderer and are rebuilt with the device. Hydrated CPU icons
  remain with the feature. Search submits one request per missing icon key
  and still applies a matching result to all visible rows.

**Checked on macOS.** Fourteen existing tests passed. Temporary checks compared
768 combinations of dock sizes, layouts and presentation primitives with the
pre-change code at 96–240 DPI. They also exercised hover, press, departure and
mascot deadlines, a visible replica with a hidden primary, 1,000 idle passes
and a target retry. With native calls substituted, seven simulated targets
survived a partial rebuild and pending resizes. Checked release order, generation
publication, stale wakes and the retry limit. Windows Clippy, both executable
builds and workspace test compilation passed. No permanent tests were added.

**Windows verification**

1. Exercise device removal during Search, Alt+Tab, a popup and a mixed-DPI
   resize. Leave the desktop quiet after recovery. Check the first frame,
   pointer targeting, shortcut readiness and all monitor and status surfaces.
2. Fail a popup locally and check that the other surfaces continue. Repeat
   device loss before the first successful frame and verify retries stop at
   three. Check the explicit Settings recovery path after exhaustion.
3. Compare native captures during hover, drag, media changes and departures.
   Measure idle frame activity with the primary occluded, a replica visible,
   then all docks hidden. Check that the mascot resumes without a burst.

## 8. Search and switcher

Compare [LauncherModel](../features/search/src/model.rs),
[SearchController](../features/search/src/controller.rs) and
[switcher behavior](../shell/app/src/features/switcher.rs).

- Consolidate duplicated selection movement, scrolling and visible-index
  conversion for application and command results. Keep query editing, ranking
  and calculator behavior independent.
- Check whether switcher navigation has the same semantics before sharing
  code. Preserve cycling, focus restoration and cancellation.
- Trace refreshes while a selection is active, including results disappearing
  and shortcut sequences being retired during native preparation.

**Acceptance.** Test empty lists, zero visible rows, boundary movement, a
changing result limit, mode changes and background refresh. Verify the intended
target is activated and cancelled shortcuts leave no stranded UI.

### 20 December 2026 · Implementation on v2

- [ResultList](../features/search/src/model/results.rs) owns
  bounded movement, scrolling and visible indices for apps and commands.
  Growing the result limit fills available rows. Zero capacity exposes no
  submission and keeps the selection for when space returns.
- [SearchController](../features/search/src/controller.rs) produces one
  submission for the active mode. A refresh follows the selected invocation
  including arguments. If it disappears, Enter waits for explicit selection.
  A late launch completion updates usage for the next ranking without moving
  the displayed rows. Pin changes can refresh before discovery finishes.
- Search requires a press and release on the same row. Rebuilding the list
  cancels pending row input and keeps query and keyboard events. The Windows
  adapter sends core editing and navigation values directly.
- Alt+Tab keeps its circular, direction-aware session. New windows wait for
  the next session. Placement determines the DPI before building the scene
  and preparing the surface. A retired shortcut dismisses the prepared UI.
  A late rejection cannot retire a newer sequence. An empty filtered list
  clears the previous session and consumes the shortcut without activation.

**Checked on macOS.** Fourteen existing tests passed. Temporary checks covered
186,368 selection transitions, 5,020 switcher cases with surviving windows,
empty sessions, recycled handles, pointer cancellation, queue filtering,
mode changes, Unicode edits and catalog refreshes. Reproduced a late launch
completion changing the submitted profile while the visible selection stayed
unchanged, then verified the fix. With native preparation substituted, tested
shortcut success, failure, cancellation, retirement and the following sequence.
Windows Clippy, executable builds and workspace test compilation passed.
No permanent tests were added.

**Windows verification**

1. Reopen Search during a slow launch, then use Enter. Compare the highlighted
   and launched profiles. Hold a click during discovery or a DPI change.
   Try a file-location popup, Escape and focus restoration.
2. Hold Alt, cycle in both directions and close the selected window. Try a
   replacement window, a monitor change and a close-button press during refresh.
   Confirm that release activates or closes only the intended window.
3. Cancel during native preparation, disable shortcuts while held and exercise
   worker retirement. Check focus, native fallback, the next shortcut and that
   no popup remains visible after cancellation.

## 9. General cleanup and diagnostics

Review [module flags](../shell/core/src/settings/modules.rs),
[message timing](../shell/app/src/message_loop/timing.rs)
and the remaining abstractions after the ownership changes.

- Check unused module flags, single-purpose forwarding layers, redundant
  clones and repeated conversions against actual callers. Remove machinery
  that no longer protects an invariant or clarifies a decision.
- Keep diagnostics useful during startup, stalls and recovery. Check phase
  accounting, surface masks and support-report redaction.
- Align names and documentation with the resulting ownership. Retain comments
  that explain Windows constraints, ordering and safety.

**Acceptance.** Review the final dependency graph and trace one feature end to
end. Confirm the remaining layers each have a clear job. Verify diagnostics
still identify failures without exposing private paths or application names.

### 20 December 2026 · Implementation on v2

Replaced the module bit set and transition wrappers with four named runtime
flags. Search, Alt-Tab, media and status have resources to reconcile. Dock
visibility and the background-apps item already flow through scene options.
Changing either no longer reconfigures the input worker or status timer.

Message timing records fallible work before propagating errors. Phase totals,
the slowest phase and the support report use the same phase list. The report
maps numeric slow-event phase IDs to names. A recovery counts when a replacement
frame completes. Status and monitor visibility now follow the native windows,
including auto-hide. A visible window can still be behind a fullscreen app.
Log contexts are static. Dialog titles stay in local details, and a multiline
detail cannot introduce a second header in newly written logs. Exports still
read old log tails, so treat the local logs as private, trusted input.

**Feature trace.** The native input worker delivers a pending Search shortcut.
[Input handling](../shell/app/src/input.rs) opens the launcher
before claiming it and hides it if the sequence expired. The search controller
produces a submission. [Launcher routing](../shell/app/src/features/search/actions.rs)
separates commands, calculations and application launches.
[Shell launch](../shell/app/src/applications/launch.rs) retains the entry
against a native ticket. Admission failures can use the owned name directly.
The heartbeat consumes completions and credits usage only on success.

**Verification on macOS.** Compared locked Cargo metadata against the CI matrix
using Python. All 14 crates and 35 internal edges matched. Platform dependency
ownership and wildcard checks passed. Formatting, diff checks, 14 portable tests,
Windows-target workspace Clippy with warnings denied, both application builds
and Windows workspace test compilation passed. A temporary harness ran the
log writer, export filter and timing code with a fixed clock and stubbed process
resources. It checked all 13 phase IDs, repeated and failing work, the 50 ms
boundary, numeric state and a multiline error with a private path and forged
header. No permanent tests added.

**Windows follow-up.** Run the verification script below. In rehearsal, hide
and reveal status and replica docks, toggle background apps, launch Search
results successfully and unsuccessfully, and interrupt the first replacement
frame during graphics recovery. Compare slow-event masks and recovery state
with the visible windows and the first completed frame. Export diagnostics
after a startup failure and a slow message. Check both log generations for
useful contexts and confirm known private names, paths and arguments are absent.

## Verification for every part

- Run focused tests for changed behavior, formatting checks and `git diff --check`.
  Inspect new files separately. Run portable crate tests on macOS where supported.
- On Windows run [scripts/ci/verify.ps1](../scripts/ci/verify.ps1) for architecture,
  formatting, Clippy, workspace tests and application builds. Record exact failures
  or checks that could not run.
- Use the [standalone shell guide](standalone-shell.md) for isolated Windows
  rehearsal. Distinguish rehearsal from real sign-in verification. Keep live
  sign-in policy, installation and recovery changes outside routine cleanup.
- Record source inspection, automated checks and observed Windows behavior
  separately. Leave an explicit reproduction checklist for anything unverified.
