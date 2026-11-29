# Material Symbols

SVGs from Google's Material Symbols (Outlined, weight 400, 24 px). The only change is the
`viewBox`, tightened from `0 -960 960 960` to `80 -880 800 800` so the glyph fills the icon box
like the craft-ui catalog does. Source:
<https://github.com/google/material-design-icons>, path
`symbols/web/<name>/materialsymbolsoutlined/<name>_24px.svg`. Licence: Apache-2.0 (see
`LICENSE-APACHE` at the repository root). Provenance is recorded in `ATTRIBUTION.md`.

They are registered in `src/icons.rs` as a craft-ui app icon set under the `ms_` prefix. To add
one, fetch the same path for the new name, add it here and to the list in `icons.rs`.
