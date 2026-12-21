<p align="center">
  <img src="docs/assets/lotus.png" alt="Lotus icon" width="96" />
</p>

# lotus

A desktop shell for Windows 11 with a dock, application search and Alt+Tab switcher.

<img src="docs/screenshots/dock.png" alt="Lotus dock" width="720" />

<img src="docs/screenshots/search.png" alt="Lotus application search" width="720" />

<img src="docs/screenshots/alt-tab.png" alt="Lotus Alt-Tab switcher" width="720" />

## install

Download the [Windows installer](https://github.com/broccolai/lotus/releases) for Windows 11 26H2 x64.
Choose **Use Lotus at sign-in**, save your work and sign out when ready.
The first sign-in opens the dock editor. Windows Home may ignore the desktop choice.

Check for updates in **Settings > About**. Some changes take effect at your next sign-in.

## return to windows

Open **Restore Windows at sign-in**, approve with the same account and confirm.
Sign out and back in. Check that the Windows desktop and taskbar are back before uninstalling Lotus.

If the desktop is unavailable, see [setup and recovery](installer/standalone-setup.txt).
For diagnostics, open **Settings > About > Tools and recovery**. Reports stay on your PC.

## build

Run `cargo build --locked --workspace` on Windows. Keep `lotus-shell.exe`, `lotus.exe` and `lotus-settings.exe` together.
