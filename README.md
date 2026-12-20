<p align="center">
  <img src="docs/assets/lotus.png" alt="Lotus icon" width="96" />
</p>

# lotus

A desktop shell for Windows 11 with a dock, application search and Alt+Tab switcher.

<img src="docs/screenshots/dock.png" alt="Lotus dock" width="720" />

<img src="docs/screenshots/search.png" alt="Lotus application search" width="720" />

<img src="docs/screenshots/alt-tab.png" alt="Lotus Alt-Tab switcher" width="720" />

## install

Lotus uses a standalone desktop supervisor. See [standalone shell](docs/standalone-shell.md) for rehearsal, sign-in and recovery instructions.

For a portable rehearsal, extract the Windows ZIP and run `lotus-shell.exe --rehearse` on a separate desktop without an existing shell.
Keep all three included executables together.

Lotus Settings uses Lotus Framework's standalone window, sidebar,
rounded content pane, and controls. The shell supplies the settings and applies
the changes. Its taskbar and Windows shell surfaces use the native renderer.
The adopted framework revision is recorded in
[`vendor/lotus-framework/README.md`](vendor/lotus-framework/README.md).

## building from source

Build the shell, Settings and supervisor together with `cargo build --locked --workspace`.
Keep all three executables together.

## finding your way around

| Directory | Start here |
| --- | --- |
| [shell](shell) | [Startup](shell/app/src/startup.rs), [session and feature lifecycle](shell/app/src/lifecycle.rs), [event loop](shell/app/src/message_loop.rs) and the separate [sign-in supervisor](shell/app/src/supervisor/main.rs) |
| [features](features) | Dock, media, Search and switcher behavior, plus the standalone Settings UI |
| [presentation](presentation) | Shared assets, [frame scheduling](presentation/ui/src/frame.rs), geometry, icons and themes |
| [windows](windows) | Native windows, input hooks, COM, DirectComposition, desktop integration and window materials |
| [tools](tools) | [Scene capture](tools/photo/README.md) for development |

For a Search ranking change, start in [the catalog](features/search/src/catalog.rs).
For what happens when you press Enter, follow [the controller](features/search/src/controller.rs)
to [the shell action](shell/app/src/features/search/actions.rs) and
[application launch](shell/app/src/applications/launch.rs).
The [architecture plan](docs/architecture-plan.md) describes the boundaries and Windows checks.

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
