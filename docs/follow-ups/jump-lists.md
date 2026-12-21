# Dock menu follow-ups

## Preserve distinguishing filename suffixes (resolved offline)

Medium priority. Two long names with the same prefix could look identical, making the wrong file easy to select.

Observed in source, visual impact unverified. In `features/dock/src/popup/presentation.rs`, `present_label` reserves the icon width and sends a single text primitive. In `windows/native/src/graphics/presentation_renderer.rs`, `draw_text` clips to the remaining width and the format disables wrapping. Basename deduplication cannot catch names that differ only outside those bounds.

Implemented in `windows/native/src/graphics/context_menu_surface.rs` using DirectWrite cluster boundaries and measured middle trimming on the menu worker. An offline fixture at 96 and 144 DPI kept `-draft.txt` and `-final.txt` distinct after 60 identical leading characters, preserved emoji and short names, and retained the original keyboard selection indexes. Instrument Sans, Segoe UI and an unavailable font falling back to Instrument Sans passed. Both colliding rows were suppressed when only the omitted text differed. A guest screen check of both suffixes is still needed.
