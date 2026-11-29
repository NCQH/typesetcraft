Reviewed all 58 PNGs in both themes; read-only inspection, no commands or edits.

- [medium] Gallery additions — Path and Theme lack visible labels; the placeholder cannot identify Path after typing — add persistent labels.
- [medium] Gallery/shared inputs — resting borders are faint, especially in light mode — use `control_border` and verify the required 3:1 contrast against field fills.
- [low] Gallery — new inputs show only resting states — add focused, disabled, populated-search and open-select examples.
- Dashboard — no screen-specific issues; search and row checks align cleanly.
- Search — no screen-specific issues; full-width input and separate button resolve the previous truncation; disabled Search is distinguishable.
- Bibliography — no screen-specific issues; placeholder fits and refresh aligns.
- [medium] Palette — the previously visible focus outline is absent in both after screenshots — restore the specified 2 px focus ring while the query owns focus.
- Settings-editor — no issues; “13 pt” is clearer, and the select fits.
- Settings-compiler — no issues; the wider select remains aligned.
- Settings-appearance — no issues; both selects have consistent widths and edges.
- Settings-spelling — no issues; label, description and select remain balanced.
- [low] Settings-ai — Provider and Model have slightly different left edges — give both controls the same width and alignment.
- Build/trust dialog — no issues; dialog buttons now look enabled and readable while the background remains blocked.

**Regressions:** palette focus visibility regressed; shared input borders warrant contrast correction. Editor, reading and history show no apparent new regressions.

**Step 1 — Dialog:** visually complete to a modern desktop standard; keyboard interaction was not exercised.

**Step 2 — Kit inputs:** migration looks coherent, but labels, focus visibility and border contrast need finishing before sign-off.
