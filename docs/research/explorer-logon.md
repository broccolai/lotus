# Explorer sign-in inventory

19 December 2026, x64 Explorer 10.0.26100.8875. [Image and symbols](startup19.md#evidence-and-limits). The task names and addresses below come from the installed executable. A descriptor shows an available step. Conditions, service callbacks, account type and Windows features determine whether it actually runs. Table order cannot establish finish order.

## From sign-in to a desktop

1. Userinit selects the configured shell. For the supported sign-in path, Lotus checks its policy, lease, user choice and conflicting shell before creating a desktop. It leaves existing sessions alone. See [launcher](../../crates/lotus-app/src/shell/main.rs).
2. Explorer's wWinMain (83ed8) separates ordinary folder invocations from desktop startup. The desktop branch includes COM/OLE, an existing-desktop check, per-user environment preparation, accessibility and DPI checks, logon tasks and shell directory setup. Lotus delegates folders and system preferences to Windows. It does not run account migration or provisioning. Those may require a normal Windows sign-in.
3. RunAllLogonTasks (21048, 87290) runs preliminary work and phase-dependent tasks. The table below inventories the 72 descriptors at 200e10, stride 38 hex, ending before 201dd0. The first pointer is a UTF-16 label, followed by two function pointers and the ID. Eleven rows have a second function, including a wait-only row. IDs are separate from immersive shell component numbers.
4. CreateDesktopAndTray (357bc) calls SHCreateDesktop and CTray::Init (c9404). Lotus hosts the Shell32 browser in a supervised child, with a stable monitor anchor, and deliberately owns its dock and tray receiver. The browser pumps its own messages. A dock replacement must leave the browser intact.
5. Explorer enters SHDesktopMessageLoop and closes the handle on exit. Lotus supervises desktop readiness, service checks and dock ownership independently. See [recovery](../standalone-shell.md#recovery-and-diagnosis).

## Tray sequence

These are the 14 named descriptors at 203fc8 through 204118, stride 18 hex. The empty separator is omitted. Final desktop work also has a separate callback at 82460. The task groups can run in parallel.

| Entry | RVA | Lotus decision |
|---|---|---|
| PrelaunchAtLogon | a42f0 | Skip speculative application launch. |
| SSO1 | 6cb90 | Lotus provides its own status controls. No second Windows notification area. |
| DesktopApiSurface | 6d320 | Shell32 receives the desktop API request before visual initialization. |
| TaskbarApiSurface | dfc80 | Lotus handles tray, minimize targets, progress and overlays. Explorer's COM factories and every TaskbarList method are not reproduced. |
| ImmersiveShellAndTaskbar | dfbd0 | Selected Windows services plus Lotus dock. The [component ledger](../windows-shell-components.md) tracks missing providers. |
| StartMenuShown | dfc00 | Lotus search owns launcher UI. No fake Windows Start readiness. |
| NotifyApiSurfaceReady | 36180 | Advertise tray readiness only with a working receiver. Association maintenance remains with Windows. |
| RestartSavedApps | 7cf30 | Separate from ordinary startup. See below. |
| WaitForDesktopVisuals | 82420 | Request Shell32 visuals. Avoid waiting on unrelated application launches. |
| SignalDesktopSwitch | dfbe0 | Signal the delegated event once after the first responsive frame. |
| AfterDesktopSwitch | 81570 | Release startup work at the responsive frame. No second taskbar scheduler. |
| DesktopStartupApps | cc30 | See [registration comparison](startup19.md). Preserve independent packaged dispatch and bounded alias handoff. |
| ExplorerSettingsMonitor | df8d0 | Lotus listens for display and settings messages. Explorer-specific preference migration is omitted. |
| Finalize | df9c0 | Do not impersonate Explorer's internal telemetry or task completion. |

## Saved applications

On this image, IsAppRestartEnabled (7cf9c) tests UnifiedAppRestart before reading the per-user RestartApps preference. Absence of that value alone cannot decide the branch. RestartSavedApps (7cffc) selects the detached path through 9f294 and e6560 or the direct call to 9d474. Both reach the same worker. The flag changes scheduling. It cannot be used alone to infer consent for a particular application.

The worker pairs 81b0 with a01c0 for classic commands and e68e0 with e7090 for packaged apps. The first enumerates user RunOnce and checks the 21-character Application Restart # prefix in e80c0. The second reads Explorer's SavedApps state and uses packaged activation with ShellShouldLaunchAppMinimized. Registration, filtering, consumption and activation are separate. A synthetic registry entry tests dispatch only. It cannot establish which real applications Windows saves at logoff.

## Paired cold boots, 19 December 2026

Two disposable offline guests started at the same frame18-ready checkpoint on 26100.8875. Each entry used a distinct tag. The test application recorded its process ID at entry. An independent PowerShell receipt checked the owner, counted arrivals and inspected the two test RunOnce names. These are counts at observation, without a launch-order assertion.

| Current-user source | Explorer | Lotus | After Lotus returned to Explorer |
|---|---:|---:|---:|
| Run | 1 | 1 | 1 |
| Disabled Run | 0 | 0 | 0 |
| Startup folder executable | 1 | 1 | 1 |
| Policy Run | 1 | 1 | 1 |
| Ordinary RunOnce | 1 | 1 | 1 |
| Application Restart # fixture | 1 | 1 | 1 |
| Test values remaining in RunOnce | 0 | 0 | 0 |

Lotus also preserved a missing target and both special prefixes. The saved-app fixture was a synthetic classic registration. This does not prove application state saving, UWP activation, machine policy, cross-hive conflicts or delayed behavior beyond 32 seconds after Explorer took over. The test used the normal user's token. Only test policy setup used guest elevation.

Local evidence under D:/LotusVM/results, in each run's control/serial.log, is labelled snap-site-20261219T120241544340Z for Explorer and snap-site-20261219T120808918850Z for Lotus. Both shut down cleanly.

## Independent process recovery

A third cold boot (snap-site-20261219T121046162819Z) replaced dock 4948 with 4912. Desktop process 3328 and the message-only site window 65726 remained the same. The supervisor identified the new dock as responsive. The site and the new notification receiver both reported the dock monitor. The six shared fixture counts stayed unchanged. The test then replaced the desktop, retained the second dock, observed a fresh service check and arranged a newly focused window with Win+Left. This exercises one display. It cannot establish monitor selection after a primary switch or hot-unplug.

## Reading the decisions

* Windows setup covers setup, migration, configuration or cloud restoration. Leave those operations with Microsoft. A custom shell does not guarantee they occur.
* Account policy requires account-specific behavior outside the daily desktop. No enterprise or assigned-access parity is claimed.
* Windows service gap identifies a candidate for testing, including app readiness and input. Do not signal a service milestone Lotus has not reached.
* Deliberate omission covers machine RunOnce, promotions, speculative shortcuts, telemetry and unrelated experiences. LaunchCustomShell at 5f2c0 queries ICustomShellManager within Explorer. Lotus is already the selected shell.
* Lotus owns UI covers Start layout and tray presentation. It does not publish fictitious Windows Start state.

## Logon definitions

| ID | Windows task | Start / wait RVAs | Responsibility |
|---:|---|---|---|
| 175 | BackupRestoreCoordinator | 195ae0 / - | Windows setup |
| 102 | ShellPrep | 6e4b0 / - | Windows service gap |
| 103 | DefaultAssociations | 885b0 / - | Windows setup |
| 104 | AppReadinessPreRoamingGroup | 1955a0 / 195640 | Windows service gap |
| 105 | AppReadinessPreShellGroup | 828a0 / 80390 | Windows service gap |
| 106 | AppResolver | 1957a0 / 10850 | Windows service gap |
| 107 | AppReadinessInboxGroup | 195090 / 195140 | Windows service gap |
| 108 | GetLanguageOverlayPackage | 1993c0 / - | Windows setup |
| 109 | SkydrivePrep | 1a0630 / - | Windows setup |
| 110 | RunOnce | b5f0 / - | Deliberate omission |
| 111 | ActiveSetup | 7b9e0 / - | Windows setup |
| 112 | WaitForInternetIfNeeded | 1a1180 / - | Account policy |
| 113 | SyncTimeZone | 1a0a90 / - | Windows setup |
| 181 | CacheUserEligibility | 195d50 / - | Windows setup |
| 114 | RefreshOneSettingsFeatureConfigurations | 19df70 / - | Windows setup |
| 115 | WaitForMSAConnected | 10510 / - | Windows setup |
| 188 | ClickToDoEligibility | 198000 / - | Deliberate omission |
| 176 | AppRestore | 195800 / - | Windows setup |
| 118 | StartLayoutInit | 20e70 / 1a0980 | Lotus owns UI |
| 119 | LaunchUserOobePrep | 19cbc0 / - | Windows setup |
| 120 | LaunchBasicCXHPrep | a7740 / - | Windows setup |
| 121 | UgradeTaskFlowPolicy | 1a0e10 / - | Windows setup |
| 164 | LaunchProgrammableTaskbarCloudManager | 7d350 / - | Deliberate omission |
| 173 | DownloadEduThemes | 198af0 / - | Deliberate omission |
| 179 | ShellHandwriting | 19e860 / - | Windows service gap |
| 122 | AppReadinessLogonGroup | a7280 / 195250 | Windows service gap |
| 123 | UpdatePCSettingsShellInit | 1a0f20 / - | Windows setup |
| 171 | InstallPWAs | 7c2a0 / 81950 | Windows setup |
| 125 | LaunchUserOobe | 19c920 / - | Windows setup |
| 126 | LaunchBasicCXH | 19b250 / - | Windows setup |
| 127 | LaunchExperienceHost | 894b0 / 894f0 | Windows service gap |
| 128 | LaunchContentDeliveryManagerStart | 886d0 / - | Deliberate omission |
| 129 | PerformSignInSuggestionsStart | 8acc0 / - | Deliberate omission |
| 130 | UpdatePCSettingsPreStart | a0a50 / - | Windows setup |
| 131 | EnterpriseProvisioning | 198e90 / - | Windows setup |
| 132 | AssignedAccessLogonTaskAgentPreStart | 1959e0 / 195a40 | Account policy |
| 133 | PerformSignInSuggestions | - / 80690 | Deliberate omission |
| 177 | WSXRegistryInitPreStart | 1a1020 / - | Windows service gap |
| 185 | ConfigureA9InstallOptionalComponent | 198460 / - | Windows setup |
| 186 | RemoveC2DShortcut | 19e300 / - | Windows setup |
| 134 | PerUserSetup | 895e0 / 19cf00 | Windows setup |
| 138 | PerUserSetupPostStart | 19ce60 / - | Windows setup |
| 139 | LaunchExperienceHostPostStart | 7d020 / - | Windows service gap |
| 140 | LaunchPeopleExperiencePostStart | a7b10 / - | Deliberate omission |
| 141 | LaunchLockAppHostPostStart | a7740 / - | Windows service gap |
| 142 | LaunchInputDialListenerPostStart | 5f360 / - | Windows service gap |
| 143 | NotifyTrayStartIsReady | a7ae0 / - | Lotus owns UI |
| 189 | LaunchParentalControlsUX | 19b780 / - | Account policy |
| 190 | PinWebsitesToTaskbar | 19dbe0 / - | Deliberate omission |
| 144 | AssignedAccessAutoLaunch | a8d90 / - | Account policy |
| 147 | AppReadinessNotifyLogonComplete | 6c8d0 / - | Windows service gap |
| 148 | StartSkydriveSync | f440 / - | Windows service gap |
| 150 | RemoveTempOOBEUser | 19e3c0 / - | Windows setup |
| 151 | OEMFirstRunTelemetry | 65920 / - | Deliberate omission |
| 152 | InitializeBrowserSsoCookie | a3fe0 / - | Deliberate omission |
| 153 | CreateEdgeIconIfNeededPostStart | 7fa30 / - | Deliberate omission |
| 154 | CreateYourPhoneShortcutsIfNeededPostStart | 198820 / - | Deliberate omission |
| 155 | LaunchLockScreenCacheImageRestorePostStart | 7fb00 / - | Windows setup |
| 156 | LaunchExplorerDestListMigrationPostStart | 19b5d0 / - | Windows setup |
| 168 | InvokeUSOForExpeditedUpdate | 19a200 / - | Windows setup |
| 158 | LaunchCustomShell | 5f2c0 / - | Deliberate omission |
| 159 | FamilySync | a7740 / - | Account policy |
| 160 | FamilyMembersNotification | 9b2d0 / - | Account policy |
| 166 | CloudDataRestore | 1981b0 / - | Windows setup |
| 174 | CDSDataMigration | 195c90 / - | Windows setup |
| 167 | LaunchExplorerNamespaceRestrictionPostStart | 7f1f0 / - | Account policy |
| 169 | CloudDataUpdateProfileName | 1982e0 / - | Windows setup |
| 170 | WSXRegistryInit | 1a1010 / - | Windows setup |
| 172 | FixUserTileStoreCorruption | 7d490 / - | Windows setup |
| 180 | ResumeAppRestore | 14e60 / - | Windows setup |
| 184 | PrepareSettingSearch | 19def0 / - | Windows service gap |
| 187 | CommercialHomePageSetup | 1983b0 / - | Deliberate omission |
