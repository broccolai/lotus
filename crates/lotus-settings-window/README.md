# Lotus Settings

The dock opens this window from its Settings action. General, Appearance, Taskbar,
Status, Search and Apps
share one draft and a fixed Apply/Revert footer. Apps lets you search installed
and pinned apps, preview their icons, and choose a custom icon or restore the
default. The dock's Customize icon shortcut opens the exact app in this page.
About shows the dock's version and
saved release channel. In a release session it can check for updates, download
and verify an offer, and hand off to the installer after confirmation. Apply sends the
draft to the dock's settings worker. If saved settings changed, the window
keeps the edited values and reloads the untouched ones for review before
another Apply. Revert resets the draft on every page.

Settings uses a separate native Iced event loop and stays opaque for
legibility. Palette cards show the selected dock colors. It reads and writes
bounded messages over inherited pipes. The dock owns persistence, refreshes its
native UI and handles any required restart. The dock opens the native image
picker and stages the chosen image until Apply. When Apply requests a restart,
Lotus reopens Settings. Support provides settings backup, debug snapshot
export, Windows integration recovery and reset. Reset uses the dock's settings
worker to write a backup before restoring defaults. **Run setup…** replays the
same Iced wizard used on first run. First-run setup saves the choices and
restarts Lotus before starting its Windows modules. The native wizard is the
first-run fallback if the Iced window cannot start or its connection closes.

Build both executables together on Windows from the Lotus repository root.

```powershell
$run = Join-Path (Get-Location) 'target/settings-run'
cargo build --locked -p lotus-app -p lotus-settings-window --target-dir $run
& (Join-Path $run 'debug/lotus.exe') --test-mode --open-settings
```

Test mode saves changes in the preview settings directory. The usual
single-instance check applies. The installer and portable ZIP place
`lotus-settings.exe` beside `lotus.exe`. A standalone copy of the dock opens the
native Settings fallback.
