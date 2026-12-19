# Windows 11 26H2 compatibility

Target x64 build 26300.10251. [KB5143579](https://support.microsoft.com/en-us/servicing/os/windows-11/2026/12/kb5143579-windows-11-24h2-25h2-26h2-security-update)
also services 24H2 and 25H2. The five [update file entries](https://go.microsoft.com/fwlink/?LinkId=2392707)
reviewed here carry file version 10.0.26100.10248. Use exact System32 identities.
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
  occur in both images. The new statics table at RVA 99338 has enabled
  enumeration at slot 7, the internal server at 964f8 returns identity, state
  and task ID at slots 11, 16 and 18, and the activator at 9ce08 has Activate
  with a task and output PID at slot 6. Query the returned operation, vector
  and item for the expected interface before invoking any typed methods.
  Keep the separate WinRT registration checks and existing startup policy.

## Still unverified

All 27 requested public names in twinui.pcshell and the one in the service
provider are present in the corresponding Microsoft symbols. Several names
can share an address. Preserve aliases when comparing by name. This does not
validate the controller, internal layouts or session behavior. The production
controller remains gated on the previous reviewed images and symbol files.
The limited desktop path applies to an existing recurring request when service
checks fail. It does not enroll a fresh installation or grant native services.

The 25H2 read-only enumeration returned one registration without dispatch.
The offline 26H2 image comparison accepted both adapters and refused the
controller. Before deployment verify actual desktop creation, wallpaper,
icons, sign-out, and packaged startup in a 26H2 session. Home sign-in policy
support is a separate question.
