<p align="center">
  <img src="docs/assets/lotus.png" alt="Lotus icon" width="96" />
</p>

# lotus

A native Windows 11 dock, search, and Alt+Tab replacement.

<img src="docs/screenshots/dock.png" alt="Lotus dock" width="720" />

<img src="docs/screenshots/search.png" alt="Lotus application search" width="720" />

<img src="docs/screenshots/alt-tab.png" alt="Lotus Alt-Tab switcher" width="720" />

## install

Lotus uses a standalone desktop supervisor. See [standalone shell](docs/standalone-shell.md) for rehearsal, sign-in and recovery instructions.

For a portable rehearsal, extract the Windows ZIP and run `lotus-shell.exe --rehearse` on a separate desktop without an existing shell.
Keep all three included executables together.

Lotus Settings uses Lotus Framework's standalone window, sidebar,
rounded content pane, and controls. The dock supplies the settings and applies
the changes. Its taskbar and Windows shell surfaces use the native renderer.
The adopted framework revision is recorded in
[`vendor/lotus-framework/README.md`](vendor/lotus-framework/README.md).

## building from source

Build the dock, Settings and supervisor together with `cargo build --locked --workspace`.
Keep all three executables together.

## uninstall

Restore the previous Windows shell policy and verify a normal sign-in. Then uninstall Lotus from Installed apps or remove the extracted portable folder.

## support and recovery

If the dock or an integration is not behaving as expected, open Settings > Support and try Restart integration. Reset Lotus safely restores default settings while preserving a backup and
custom assets. Export diagnostics creates a local, redacted text report for support.

Lotus does not upload telemetry or diagnostics. The report is only written to the location you
choose and contains a safe settings summary, responsiveness metrics, and redacted recent local
diagnostic entries. It excludes saved application names, launch targets, custom paths, and the
full settings file.

Known limitations: Lotus does not replace every Windows shell surface, and Windows can deny or
supersede transient window activation while an app closes, opens, or changes focus. Those normal
races are reconciled quietly and recorded in local diagnostics.
