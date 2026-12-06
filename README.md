<h1>
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/brand/TypesetCraft-Horizontal-Dark.svg">
    <source media="(prefers-color-scheme: light)" srcset="assets/brand/TypesetCraft-Horizontal-Light.svg">
    <img alt="TypesetCraft" src="assets/brand/TypesetCraft-Horizontal-Light.svg" width="340">
  </picture>
</h1>

> **Independent prototype.** TypesetCraft is a personal project. It is not an official Craft app
> and was not built in response to an upstream request. A separate
> [app request](https://github.com/storytold/artcraft/issues/2965) exists; this repository does not
> depend on it. Joining the Craft suite would need an RFC in
> [storytold/craft-contrib](https://github.com/storytold/craft-contrib), and nothing here claims one.

A local-first LaTeX and Typst editor: projects are folders on your disk, builds use the TeX
distribution or `typst` you already have, and the PDF preview, SyncTeX, bibliography tools and
version history all run on your machine. Native Rust, built on the storytold egui fork and
`craft-ui`.

![Editor](docs/images/editor.png)

## Features

- **Dashboard:** projects with search, tags, archive and trash (metadata only; files are never
  deleted), new LaTeX/Typst projects, open folder, sample.
- **Editor:** tabs, file tree and outline, syntax colours, completion for commands, environments,
  citations, labels and files, go to definition (`F12`), equation preview, find/replace, project
  search, formatting toolbar (`Ctrl+B`, `Ctrl+I`), word count, command palette (`Ctrl+K`).
- **Visual editor:** the LaTeX source edited in place, as Overleaf's Visual mode: headings, lists,
  references and the title drawn formatted; the preamble, display formulas (typeset by your TeX
  once you approve compiling), tables and figures folded into blocks that open as source when the
  caret enters them. Code remains the default.
- **Compile** (`Ctrl+Enter`): `latexmk`, pdfLaTeX, XeLaTeX, LuaLaTeX or `typst` as external
  processes, in the background, cancellable; the last good PDF is kept; problems are clickable and
  explained locally; the raw log is searchable.
- **PDF:** zoom, thumbnails, colour inversion, text search and selection (mouse or keyboard), SyncTeX
  both ways (LaTeX), text exposed line by line to screen readers.
- **Safety:** autosave, atomic writes, crash-draft recovery, local snapshots with diff and restore,
  explicit approval before a project's first build, `-shell-escape` off by default.
- **Bibliography:** read and check `.bib` files, edit entries, import a DOI (Crossref), from a
  running Zotero, or from RIS/CSL-JSON files.
- **Optional AI** (off by default): explain a problem or rewrite a selection, always after showing
  the exact request. Keys come from environment variables and are never stored.
- English and Vietnamese UI, light and dark themes, keyboard access and screen-reader names for the controls.

Not included: real-time collaboration, cloud sync, comments/track changes, Git.
Details and limits: [docs/PRODUCT.vi.md](docs/PRODUCT.vi.md).

## Run it

Rust 1.98 or newer (including Windows dependencies for native filename comparison). The desktop app needs the usual Linux windowing libraries for `eframe`.
Building needs a local TeX distribution and/or `typst` 0.8+; tests do not.

```sh
cargo run -p typesetcraft                      # dashboard
cargo run -p typesetcraft -- --sample          # open the bundled sample
cargo run -p typesetcraft -- path/to/project   # or a folder / main file

cargo run -p typesetcraft-cli -- build sample/hello --trust-project [--timeout SECONDS] [--json]
cargo run -p typesetcraft-cli -- diagnose sample/hello
cargo run -p typesetcraft-cli -- bib sample/bibliography
```

Only build projects you trust: approval is not a sandbox, and TeX or Typst can read and write files
(Typst may also fetch packages).

## Linux package

On Debian/Ubuntu, build a native `.deb` with `./scripts/package-linux.sh`. It requires the Rust
build dependencies above plus `dpkg-dev`, `desktop-file-utils` and `binutils`. Packages and SHA-256
checksums are written to `target/packages/`. The package contains the desktop app, CLI, launcher
and icon, but no TeX/Typst distribution; install missing compilers through **Help → Install
compilers…** after opening the app.

Install the generated package with `sudo apt install ./target/packages/typesetcraft_0.1.0_amd64.deb`.
Runtime library dependencies are computed with `dpkg-shlibdeps`. A package built on Ubuntu 24.04
is not guaranteed to run on older distributions; build on the oldest distribution you support.
The installed app's Sample shortcut currently needs the source checkout; normal project folders
and new projects do not.

## Windows package

Run `./scripts/package-windows.ps1` in PowerShell 7 on Windows with the Rust MSVC toolchain and
Visual Studio C++ build tools installed. The portable x64 ZIP and checksum are written to
`target/packages/`. Extract the whole ZIP, then launch `typesetcraft.exe`; the CLI is
`typesetcraft-cli.exe`. Install Microsoft's Visual C++ 2015–2022 x64 runtime if needed.
The preview is unsigned and may trigger SmartScreen. Windows process cancellation currently
stops the direct child only, not the whole compiler process tree.

The **Release preview** workflow builds Linux and Windows on native runners and publishes a
GitHub prerelease only after both package jobs succeed. Push a new `vX.Y.Z-preview.N` tag or run
it manually with a new preview tag. The ZIP includes runtime notes and licenses; TeX and Typst
are never bundled.

## Develop

```sh
./scripts/ui-check.sh   # raw-colour guard, cargo fmt --check, clippy -D warnings, tests
```

CI runs the same script. Start with [docs/README.md](docs/README.md); project rules for agents are
in [CLAUDE.md](CLAUDE.md).

## License

MIT or Apache-2.0, at your option. Third-party assets are listed in
[ATTRIBUTION.md](ATTRIBUTION.md). Craft and ArtCraft names and logos belong to their owners.
