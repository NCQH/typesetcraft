#!/bin/sh
# Prints the size and the SHA-256 GitHub publishes for each release file that
# crates/setup/src/manifest.rs pins, so a version bump can be checked against it.
# Usage: scripts/toolchain-manifest.sh [TYPST_TAG] [TINYTEX_TAG]   (needs `gh`)
set -eu
typst=${1:-v0.15.1}
tinytex=${2:-v2026.11}
echo "Typst $typst"
gh api "repos/typst/typst/releases/tags/$typst" \
  --jq '.assets[] | select(.name | test("(linux-musl|apple-darwin)\\.tar\\.xz$")) | "  \(.name) \(.size) \(.digest)"'
echo "TinyTeX $tinytex"
gh api "repos/rstudio/tinytex-releases/releases/tags/$tinytex" \
  --jq '.assets[] | select(.name | test("^TinyTeX-1-(linux|darwin).*\\.tar\\.xz$")) | "  \(.name) \(.size) \(.digest)"'
