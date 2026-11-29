# RFC-0000: TypesetCraft — a local-first LaTeX authoring app

<!-- The file number is the pull request number. Rename this file to NNNN-typesetcraft.md and set
     RFC-NNNN in the title once the PR is open.

     This is an optional draft for an upstream proposal. TypesetCraft is an independent personal
     project; nothing in the application depends on this RFC. The upstream app request used the
     working name "LaTeXCraft"; this draft proposes the display name TypesetCraft. -->

## Summary

Add **TypesetCraft**, a Craft app for source-first scientific and technical authoring in LaTeX:
a native Rust editor with multi-file projects, real local compilation through the user's TeX
distribution, a PDF preview rendered by `craft-pdf`, log diagnostics, SyncTeX navigation, and
a bibliography workflow. The app follows the same rules as the other crafts: Rust only,
engine-first, command-driven, CLI and MCP surfaces, local-first, and no bundled third-party
application.

TypesetCraft is not a visual page-layout tool and not a WYSIWYG word processor. It edits `.tex`
source and compiles it with the toolchain the user already has.

## Motivation

LaTeX is still the default for papers, theses, grant proposals and technical reports. The
current options force a trade-off:

- cloud editors are convenient but upload the project and need a connection;
- classic desktop editors are capable but visually dated and hard to extend;
- editor + language-server setups need configuration and separate pieces;
- bibliography work happens in another application.

