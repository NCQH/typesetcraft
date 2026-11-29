## Review: New Kit Inputs & Dialog Fix

### Gallery additions & changed screens
- **Gallery (`gallery-dark.png`, `gallery-light.png`)**
  - `[low]` [gallery.rs](/mnt/data/NghichNgom/LatexCraft/crates/ui-egui/src/gallery.rs:150) (Fields) — `Project name`, `Path`, and `Theme` have no visible labels (and the empty `search_field` has no placeholder), leaving `"hello"` and `"System"` ambiguous and diverging from [DESIGN-SYSTEM.vi.md](/mnt/data/NghichNgom/LatexCraft/docs/DESIGN-SYSTEM.vi.md:167) — render a label above/beside each field and add a sample placeholder to `search_field`.
  - `[low]` [gallery.rs](/mnt/data/NghichNgom/LatexCraft/crates/ui-egui/src/gallery.rs:142) (Choices) — `check` only demonstrates the unchecked state (`row: false`), and `Fields` omits focus/disabled states — optionally add checked/disabled examples if the gallery is meant to cover every state.
- **Dashboard (`{dark,light}-dashboard.png`)**
  - no issues — search field (`search: true`, focus ring, caret, placeholder) and table-row `check` boxes align cleanly with crisp borders in both themes.
- **Search (`{dark,light}-search.png`)**
  - `[medium]` [project_search.rs](/mnt/data/NghichNgom/LatexCraft/crates/ui-egui/src/project_search.rs:59) (dark theme disabled button) — the disabled primary `Search` button renders dark text on a muted blue fill (`dark-search.png`), reducing legibility below [DESIGN-SYSTEM.vi.md](/mnt/data/NghichNgom/LatexCraft/docs/DESIGN-SYSTEM.vi.md:166) — increase foreground/background contrast for disabled Primary buttons in `craft-ui`.
  - `[low]` [project_search.rs](/mnt/data/NghichNgom/LatexCraft/crates/ui-egui/src/project_search.rs:26) (top spacing) — lacks the `theme::spacing::SM` gap below the header divider that [show_bibliography](/mnt/data/NghichNgom/LatexCraft/crates/ui-egui/src/lib.rs:2875) has, sitting tighter against the rule — add `ui.add_space(crate::theme::spacing::SM)` before the search field.
- **Bibliography (`{dark,light}-bibliography.png`)**
  - no issues — crisp 1 px border in both themes (fixing the previously near-invisible light-mode field), legible `key, title, author, year` placeholder, and balanced alignment with the refresh button.
- **Palette (`{dark,light}-palette.png`)**
  - `[high]` [palette.rs](/mnt/data/NghichNgom/LatexCraft/crates/ui-egui/src/palette.rs:147) (initial focus) — neither the focus ring nor the text caret is visible in `dark-palette.png` or `light-palette.png` despite `focus: std::mem::take(&mut self.focus)` — ensure `FocusRequest::Take` (or explicit focus retention until the field reports `has_focus()`) takes effect immediately when the palette opens inside `egui::Area`.
- **Settings (`{dark,light}-settings-{editor,compiler,appearance,spelling,ai}.png`)**
  - no issues — `select` (`13 pt`, `Default`, `Project default`, `Dark`/`Light`, `English`, `Anthropic`) and the monospace `Model` `field` (`claude-opus-5-5`, showing focus ring cleanly) share uniform widths, right-edge alignment, and crisp borders in both themes. *(Pre-existing detail: the `API key` status text in `settings-ai` wraps right-aligned inside `right_to_left`, unchanged from before.)*
- **Build (`{dark,light}-build.png`)**
  - no issues in the captured editor confirmation screenshots — `"Trust this project?"` renders at full contrast while the editor behind is dimmed and disabled.
  - `[medium]` [lib.rs](/mnt/data/NghichNgom/LatexCraft/crates/ui-egui/src/lib.rs:1044) & [lib.rs](/mnt/data/NghichNgom/LatexCraft/crates/ui-egui/src/lib.rs:3623) (Dashboard & History confirmations) — `show_dashboard_screen` and `show_history_screen` still call `ui.disable()` directly on `ui` before `self.show_dialogs(ui)`, rather than isolating the background in `ui.scope` like [frame](/mnt/data/NghichNgom/LatexCraft/crates/ui-egui/src/lib.rs:4465) does — wrap Dashboard and History bodies in `ui.scope` so confirmation dialogs opened there are not faded.

### Regressions vs. "before" screens
- **Palette (`{dark,light}-palette.png`)**: Lost the visible blue focus ring and text cursor in the search box on open (both were present in `review/{dark,light}-palette.png`).
- **Search (`dark-search.png`)**: Un-truncating the `Search` button onto its own line exposes low text contrast on `craft-ui`'s disabled Primary button in dark mode.
- All other screens (`dashboard`, `bibliography`, `settings-*`, `build`, `editor`, `reading`, `history`, `gallery`) show clear visual improvements (crisper light-mode borders, no cramped/truncated project-search controls, uniform dropdowns, unfaded build dialog) with no regressions.

### Verdict
- **Step 1 (dialog):** Mostly meets modern desktop standards in the editor view, though `show_dashboard_screen` and `show_history_screen` still need the same `ui.scope` isolation around `ui.disable()` so their confirmation dialogs don't fade.
- **Step 2 (inputs on the kit):** Yes—widths, alignment, placeholders, and both-theme borders are consistent and desktop-grade across the app, pending the palette initial-focus regression and dark-mode disabled Primary button contrast fix.
