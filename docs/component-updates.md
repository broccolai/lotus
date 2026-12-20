# Component updates

Settings offers one Update button. Setup stages a complete release in a versioned directory and the dock publishes the selection only after checking the installer digest, exit status, three executables and health marker. No update triggers a sign-out.

| Changed components | Current session |
| --- | --- |
| Settings | The next Settings window opens the new version. |
| Dock, with or without Settings | The supervisor restarts the dock with its matching Settings executable. |
| Shell | The current desktop stays in place until the next sign-in. |
| Shell and compatible dock | The dock restarts now. The shell stays pending until the next sign-in. |
| Shell and compatible Settings, with the dock unchanged or deferred | The next Settings window gets the update. Everything else waits for sign-in. |

The fixed launcher always selects the complete release on the next sign-in. Direct interactive Setup keeps the next-sign-in path. Older updaters have to pick up this feature through that path once.

## Publishing

The tag workflow runs `scripts/ci/Write-UpdatePlans.ps1` from the tagged checkout with full history. It compares the target with up to 20 recent merged version tags. For a manual release, run the same script with `-Version <version> -Destination <bundle>` and publish the generated text assets alongside the installer. Keep published tags immutable.

Review `installer/live-contracts.json` before tagging. Increment `supervisorDock` for an incompatible change to host messages, process launch, session state or any dependency the new dock needs from the supervisor. Increment `dockSettings` for an incompatible change to the Settings pipe or saved preferences. Never reuse a contract number. Changes to host.rs or the Settings protocol also conservatively block the corresponding pairing. If moving code, review the script's path classification. Unknown source paths count as changes to all three components.

Each marker filename encodes the target, source and three decisions in order. The first field describes the shell and whether it accepts the new dock. The second records whether the dock changed. The third describes Settings and whether the source dock accepts it. Missing or conflicting declarations defer the update. The running supervisor supplies its own version to each dock. For successive updates, the updater checks shell compatibility against that version, Settings compatibility against the actual dock, and release freshness against the newest staged version.

A mixed dock restart cannot complete the pending shell health check. If the restart request fails, the staged version remains selected for next sign-in. Validate both live switching and the subsequent sign-in before publishing a new combination of contracts.