The Craft suite has no source-first scientific authoring app. DesignCraft is visual page layout,
WordCraft is WYSIWYG word processing, and PdfCraft starts after a PDF exists. An independent
upstream request, [storytold/artcraft#2965](https://github.com/storytold/artcraft/issues/2965),
describes the same gap and a three-phase scope. This RFC turns that gap into a concrete app
decision; it does not claim to originate from the request.

## Proposal

A new Craft app, `typesetcraft`, with:

- **Project** — open a folder, detect the main `.tex` (explicit setting, `\documentclass` +
  `\begin{document}`, common names, or a single file), file tree, tabs, save/recovery. Plain
  folders; an optional `typesetcraft.toml` holds local build settings only.
- **Editor** — LaTeX syntax highlighting, line numbers, outline, find/replace, go-to-definition
  for labels/refs/citations/includes, command/environment completion, snippets.
- **Build** — detect `latexmk`, `pdflatex`, `xelatex`, `lualatex`, `bibtex`, `biber`; prefer
  `latexmk`; build on demand and optionally on save; cancel stale builds; keep the last good
  PDF; never enable `-shell-escape` by default.
- **Diagnostics** — parse the TeX log and `.blg` into file/line diagnostics with short,
  original explanations; click to jump; raw log available.
- **PDF preview** — render with `craft-pdf`; continuous pages, zoom, fit width/page, preserve
  scroll and zoom across rebuilds.
- **SyncTeX** — forward and inverse navigation, from a parser written from the public format
  description.
- **CLI** — headless build and JSON diagnostics; MCP later, with confined automation roots.
- **Later milestones** — BibTeX/BibLaTeX editor and citation completion, DOI/arXiv import,
  Zotero local API, table/equation tools, our own templates, Git integration, optional
  literature search.

### Non-goals

- Bundling TeX Live, MiKTeX or MacTeX.
- A WYSIWYG replacement for LaTeX, or a full TeX macro expander.
- A visual layout app (DesignCraft), a word processor (WordCraft) or a PDF editor (PdfCraft).
- Cloud collaboration, accounts or mandatory network access in the first release.
- A plugin system, AI assistance or real-time collaboration before the core is stable.

## Why a separate app

- **Different document model.** A LaTeX project is a source tree with includes, macros,
  packages, a bibliography and a build graph. Rendering it is a batch process with logs and
  SyncTeX, not an interactive layout session.
- **Different failure mode.** TeX errors are reported in a log, with file/line context and
  multi-pass behaviour. DesignCraft and WordCraft have no build step.
- **Different users.** Researchers and students expect source control, citations, journal
  classes and a predictable PDF, not a page-layout canvas.
- **Different engine.** The user's TeX distribution, classes and fonts are the source of truth;
  a visual app's internal layout engine cannot substitute for them.

A mode inside DesignCraft would inherit a document model and UI that do not fit, and would make
both products harder to reason about.

## Architecture

Engine-first Cargo workspace, matching the other crafts:

```
apps/typesetcraft        eframe shell
apps/typesetcraft-cli    headless build + JSON diagnostics
crates/project         root, main-file detection, file tree, config
crates/tex             lossless lexer/CST, outline, completion, references
crates/build           toolchain detection, build plan, process runner
crates/log             TeX/BibTeX log → diagnostics
crates/synctex         SyncTeX parser and queries
crates/bib             BibTeX/BibLaTeX model and imports (later)
crates/engine          session, commands, build scheduler
crates/ui-egui         panels, editor, PDF preview
crates/mcp             MCP tools (later)
xtask                  layers/assets/wasm/parity
```

Boundaries:

1. **The TeX distribution stays external.** The app runs `latexmk`/engines as separate
   processes, in the project directory, with a vector of arguments (no shell interpolation).
   Nothing from TeX Live/MiKTeX/MacTeX is linked, bundled or shipped. `-shell-escape` is off
   unless the user explicitly opts in per project; `openout_any=p` is set where supported.
2. **`craft-pdf` renders.** Use the shared reader/interpreter/rasterizer (`read`, `interpret`,
   `raster`), pinned to the same `craft-libs` revision as the other apps, with the required
   `hayro*`/`vello*`/`linesweeper` patches copied into the workspace.
3. **Commands are the only mutation surface.** Stable ids and JSON parameters; panels, CLI and
   MCP go through the engine. The build worker is owned by the engine and tagged with a
   generation; only the newest result may publish.
4. **No GPL.** TexLab is GPL-3.0 and is not used, linked or bundled. Language features are ours,
   from public specs and our own command descriptions. We do not read GPL source.
5. **No bundled TeX assets.** Journal classes, packages, fonts and templates are not committed.
   The app detects what the user has installed; our templates are original work.
6. **Native first.** The core crates are portable, but the first release is desktop. WASM is
   deferred until there is a licence-compatible, offline-capable engine story (Tectonic WASM or
   an opt-in service); the README and UI say so.

## Licensing and clean room

- App code: MIT OR Apache-2.0, like the suite.
- Dependencies: only licences on `standards/licences.md`. No LPPL content is bundled; TeX
  distributions are external tools. No GPL/LGPL/AGPL code is read or linked.
- PDF: `craft-pdf`/`hayro`, MIT OR Apache-2.0.
- Assets: original icon and screenshots, recorded in `ATTRIBUTION.md`; no LaTeX logo, no
  journal templates, no copied documentation text.
- SyncTeX: implemented from the public format description, not from the C parser.
- Bibliography: our parser; no BibTeX Tidy code copied. CSL styles, if added, must be
  CC-BY-SA-4.0 with attribution.

## Naming

"LaTeX" is the name of a language and document format, as "PDF" is in PdfCraft. The app name does
not claim affiliation with or endorsement by the LaTeX Project, and uses no LaTeX logo. A
Microsoft Store product called "LaTeX Craft Pro" already exists; it is a different product, but
the naming check must include the "LaTeX Craft" variant. Before the app ships, run the check in
`standards/naming.md` (owner's trademark list, USPTO, EUIPO eSearch, TMview, WIPO) and record the
result in the app's `docs/feature-names.md` and the PR. If the check is unclear, ask a Craft
owner and prefer a name we own.

## Rollout

1. Accept this RFC.
2. Create `storytold/typesetcraft` with the shared rules block (`AGENTS.md` upstream;
   `CLAUDE.md` in this repository) and a `## This repository`
   section, the licences, `NOTICE`, `ATTRIBUTION.md` and CI calling `craft-common-actions`.
3. Land the first vertical slice: project open → build → PDF preview → diagnostics → SyncTeX →
   CLI JSON, with tests.
4. Add the app to `craft-launcher`'s catalog and the website, with icon, screenshots and release
   manifests.
5. Iterate in milestones: M1 usable IDE, M2 research workflow, M3 scale/collaboration.

## First milestone acceptance

- Opening the sample project and a real multi-file project works without configuration.
- A successful build produces a PDF rendered by `craft-pdf`; a failed build keeps the last good
  PDF and shows clickable diagnostics.
- Forward and inverse SyncTeX work on the sample.
- `typesetcraft-cli build --json` returns the same status and diagnostics headlessly.
- Toolchain absence is reported clearly; the app does not pretend to build.
- Checks: unit/integration tests, `cargo clippy -D warnings`, layers check, no production panic,
  no unsafe, licence/asset checks.

## Alternatives considered

1. **Extend DesignCraft.** Rejected: its document model is visual layout; TeX's source tree,
   build log and SyncTeX do not map onto it, and the result would complicate both apps.
2. **Extend WordCraft.** Rejected: WYSIWYG word processing is the opposite of source-first TeX.
3. **Bundle Tectonic.** Tectonic is MIT, but embeds XeTeX C/C++ and downloads a TeX Live bundle
   whose licences are not on the allowlist. It also bypasses the user's installed classes and
   fonts. It may become an optional engine later; it is not the default.
4. **Integrate TexLab.** TexLab is GPL-3.0. It cannot be linked, bundled or shipped, and its
   source cannot be read. We implement the language features ourselves.
5. **Ship only a CLI and let users keep their editor.** Rejected: it does not solve the
   integrated preview/diagnostics/bibliography problem this app exists for; the CLI remains an
   automation surface, not the product.

## Open questions

1. Separate app, or a mode of an existing app? This RFC argues separate.
2. Is an external TeX distribution acceptable as the only engine for the first release?
3. Is native-first acceptable, with WASM deferred?
4. Which phase-2 features are required before the first public release: bibliography, Git, MCP?
5. Does the name pass the naming review?

## What this RFC decides

That TypesetCraft is a Craft app; that its first release drives the user's external TeX
distribution and renders PDF with `craft-pdf`; that it is command-driven, local-first and
native-first; that TexLab, GPL code and bundled TeX assets are out of scope; and that the app
enters the suite through its own repository, launcher entry and website page after acceptance.
It does not decide the exact release date, the full bibliography feature set or the web engine.
