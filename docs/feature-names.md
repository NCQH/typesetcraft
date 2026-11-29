# Feature and product names

**Updated:** 2026-11-28. This file records the naming check from
[`standards/naming.md`](https://github.com/storytold/craft-contrib/blob/main/standards/naming.md)
for names this project uses. It is a record of a check, not legal advice.

## TypesetCraft (display name)

- **Date:** 2026-11-27
- **Decision:** use **TypesetCraft** as the product name and technical id: the `typesetcraft` crate
  names and binary, the `ai.storyteller.typesetcraft` app id, `typesetcraft.toml`, and the per-user
  recovery directory. This is a breaking rename from the original technical ids.
- **Why:** "Typeset" is an ordinary descriptive verb for what the app does with both LaTeX and
  Typst, so the name does not privilege one format or use either format's name in the product
  label. Format names remain in compatibility statements ("opens LaTeX and Typst projects").
- **Rejected alternatives:** `LaTeXCraft` (names one format and one product), `TypTexCraft`
  (names two products, easy to misread as "type text", hard to pronounce and dictate),
  `ManuscriptCraft` (close to WordCraft's word-processing meaning).

### Search performed

- Exact-phrase web search for "TypesetCraft" on 2026-11-27: no exact-match software product found.
- The component word "Typeset" is used by unrelated products: Typeset.com / SamCart (design and
  content platform), typeset.us (web typography), and typeset.im (a LaTeX editor, the closest
  adjacency). "Typecraft" is a different compound used by a typography tool.
- **Open before a public release or an upstream RFC:** owner trademark lists, USPTO / EUIPO
  eSearch / TMview, and the WIPO Global Brand Database, for "TypesetCraft" and obvious variants.
  Until those are recorded with findings, do not present the name as cleared.
- **Where used:** window title, About, welcome screen, README, docs, CLI help, samples,
  attribution and notices.

## Format names

LaTeX and Typst are the user's formats. Use their names in descriptions, file filters, help and
compatibility statements, not as our feature's name. "LaTeX" and "Typst" remain in technical
crate names, file extensions and existing stored ids.
