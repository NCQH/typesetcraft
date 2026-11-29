# Attribution

Every asset in this repository is original work or is used under a licence that permits it. The
provenance is recorded here in the same change that adds the asset.

| Path | What it is | Author / source | Licence |
|---|---|---|---|
| `sample/hello/main.tex`, `sample/hello/sections/method.tex` | Original sample LaTeX document | TypesetCraft contributors | MIT OR Apache-2.0 |
| `sample/bibliography/main.tex`, `sample/bibliography/references.bib` | Original bibliography sample with fictional entries | TypesetCraft contributors | MIT OR Apache-2.0 |
| `sample/typst/main.typ`, `sample/typst/introduction.typ` | A Field Note, a two-file Typst sample | TypesetCraft contributors, written for this prototype without external assets | MIT OR Apache-2.0 |
| `LICENSE-MIT`, `LICENSE-APACHE` | Standard licence texts | SPDX / the respective licence authors | MIT / Apache-2.0 |
| `docs/*.md`, `rfcs/0000-typesetcraft.md` | Original project documents | TypesetCraft contributors | MIT OR Apache-2.0 |
| `docs/images/dashboard.png`, `docs/images/editor.png`, `docs/images/visual.png` | Screenshots of this prototype (2026-11-29) | TypesetCraft contributors | MIT OR Apache-2.0 |
| `crates/ui-egui/assets/fonts/Inter-Regular.otf`, `Inter-Medium.otf`, `Inter-SemiBold.otf` | Inter interface faces, copied from Debian `fonts-inter` (`/usr/share/fonts/opentype/inter/`) | Rasmus Andersson | SIL Open Font License 1.1 (`Inter-OFL.txt`) |
| `crates/ui-egui/assets/fonts/JetBrainsMono-Regular.ttf`, `JetBrainsMono-Bold.ttf` | Code font for the editor and raw log, unmodified from release v2.304 (`JetBrainsMono-2.304.zip`, SHA-256 `6f6376c6…7bbf`, <https://github.com/JetBrains/JetBrainsMono/releases/tag/v2.304>), fetched 2026-11-28 | The JetBrains Mono Project Authors | SIL Open Font License 1.1 (`JetBrainsMono-OFL.txt`) |
| `crates/ui-egui/icons/material/*.svg` | 45 Material Symbols (Outlined, weight 400, 24 px; 9 unused ones removed 2026-11-28); only the `viewBox` is tightened from `0 -960 960 960` to `80 -880 800 800` to drop the built-in 2 px margin. `remove.svg` (zoom out, 2026-11-29) is modified: the horizontal bar of `add.svg`'s path alone | Google, <https://github.com/google/material-design-icons> (`symbols/web/<name>/materialsymbolsoutlined/<name>_24px.svg`), fetched 2026-11-28 (4 more on the same day: `format_list_numbered`, `table_chart`, `special_character`, `bookmark`, `upload`) | Apache-2.0 (`LICENSE-APACHE`) |
| `crates/ui-egui/tests/snapshots/setup-list-dark.png`, `setup-confirm-light.png` | Snapshot baselines of the Install compilers dialog, rendered by the tests (2026-11-29) | TypesetCraft contributors | MIT OR Apache-2.0 |
| `assets/brand/TypesetCraft-AppIcon.svg`, `TypesetCraft-Icon-Monochrome.svg`, `TypesetCraft-Horizontal-Light.svg`, `TypesetCraft-Horizontal-Dark.svg` | TypesetCraft logo set: app icon (window and taskbar), monochrome mark, and light/dark horizontal wordmarks. Original artwork made for this project (2026-11-29), unmodified. The wordmarks set their name as SVG `<text>` in Inter (falling back to system sans-serif); the app draws the mark as vectors in `crates/ui-egui/src/icons.rs` from the same coordinates | TypesetCraft contributors | MIT OR Apache-2.0 |

## Dependencies

Dependencies are resolved by Cargo and keep their own licences. The important ones for the
prototype are:

| Crate | Purpose | Licence | Source |
|---|---|---|---|
| `craft-svg` (`draw`: usvg/resvg 0.48.1) | Rasterising the app icon for the window | MIT OR Apache-2.0 (usvg/resvg: Apache-2.0 OR MIT) | <https://github.com/storytold/craft-libs> |
| `craft-pdf` | PDF opening, interpretation and rasterization | MIT OR Apache-2.0 | <https://github.com/storytold/craft-libs> |
| `craft-ui`, `craft-theme`, `craft-i18n` | UI runtime, tokens, icons, translations | MIT OR Apache-2.0 | <https://github.com/storytold/craft-libs> |
| `hayro` (patched) | PDF reader used by craft-pdf | MIT OR Apache-2.0 | <https://github.com/storytold/craft-libs> |
| `vello_cpu`, `vello_common` | CPU rasterization | MIT OR Apache-2.0 | <https://github.com/storytold/craft-libs> |
| `egui`, `eframe` | Native UI | MIT OR Apache-2.0 | <https://github.com/emilk/egui> |
| `rfd` | Native file dialogs | MIT OR Apache-2.0 | <https://github.com/PolyMeilex/rfd> |
| `regex`, `serde`, `toml`, `flate2` | Parsing, serialization, compression | MIT OR Apache-2.0 | crates.io |
| `sha2` | SHA-256 of downloaded compiler archives | MIT OR Apache-2.0 | <https://github.com/RustCrypto/hashes> |
| `tar` | Reading downloaded `.tar` archives (unpacked entry by entry, never with its own `unpack`) | MIT OR Apache-2.0 | <https://github.com/alexcrichton/tar-rs> |
| `lzma-rust2` (`xz`) | Decompressing downloaded `.tar.xz` archives, in Rust | Apache-2.0 | <https://github.com/hasenbanck/lzma-rust2> |
| `ctrlc` (with `termination`) | Ctrl+C and SIGTERM in the CLI, to stop a build's compiler processes | MIT OR Apache-2.0 | <https://github.com/Detegr/rust-ctrlc> |

Typst and TinyTeX (with TeX Live's biber and biblatex) are not part of the app or this repository:
`typesetcraft-cli setup` and **Help → Install compilers…** download their official releases into
the user's folders on request, and they keep their own licences (Typst: Apache-2.0; TinyTeX:
GPL-2.0 and the licences of the TeX Live packages it holds). TypesetCraft only runs them as
separate programs.

No template or sample from another product is included. The interface icons are Google's open-source
Material Symbols, the same family Overleaf uses, taken from Google's repository (not from Overleaf's
source) under Apache-2.0. The bundled Inter faces are used
under the SIL Open Font License; the licence text sits beside them. The app icon and
wordmarks in `assets/brand/` are original work made for this project.
