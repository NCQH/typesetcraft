# Optional upstream path

TypesetCraft is an independent personal project. Nothing here is needed to build, use or publish
it. This page describes what it would take to propose the app to the Craft suite, if the author
ever decides to. It follows [`storytold/craft-contrib`](https://github.com/storytold/craft-contrib);
read the current rules there first, as they can change.

## 1. Before anything is posted

- A separate app request exists: [storytold/artcraft#2965](https://github.com/storytold/artcraft/issues/2965).
  This repository does not depend on it.
- Only the author posts comments, claims issues or opens PRs, from their own account. Nobody acts
  on their behalf without explicit instruction.
- Do not present the prototype as an official Craft app.

## 2. The RFC

Adding an app needs an RFC in `craft-contrib` with a 7-day comment period.

1. Read the decision process and the `app-agents`, `licences`, `clean-room` and `naming` standards.
2. Copy [`rfcs/0000-typesetcraft.md`](../rfcs/0000-typesetcraft.md) into a fork of `craft-contrib`,
   open a PR, then rename the file and title to the PR number.
3. Answer questions and amend the text. A different maintainer approves; never merge your own RFC.
4. If redirected (for example "make it a mode of another app"), adapt instead of building a
   parallel app.

The draft asks the questions that change the architecture: separate app or mode, external TeX or
embedded, native-first or WASM.

## 3. If the RFC is accepted

- **Repository:** own repo under `storytold`, the shared rules block in `AGENTS.md` (this repo keeps
  it in `CLAUDE.md`), `apps/*` + `crates/*`, edition 2024, every craft-libs crate on one `rev`,
  licence files and `ATTRIBUTION.md`, no `unsafe`.
- **Commands first:** stable command ids; panels change state only through commands; CLI and MCP
  share them. MCP refuses paths outside its read/write roots.
- **UI:** translated strings with English keys, theme tokens, keyboard and accessible names for
  every control (see [DESIGN-SYSTEM.vi.md](DESIGN-SYSTEM.vi.md)).
- **Packaging:** app id `ai.storyteller.typesetcraft`, binaries `typesetcraft` and
  `typesetcraft-cli`, the launcher's existing formats, our own icons and screenshots.

## 4. Working rules upstream

One claimed issue per PR, no drive-by refactors, a failing test for every bug fix, report which
checks ran, no workflow changes in feature PRs, no GPL/LGPL/AGPL source, no copied templates, fonts
or wording, and partial features say so in the UI, CLI and automation results.
