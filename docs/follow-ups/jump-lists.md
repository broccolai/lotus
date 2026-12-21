# Dock menu follow-ups

## Preserve distinguishing filename suffixes

Medium priority. Two long names with the same prefix could look identical, making the wrong file easy to select.

Observed in source, visual impact unverified. In `features/dock/src/popup/presentation.rs`, `present_label` reserves the icon width and sends a single text primitive. In `windows/native/src/graphics/presentation_renderer.rs`, `draw_text` clips to the remaining width and the format disables wrapping. Basename deduplication cannot catch names that differ only outside those bounds.

Render two synthetic names with 60 identical leading characters ending in `-draft.txt` and `-final.txt`. If clipped, use measured middle trimming for document labels. Verify both suffixes and extensions stay distinct at 96 and 144 DPI, including keyboard selection, without exposing directories.
