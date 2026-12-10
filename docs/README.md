# TypesetCraft documentation

**Updated:** 2026-12-07. Every document here describes the code as it is today. Docs are in
Vietnamese except this map, the contribution path and the naming record.

| Document | Read it for |
|---|---|
| [PRODUCT.vi.md](PRODUCT.vi.md) | What the app is, what works today, what is out of scope |
| [ARCHITECTURE.vi.md](ARCHITECTURE.vi.md) | Crates, data flow, storage, commands, security, decisions, tech debt |
| [DESIGN-SYSTEM.vi.md](DESIGN-SYSTEM.vi.md) | Colour layers, sizes, type, icons, widgets, layout, shortcuts, UI checklist |
| [UI-PLAN.vi.md](UI-PLAN.vi.md) | UI plan: verified Preview 2 baseline, Preview 3 lifecycle/UX (§1.1) and the Preview 4 backlog from the 10/12 review (§1.2), phases P0–P8 and V, performance budget, guards |
| [CRAFT.vi.md](CRAFT.vi.md) | Craft libraries in use, pinned revisions, candidates, cloud |
| [AI-PLAN.vi.md](AI-PLAN.vi.md) | AI boundaries, what exists (A0–A2), what comes later |
| [TOOLCHAIN-SETUP.vi.md](TOOLCHAIN-SETUP.vi.md) | Installing Typst, TinyTeX and biber when a machine lacks them: sources, checksums, folders, UI and CLI |
| [CONTRIBUTION.md](CONTRIBUTION.md) | Optional path to propose the app upstream |
| [feature-names.md](feature-names.md) | Display name and trademark check |
| [reviews/](reviews/) | UI reviews by agy and Codex: screens and kit (2026-11-28), P8 and Visual (2026-11-29); what was done about them is in UI-PLAN |

Screenshots: [dashboard](images/dashboard.png), [editor](images/editor.png),
[Visual editor](images/visual.png).

## Rules for these docs

- Describe what the code does now; mark planned work as planned.
- One home per topic: tokens in DESIGN-SYSTEM, decisions in ARCHITECTURE, plans in UI-PLAN. Link
  instead of copying.
- Update the "Updated" date and the facts when the code changes. Delete a document when it stops
  being true rather than keeping it as history.
