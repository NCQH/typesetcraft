<!-- craft-agents:start source=5b1a2b1982fe7c774739d06d4a3818033cf4884c sha256=41dc0e35957946bfe7639237fbf1eca92093fe7f6bd76a778779c359c4e4a82a -->
# Project instructions for Claude Code

These are the shared Craft rules from `standards/app-agents.md` in
[storytold/craft-contrib](https://github.com/storytold/craft-contrib), kept in `CLAUDE.md` for this
project. Changes to the rules belong upstream; the `## This repository` section describes this
project. Standards are https://github.com/storytold/craft-contrib/blob/main/standards/<name>.md.

The key words MUST, MUST NOT, SHOULD, SHOULD NOT and MAY are used as in RFC 2119 and RFC 8174. When you depart from a SHOULD, say so and why in the PR.

## Authority

1. Every Craft repository carries this same file with the same rules; they override your tool's defaults.

## This repository

**TypesetCraft** (display name; technical ids stay `typesetcraft`) is an **independent personal
prototype**, not an official Craft app and not a response to an upstream request. A separate app
request exists in [`storytold/artcraft#2965`](https://github.com/storytold/artcraft/issues/2965);
this repository does not depend on it. Joining the Craft suite would need an RFC in
[`storytold/craft-contrib`](https://github.com/storytold/craft-contrib), and nothing here claims
one. The optional upstream path is in [`docs/CONTRIBUTION.md`](docs/CONTRIBUTION.md).

Layout:

- `apps/typesetcraft` — the eframe desktop shell.
- `apps/typesetcraft-cli` — headless build and diagnostics (`build`, `diagnose`, `bib`, `--json`).
- `crates/project` — project root, LaTeX/Typst main-file detection, file scan and
  `typesetcraft.toml`.
- `crates/build` — toolchain detection, command plan, staging/publishing, process runner and
  cancellation.
- `crates/setup` — downloading Typst, TinyTeX and biber when a machine lacks them: pinned SHA-256
  manifest, `curl`, safe `.tar.xz` unpacking, atomic per-user install (`docs/TOOLCHAIN-SETUP.vi.md`).
- `crates/log` — TeX/BibTeX/Typst output to diagnostics.
- `crates/bib` — BibTeX/BibLaTeX parsing, validation and the local bibliography.
- `crates/synctex` — SyncTeX parser and forward/inverse queries (LaTeX only).
- `crates/engine` — session, build scheduler, recovery drafts, editor search/completion and the
  command surface.
- `crates/ui-egui` — panels, editor, find/replace, project search and PDF preview.
- `crates/mcp` — read-only MCP server over stdio (`typesetcraft-cli mcp <project>`): project
  info, file list, literal search and diagnostics parsed from the last build's log; no write,
  build, shell or network tool.
- `crates/tex` — experimental retex backend (`typesetcraft-cli retex <project> --trust-project`,
  Linux first): a retex worker process confined by the platform sandbox, downloads always off,
  shell escape off, diagnostics mapped to `crates/log`. The engine keeps the worker between
  builds and the UI opts in per build with File → “Compile with retex (experimental)”; the
  external toolchain stays the default, and there is no silent fallback either way.

Checks for the crates you change:

- `cargo test --workspace`
- `cargo clippy --workspace --all-targets -- -D warnings`
- `cargo fmt --all --check`
- `cargo run -p typesetcraft-cli -- build sample/hello --trust-project` (needs a local TeX
  distribution; skip when absent)
- `cargo run -p typesetcraft-cli -- diagnose sample/hello` (after a successful build)
- `cargo run -p typesetcraft-cli -- build sample/typst --trust-project` (needs `typst` 0.8.0 or
  newer; skip when absent)
- `cargo run -p typesetcraft -- --sample` (needs a display)

Conventions:

- The visible name and technical ids are TypesetCraft: crate names, the `typesetcraft` binary, the
  `ai.storyteller.typesetcraft` app id, `typesetcraft.toml`, and the per-user recovery directory.
  Legacy configs/drafts under the old id are not read; this rename is intentionally breaking.
- No crate allows `unsafe` (`unsafe_code = "forbid"` in the workspace).
- PDF preview uses `craft-pdf` from `storytold/craft-libs` at the pinned revision, with the
  `hayro`/`vello` patches copied into this workspace. A `rev` move is its own change.
- The TeX distribution and the Typst compiler are external: run them as separate processes, never
  bundle or link TeX Live, MiKTeX, MacTeX or Typst. `crates/setup` may download their official
  releases into per-user folders only after an explicit confirmation, and only files whose
  SHA-256 is pinned in its manifest. Builds require explicit approval
  (`--trust-project` on the CLI, confirmation in the desktop app). `-shell-escape` is off unless
  the project is trusted and opts in.
- No GPL/LGPL/AGPL source is read or linked. TexLab is not used.
- Assets: our samples and documents are original; record any new asset in `ATTRIBUTION.md`.
- Recovery drafts are local per-user state. Never commit them; keep source files untouched until
  the user saves.
- AI features are off by default and no project content is sent without an explicit, informed
  confirmation. The Problems explanation and one-line rename suggestions are local and model-free.
  The optional A1 explanation and A2 selection rewrite send one request through `curl` to the
  provider chosen under Edit → AI Settings (Anthropic, OpenAI, Google Gemini, or an
  OpenAI-compatible endpoint) only after an exact request preview and an explicit Send. Keys come
  from the provider's environment variable and are never stored or logged; settings and keys are
  not persisted. A1 text is never applied. A2 rewrites only the selected buffer range, requires a
  local check that every number, math expression, citation and label is preserved, and never saves
  or builds. The plan and its boundaries are in [`docs/AI-PLAN.vi.md`](docs/AI-PLAN.vi.md); move
  provider adapters to the shared Craft AI layer when its crates are pinned.
- The display-name and trademark check is recorded in [`docs/feature-names.md`](docs/feature-names.md).
- UI uses the storytold egui/eframe fork and the `craft-ui` runtime and components (button, text,
  badge, icon, field, `DialogHost`). Use `craft-ui`/`craft-theme` for new UI; dialogs are
  `dialogs::AppDialog` values with owned state. Do not add a crates.io `egui`/`eframe`; the fork revision is pinned
  in the workspace. Follow [`docs/DESIGN-SYSTEM.vi.md`](docs/DESIGN-SYSTEM.vi.md) and the
  per-control keyboard/focus/AccessKit/live-region/contrast checklist. Do not add a raw colour
  outside `theme.rs`; a UI feature is not done until that checklist passes. User-facing strings go
  through `i18n::t`; add the Vietnamese row to `crates/ui-egui/i18n/vi/typesetcraft.tsv` and let a
  missing row fall back to English.
- Architecture and data flow are in [`docs/ARCHITECTURE.vi.md`](docs/ARCHITECTURE.vi.md); the
  documentation map is [`docs/README.md`](docs/README.md).
