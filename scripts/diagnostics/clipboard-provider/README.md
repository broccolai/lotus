# One Snipping Tool copy

Standalone Windows 11 diagnostic for the [native clipboard investigation](../../../docs/native-clipboard.md). It has no Lotus runtime or installer integration. Build from the repository root using the normal Rust cache. Development verification used disposable synthetic TraceLogging records and the Windows TDH decoder.

```powershell
$manifest = 'scripts/diagnostics/clipboard-provider/Cargo.toml'
cargo build --locked --offline --manifest-path $manifest --target-dir target
cargo clippy --locked --offline --manifest-path $manifest --target-dir target -- -D warnings
```

The offline commands require the locked dependencies in the local Cargo cache. The executable needs permission to query the editor process and to [start a cross-process ETW session](https://learn.microsoft.com/windows/win32/api/evntrace/nf-evntrace-starttracew), [enable the providers](https://learn.microsoft.com/windows/win32/api/evntrace/nf-evntrace-enabletraceex2) and consume real-time events. This generally requires an already authorized Performance Log Users or administrative token. Provider ACLs and local policy can still deny access. On error 5 stop the test. The tool never requests elevation, changes permissions or retries with broader filters.

## One approved run

1. Have a neutral snip in the existing editor and a paste destination ready. Identify the editor PID in Task Manager. The tool verifies the exact package family `Microsoft.ScreenSketch_8wekyb3d8bbwe` and holds a process handle through capture. Select the editor yourself if the package has several processes.
2. In an authorized interactive console, replace `1234` with that PID and run the following once. An in-memory parent can also consume stdout through a pipe. Do not redirect to a file, transcript or logging host.

   ```powershell
   .\target\debug\clipboard-provider.exe --pid 1234 --seconds 20
   ```
3. Wait for **READY**. Press Ctrl+C once in the editor, then paste normally in the destination. Keep the editor and console open. The program prints the filtered events after the session stops and drains. **STOPPED (timeout)** is the expected end. Ctrl+C in the diagnostic console cancels early.

## Limits and interpretation

- The time argument is required and accepts 1–30 seconds. The controller opens its consumer before enabling the three documented providers with [PID and TraceLogging event-name filters](https://learn.microsoft.com/windows/win32/api/evntprov/ns-evntprov-event_filter_event_name). Setup can add up to one second per provider for enable callbacks. Events during setup can appear. The reader checks PID, GUID, event name and applicable opcode or API again. It never follows a new editor or a broker PID.
- ETW delivers whole matching events to transient buffers. Several OLE methods share one event name. The decoder only requests named properties, compares strings against fixed labels and retains up to 128 sanitized rows. No clipboard API, image access, message formatting, path lookup, ETL file, persistent logger or output log is used. The tool rejects direct disk stdout, but cannot control downstream pipe consumers.
- Rows contain Unix UTC milliseconds, PID and one of `CopiedToClipboard`, `ImageGeneratePasteData` start with Bitmap or PNG, stop with a Boolean, or an HRESULT for SetContent, Flush, OleSetClipboard or OleFlushClipboard. No activity IDs are stored. Overlapping starts and stops cannot be paired reliably. Copy notification alone cannot establish usable data. A failed render stop points toward the producer. Flush may be absent while the editor stays open.
- Unknown fields are ignored. Unsupported target schemas or values can increment `unreadable`. Loss, a full report, missing events or a different producing PID make negative results inconclusive. Provider telemetry may be gated or failure-only. A working control is needed before interpreting silence.
- The controller stops its own session `Lotus.SnippingTool.CopyDiagnostic` on the deadline, editor exit, cancellation, overflow or setup failure. [ProcessTrace](https://learn.microsoft.com/windows/win32/api/evntrace/nf-evntrace-processtrace) may take several seconds to drain. Do not forcibly terminate the diagnostic. A process kill, crash or failed OS stop can leave a session until shutdown. An existing session of that name is left untouched. Report any STOP error or name collision to the operator.
