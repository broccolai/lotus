# Windows 11 26H2 compatibility

Target x64 build 26300.10251. [KB5143579](https://support.microsoft.com/en-us/servicing/os/windows-11/2026/12/kb5143579-windows-11-24h2-25h2-26h2-security-update)
also services 24H2 and 25H2. The five [update file entries](https://go.microsoft.com/fwlink/?LinkId=2392707)
are listed at 10.0.26100.10248. Embedded versions differ. The provisioned VM reports Shell32 26100.9549 and twinui.pcshell 26100.9278 with the same hashes. Match System32 files by digest.
The CSV includes other architectures and small forwarders with the same names.

## Two independent adapters

Static review used AMD64 images downloaded from Microsoft's symbol server,
verified against the update CSV SHA-256s. Both these adapters also had valid
embedded signatures. Public symbols matched the image CodeView GUID and DBI age.

- Shell32, PDB key `DC40DF62B945AB9B2F6BF7F5036F43EB1`.
  Ordinals 200 and 201 resolve to SHCreateDesktop and SHDesktopMessageLoop.
  The first passes the site to CDesktopBrowser(IDeskTray*). Construction
  retains it, _OnCreate requests a tray HWND and supplies a desktop HWND,
  _SubtractBottommostTray reads state, _WndProcBS calls the variable setter,
  and destruction releases the reference. These match the four callbacks in
  [desktop_view.rs](../../crates/lotus-windows/src/desktop/host/desktop_view.rs).
  The loop accepts the returned browser and calls its message loop and Release.
  Keep the supervisor, desktop ownership checks and child failure recovery.
- Windows.ApplicationModel, PDB key `CAED2B687BFCC2EF82E93592C44FE35F1`.
  All six interface IDs from [abi.rs](../../crates/lotus-windows/src/desktop/host/startup/packaged/abi.rs)
  occur in the target image. The new statics table at RVA 99338 has enabled
  enumeration at slot 7, the internal server at 964f8 returns identity, state
  and task ID at slots 11, 16 and 18, and the activator at 9ce08 has Activate
  with a task and output PID at slot 6. Query the returned operation, vector
  and item for the expected interface before invoking any typed methods.
  Keep the separate WinRT registration checks and existing startup policy.

## Controller boundary

All 27 requested public names in twinui.pcshell and the one in the service
provider are present in the corresponding Microsoft symbols. Several names
can share an address. Preserve aliases when comparing by name. This does not
validate the controller, internal layouts or session behavior. The controller now expects only the 26H2 images and matching PDBs.
An ordinary daily launch checks Shell32 independently and needs no symbol files.
It grants no permission to start immersive services.

## First sign-in on Enterprise Evaluation

On 19 December 2026 the offline Hyper-V guest on 26300.10251 passed all
five file checks, eleven registration checks and both symbol cache checks.
The previous development machine images were rejected. The release supervisor
started the desktop with ordinary daily permission only. Windows reported the
desktop child as the shell owner. The visible dock responded to all six samples
over five seconds. The supervisor measured 1,098 ms to desktop creation and
4,094 ms to dock responsiveness. No Explorer fallback or replacement occurred.
The guest was shut down and the clean checkpoint preserved.

This test did not inspect wallpaper pixels or exercise packaged activation,
Snap, screenshot paste, the immersive controller or Home sign-in policy.
