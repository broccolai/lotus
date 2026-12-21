# Lotus follow-ups

Record useful discoveries outside the current task in one Markdown file per area.
Use the file names below so parallel work can land independently. A file appears
when the first finding lands. Check related areas before filing a duplicate.

| Area | File |
| --- | --- |
| Automatic update rollback | [rollback.md](rollback.md) |
| Windows update compatibility | [compatibility.md](compatibility.md) |
| Native window tracking | [tracking.md](tracking.md) |
| Jump Lists | [jump-lists.md](jump-lists.md) |
| Native notification banners | [banners.md](banners.md) |
| Emoji picker and clipboard history | [emoji.md](emoji.md) |
| Snap flyout stability | `snap.md` |
| Idle CPU and wakeups | [idle.md](idle.md) |
| Architecture and code quality | [architecture.md](architecture.md) |
| Dock grouping and pinned apps | [grouping.md](grouping.md) |

## What to record

Use a short heading for the user-visible problem. State who it affects and
how often if known. Mark the evidence **observed** or **hypothesis**. Include a
reproducer or a source path and symbol, the smallest useful next step, and a
clear way to verify the outcome. Keep personal data and raw logs out.

Prioritize broken sign-in, data loss and crashes first, then daily-use
regressions, then polish. During integration, combine duplicates under the
area that owns the fix and preserve any distinct evidence. Close findings
with the fixing commit and verification result. Revisit open items in the
[architecture review](../architecture-review.md).
