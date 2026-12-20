# Snipping Tool clipboard handoff

**16 December 2026, Windows 11 x64 26200.8875, Microsoft.ScreenSketch 11.2307.61.0.** The [one-sign-in trial](standalone-shell.md) now includes the Windows immersive shell broker host. The [activation URI](../windows/native/src/applications/activation.rs) is unchanged. The broker restored synthetic delayed image delivery in the VM. The user subsequently confirmed that a real selection pasted successfully on the trial shell. Repeat that check separately on the embedded host.

## Evidence from the sign-in trial

The supervisor started at 00:54:53 local time with PID 8780. All three monitor and capture-item checks passed. The user saw Microsoft's selector and the app saved a usable PNG. Two uninstrumented snips failed to paste. The later reader therefore cannot explain the original failure.

| Local time | Report from the interactive test |
| --- | --- |
| 01:05:12 | Sequence 36 had no owner. OLE and history/cloud metadata, DIB and DIBV5 were listed. Neither DIB returned a handle. Bitmap was absent and requesting it gave error 1168. |
| 01:08:05 | PID 9212 initially owned the clipboard. Requests for 8, 17 and 2 returned null immediately and at 100, 600 and 2600 ms. The process had exited by 600 ms. Bitmap eventually appeared in the list, still without usable data. |
| 01:09:01 | Republishing the same saved PNG using WinForms produced three valid handles. The user pasted it into T3. |

The last test verifies that the saved image can be decoded and pasted. It bypasses Snipping Tool's data provider and shutdown path. A live owner alone does not establish that its renderer is still usable. Opening the clipboard for a read can also interfere with a simultaneous flush. Supplying a null window to a reader does not empty the clipboard.

Independent read-only checks found the selected `ms-screenclip` ProgID points to `Microsoft.ScreenSketch_8wekyb3d8bbwe!App`. The package manifest declares a full-trust handler. AppModel-Runtime/Admin events 201 and 217 show PID 9212 starting at 01:08:04 and its desktop container being destroyed at 01:08:06. There was no matching crash or activation error in the inspected Application, System, AppModel-Runtime/Admin or TWinUI/Operational window (01:04:55–01:08:40).

The package settings hive contained no explicit `AutoCopyToClipboard` value. The editor UI refers to copying changes. The effective default was not measured. The ownership and format evidence already shows the quick-snip path attempted to publish an image.

## What the installed code does

These are static observations for this build. Microsoft public symbols matched the DLLs by GUID and age. The app's PDB was unavailable, so its evidence comes from embedded C++/WinRT diagnostics, call sites and control flow. Addresses below are image-relative references for review only.

1. **Publication.** In `SnippingTool.exe` (SHA-256 `95e535a7b65de7ca6b61cccc55849dd768bb3e60978333674f61e9c1b5e2a3ff`), the routine at `0x6ac90` registers delayed Bitmap and PNG providers. It calls `Clipboard.SetContentWithOptions` and stores a weak reference to the data package. The caller does not branch on the returned Boolean. An app-level `CopiedToClipboard` signal would be insufficient proof of usable data.
2. **Rendering.** A provider delegate at `0x6bc50` tries to acquire the copy service through a weak reference. If that fails it can return without supplying data. Otherwise `OnPasteDataRequested` at `0x6b1d0` renders into an in-memory stream. Bitmap uses a BMP encoder and a random-access stream reference. PNG uses a separate encoded stream. Both call `DataProviderRequest.SetData`. The capture file can succeed independently.
3. **Exit.** After the message loop ends, `0x247a` calls the flush routine at `0x6a9c0`. It resolves the package weak reference first and skips the WinRT call if resolution fails. There is an error handler for a failed flush. Static inspection cannot tell which branch ran.
4. **Windows.** In `Windows.ApplicationModel.DataTransfer.dll` 10.0.26100.1, `CClipboardStatics::SetContent` and `Flush` select OLE when the OLE API set is present. The relevant API sets resolve to the installed `ole32.dll` (10.0.26100.6725). The alternate `GetClipboardServer` path through ShellServiceHostBrokerProvider is insufficient reason to add an ImmersiveShell component. `CBitmapFormat::_GetDataOnMedium` uses `CDataFormat::s_CopyBitmapToMedium`, WIC and GDI. In OLE, `OleFlushClipboardInternal` checks ownership and locks the clipboard. Its rendering helpers return void. A successful outer call alone cannot verify each format.

