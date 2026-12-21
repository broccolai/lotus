# Native compatibility after servicing

Explorer's [startup sequence](../explorer-parity.md) and the Windows
[controller survey](../windows-shell-components.md) show separate desktop,
service and component lifetimes. Lotus uses a restricted creation list.
The presence of Explorer or a matching Windows version cannot establish that
the private calls on that list still work.

## Capability boundary

The host calls `Capability::require()` at the point of use. Diagnostics use
the same dependency map. The desktop adapter resolves both Shell32 exports
before starting its owner watcher. Keep private signatures in typed adapters
and leave recovery decisions with the owner of the affected feature.

Exact SHA-256 is the fast path. For the four catalog-signed reference
images in [revision.rs](../../windows/native/src/desktop/host/verified/revision.rs),
a newer resource revision can also match. Both numeric fields and both
text fields must agree, the checksum must follow from the change, and a
scratch copy with those fields restored must hash to the reviewed image.
Windows must also verify the original file against a local catalog. Nothing
is written back. Changed code, debug identifiers, layout or other data
still require review. Shell32 and ApplicationModel remain exact-only.
The standalone Lotus-Check script reports strict baseline hashes and can
therefore flag a revision that the host accepts.

## Read-only assessment

Call `host::compatibility::assess()` off the UI thread and inspect
`report.findings(Capability::DailyServices)` or another row below. An I/O
error obtaining the Windows directory means the scan failed. An empty
iterator means only that the listed static prerequisites matched. Keep all
existing checks at use time, including session ownership and recovery.
Do not save the report as permission or use it to select a reduced controller.

| Capability | Required evidence |
| --- | --- |
| DesktopView | Shell32 image for the desktop browser and message loop |
| Material | Both twinui images and the messages and acrylic registrations |
| NativeTrial | Material plus monitors, hooks, settings, notifications, environment, the service provider image and both controller and broker registrations |
| DailyServices | NativeTrial plus the two pinned local symbol files |
| DesktopSetup | DailyServices plus DesktopView, mirroring setup preflight |
| PackagedStartup | ApplicationModel and two in-process WinRT classes. Failure skips packaged dispatch. |
| StartKey | Additional win32kfull check for the bare Windows key after controller verification. Failure leaves that route to Windows. |

Each DLL is hashed once. Each [InprocServer32](https://learn.microsoft.com/en-us/windows/win32/com/inprocserver32)
default path is checked independently through the same merged classes view
and literal path rules as activation. Missing or unreadable evidence is
distinct from an observed mismatch. The cache verifier returns the first
cache error. It does not prove symbol resolution. The vendor resolver later
checks the loaded module's CodeView identity, PDB bytes, GUID, age lower
bound and requested RVAs. The scan never loads the target DLLs, invokes
debug guest preparation, downloads symbols or calls private interfaces.

## Validation and limits

On x64 26300.10253 the four assessed DLLs had fixed file version
10.0.26100.10248. Read each System32 file and compare SHA-256 with the
source pins. All four matched, as did all nine registrations. Compare the
PE RSDS GUID and age with PDB stream 1 GUID and stream 3 DBI age at offset
8. Both local files matched those checks and the vendor digests. The PC
shell key was `21EBF8C7535EEFCFFBA43869628C0C281` and the service provider
key was `2A31853F6F12197771A606FD8E9F08571`. Older cache entries coexisted.

A disposable Rust fixture substituted file, registry and cache results.
Check a clean scan, missing symbols, changed Shell32, unreadable provider,
changed PC shell, missing monitor registration, redirected acrylic,
unavailable Windows directory and simultaneous drift of all four images
and nine registrations. The last case yields 1, 4, 12, 12 and 13 findings
in table order. Never change host registrations or system files to test.

After drift, repeat the [adapter review](windows-26h2.md), including
ordinal destinations, callback slots, component selection and symbol call
sites. Matching names, versions or GUIDs alone cannot validate layouts.
Packaged startup has separate WinRT checks and Start routing has its own
kernel pin. Neither is a setup prerequisite. Native Snap and service
behavior still need supervised guest evidence. The external service probe
compares monitor counts and capture-item metadata only.
