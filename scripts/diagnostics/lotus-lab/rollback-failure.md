# Offline A/B/C sign-in exercise

Use only the controller's disposable LOTUSLAB snapshot and its non-elevated
Tester account. Keep an independent recovery channel. Restore the checkpoint
afterward. Never package the synthetic dock, copy it to the host or alter an
already selected payload. No guest network, Setup, privilege change or new
shell policy is needed.

1. Start with registered, policy-selected pre.13 A in the standard per-user
   installation, existing supported symbols, no rollout sidecar and no receipt.
   Record A's hashes and the exact policy. B and C are isolated lab builds of
   the participating code at 2.0.0-pre.14 and 2.0.0-pre.15 respectively.
   Verify controller pins for all transferred files.
2. Place B's real shell, dock and Settings in the new
   `releases\2.0.0-pre.14` directory, with `lotus-health.pending` containing
   exactly the ASCII version without a newline. For the legacy-writer case
   reproduce A's compact receipt in an offline checkpoint with no Lotus
   processes or competing writer. Create the previously absent
   `lotus-release.json` with these exact bytes, without BOM or newline.

   ```json
   {"version":"2.0.0-pre.14","restart_dock":false,"previous_dock":null,"settings_for_dock":null,"shell_pending":true}
   ```

   For the new-writer control use B's `--stage-installed-update` instead.
   Start a permitted sign-in through A. Require B's matching responsive dock
   and shell, cleared B marker and a Healthy B record in `lotus-rollback.json`.
   A's root marker cannot establish or invalidate B's health.
3. Place only C's pinned shell and Settings in `C:\LotusLab\rollback-C`.
   With the plain `guest-only` sentinel and pinned script in `C:\LotusLab`,
   use 64-bit Windows PowerShell 5.1 in the guest.

   ```powershell
   & C:\LotusLab\rollback-failure.ps1 -Version 2.0.0-pre.15
   ```

   The script uses the guest's .NET Framework compiler. Record its four output
   hashes. Compiler metadata may vary. The failure behavior is fixed. Copy the
   four files into a fresh `releases\2.0.0-pre.15` and compare hashes again.
   Run that directory's shell with `--stage-installed-update` and require exit
   zero, a fresh receipt generation, Armed C and prior B. Do not launch the
   synthetic dock manually.
4. On the next permitted sign-in expect A to start C, three starting dock exits
   with code `0x00000056`, `RetriesExhausted consecutive=3`, Failed C,
   the pending C marker and Explorer. An exit of zero indicates a fixture guard
   rejected the invocation. A crash of C's supervisor is outside this exercise.
5. With no fresh permission expect Explorer and no promotion. For a full grant,
   an incomplete `full-required` set must stay blocked. Use a separately
   authorized fresh sign-in choice through A for the positive case. Do not
   synthesize grants or remove a constraint file. A must dispatch C, then C
   must dispatch only B. Confirm B is responsive, the selected receipt has
   no live routing overrides, B is Healthy, A's files and policy are unchanged,
   and C remains on disk. On another permitted sign-in require A to dispatch
   B directly. Observe process parentage as well as receipt contents.