Windows supports [delayed rendering](https://learn.microsoft.com/windows/win32/dataxchg/clipboard-operations) and [synthesizes DIB and DIBV5 from Bitmap](https://learn.microsoft.com/windows/win32/dataxchg/clipboard-formats#synthesized-clipboard-formats). Enumeration is therefore a poor proxy for three independent copies. [WinRT Flush](https://learn.microsoft.com/uwp/api/windows.applicationmodel.datatransfer.clipboard.flush) and [OleFlushClipboard](https://learn.microsoft.com/windows/win32/api/ole2/nf-ole2-oleflushclipboard) belong to the producer's persistence path. Lotus cannot repair another process's missing provider by calling Flush itself.

## Isolated checks

Windows denied creation of a private window station (error 5). [The clipboard belongs to the window station](https://learn.microsoft.com/windows/win32/winstation/window-stations), so an alternate desktop alone is insufficient isolation for a clipboard test. No live clipboard API, image file, capture, shell activation or session trace was used in this investigation.

A disposable x64 C++/WinRT probe ran on an inactive desktop with no shell window. It created a local `DataPackage` with two delayed providers using synthetic 1×1 in-memory data. It held `GetView().as<IDataObject>()`, released the original package reference, enumerated the **local object's** formats and requested its media directly. The view kept the weak package reference resolvable until final release.

| Provider behaviour | Direct Bitmap result on two requests | Direct PNG result |
| --- | --- | --- |
| Valid streams | Valid GDI handle twice, one callback | Valid stream |
| Truncated BMP only | `0x88982f72` twice, one callback | Valid stream |
| Return without setting data | `0x80070490` twice, two callbacks | `0x80070490` |
| Throw E_FAIL | `0x80004005` twice, two callbacks | `0x80004005` |
| Release without requesting data | No callback | No callback |

Direct DIB and DIBV5 queries and requests returned `DV_E_CLIPFORMAT` even in the successful case. The data object offered Bitmap as `TYMED_GDI` and PNG as `TYMED_ISTREAM`. A missing callback result can produce the HRESULT for 1168, but the trial's 1168 came from a different API for an absent format. It cannot identify the failed branch. This test exercises provider dispatch and stream conversion. It does not test Snipping Tool's renderer, USER32 synthesis, OLE persistence, process exit with clipboard ownership, or a separate Explorer logon.

## Live editor comparison and synthetic control

At 01:39 the open editor (PID 20460) emitted successful OleSetClipboard and
SetContent results for an explicit copy. The [bounded diagnostic](../scripts/diagnostics/clipboard-provider/README.md)
stopped with two accepted records, zero unreadable records and zero losses.
There was no accepted render event. Paste still failed. A fresh snip also
failed outside that comparison. The trace does not establish whether the
application emits render events on a successful paste.

A separate desktop process published a generated 2×2 BMP using a WinRT
DataPackage with a delayed Bitmap provider. A second process verified the
owner PID under OpenClipboard, then requested CF_BITMAP, CF_DIB and CF_DIBV5.
All three handles were null and the callback was never entered. The producer
reported success for both SetContentWithOptions and Flush. The same provider
invoked through the package view's IDataObject in memory entered the callback,
completed SetData and returned a GDI bitmap. This isolates a reproducible
handoff symptom. It does not yet establish which Windows dependency is missing.

## Guest control, build 26100.1742

The same offline VM booted from a clean Explorer checkpoint delivered the
generated bitmap to a separate reader in all three formats. With cmd.exe as
the sign-in shell, no Explorer process and no Lotus process, the reader
received none. Starting ctfmon did not resolve it. Starting Explorer in
that session restored all three formats. ScreenSketch was absent from this
image, so these observations cover a synthetic Windows API client only.

| Synthetic producer with cmd.exe as shell | Cross-process result |
| --- | --- |
| Win32 delayed Unicode text | One render and matching text |
| WinForms OLE bitmap, nonpersistent | Bitmap and DIB delivered |
| WinRT eager bitmap | Bitmap, DIB and DIBV5 delivered |
| WinRT delayed provider via OleSetClipboard on the package view | Callback and all three formats delivered |
| Same delayed provider via Clipboard.SetContent or SetContentWithOptions | No callback, null bitmap handles, OLE GetData returned 0x800401D3 |

The last path also supplied the error description “Class not registered”.
The COM performance trace in the guest showed activation failures with
0x80040154. A separate guest registry trace showed the producer looking up
ImmersiveShellBroker (228826af-02e1-4226-a9e0-99a855e455a6). The service
lookup and failed activations were observed in separate runs. Test the
Windows broker host component (slot 21) in isolation before inferring cause.

## Paired sign-in trials on 26100.8875

Two offline guests booted from the same Explorer checkpoint. The three
verified Windows DLL hashes matched the physical system. One used the six
original components and one appended ImmersiveShellBrokerHost. Both reported
one session, a responsive dock, controller start, no logged errors or dropped
writes, one external monitor and one usable capture item. Each image came
from a generated 2×2 bitmap. Neither test accessed the physical clipboard.

| Test | Six components | With broker host |
| --- | --- | --- |
| Separate reader while owner pumped messages | No callback, no handles | Callback, all three formats |
| Reader after producer flushed and exited | 0/3 attempts delivered | 3/3 attempts delivered |

Both producers reported successful Flush even on failed delivery. The
one-sign-in trial now appends slot 21 after acrylic and verifies its server
against the existing controller DLL digest. No app-specific copy watcher,
clipboard rewriting or screenshot folder access is needed. For the original
control use a debug guest with component.txt set to `without-broker`.

## Comparison protocol

1. Use a small neutral target and an ordinary local paste after the selector exits, without a diagnostic reader. Compare the unchanged URI under Lotus and Explorer on the same package and settings. Separately compare **New → Copy** in Snipping Tool while the editor remains open and after a normal close. Record whether the editor launches another process. An editor-only success narrows the problem to the quick-snip path or lifetime. It does not isolate shutdown by itself.
2. If separately approved and available, correlate only the following event fields in memory for one test, filtered to the producing PID and time window. These identifiers come from the installed logging-channel constructor and TraceLogging metadata. Avoid raw event files, free-form diagnostic strings, paths and clipboard data.

   | Provider | Event and fields |
   | --- | --- |
   | `Microsoft.ScreenSketch` · `4f30aa6d-f172-558c-7377-2eba41a4ed57` | `ImageGeneratePasteData` start `Format` and stop `Succeeded`, plus `CopiedToClipboard` |
   | `Microsoft.Windows.AppModel.Clipboard` · `28d62fb0-2131-41d6-84e8-e2325867964c` | `CClipboardStatics_MethodDiagnostics` · `apiName`, `hr` for SetContent and Flush |
   | `Microsoft.Windows.OLE.Clipboard` · `3e0e3a92-b00b-4456-9dee-f40aba77f00e` | `OLE_Clipboard_MethodDiagnostics` · `ApiName`, `HRESULT` for OleSetClipboard and OleFlushClipboard |

3. A failed provider stop directs attention to app rendering or SetData. A successful provider followed by a failed flush directs attention to persistence and ownership. Successful calls with an unusable paste still require per-format investigation. Absent events are inconclusive unless the same channels emit on a working control. Before adding a native service, identify an actual failing dependency on this path and reproduce a successful paste with that dependency alone changed.
