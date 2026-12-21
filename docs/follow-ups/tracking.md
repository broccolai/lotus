# Window tracking

## P2 · Check hung-window replacement and recovery

**Observed.** [Taskbar.dll research](../research/native-dock-buttons.md#evidence-and-reproduction)
records ghost handling in BuildEnumProc (45480), _InsertItem (564fc)
and the live create path (444af). Lotus evaluates each HWND independently
in `window_tracker/enumeration.rs` (`window_info`, `should_include_window`).

**Possible impact.** A hung app could lose its button or acquire a second
entry under the ghost's process. No duplicate has been demonstrated.

**Next check.** In an isolated guest, pause a disposable visible window's
message pump until Windows ghosts it, then resume it. Compare original and
ghost visibility, owner, task keys and button count under Explorer and Lotus.
Repeat with the tracker starting during the hang. Verify one correctly
grouped task throughout, successful activation after recovery and no
remaining entry after close. Check Alt+Tab separately.
