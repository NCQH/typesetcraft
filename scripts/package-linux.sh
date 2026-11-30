#!/bin/sh
# Build a native Debian/Ubuntu package; compilers remain optional external programs.
set -eu
cd "$(dirname "$0")/.."
[ "$(uname -s)" = Linux ] || { echo 'Linux is required' >&2; exit 1; }
for tool in cargo dpkg-deb dpkg-shlibdeps desktop-file-validate; do
  command -v "$tool" >/dev/null || { echo "Missing packaging tool: $tool" >&2; exit 1; }
done
version=$(sed -n 's/^version = "\([^"]*\)"/\1/p' Cargo.toml | head -1)
[ -n "$version" ] || { echo 'Missing workspace version' >&2; exit 1; }
arch=$(dpkg --print-architecture)
out="$PWD/target/packages"
mkdir -p "$out"
stage=$(mktemp -d "$out/stage.XXXXXX")
trap 'rm -rf "$stage"' EXIT HUP INT TERM
chmod 755 "$stage"
cargo build --locked --release -p typesetcraft -p typesetcraft-cli
install -Dm755 target/release/typesetcraft "$stage/usr/bin/typesetcraft"
install -Dm755 target/release/typesetcraft-cli "$stage/usr/bin/typesetcraft-cli"
strip "$stage/usr/bin/typesetcraft" "$stage/usr/bin/typesetcraft-cli"
install -Dm644 packaging/linux/ai.storyteller.typesetcraft.desktop "$stage/usr/share/applications/ai.storyteller.typesetcraft.desktop"
desktop-file-validate "$stage/usr/share/applications/ai.storyteller.typesetcraft.desktop"
install -Dm644 assets/brand/TypesetCraft-AppIcon.svg "$stage/usr/share/icons/hicolor/scalable/apps/ai.storyteller.typesetcraft.svg"
for file in LICENSE-MIT LICENSE-APACHE NOTICE ATTRIBUTION.md; do
  install -Dm644 "$file" "$stage/usr/share/doc/typesetcraft/$file"
done
# Compute ABI dependencies from the actual binaries instead of guessing library versions.
mkdir -p "$stage/debian" "$stage/DEBIAN"
printf 'Source: typesetcraft\nSection: editors\nPriority: optional\nMaintainer: TypesetCraft contributors <noreply@users.noreply.github.com>\n\nPackage: typesetcraft\nArchitecture: any\nDescription: Local-first LaTeX and Typst editor\n' > "$stage/debian/control"
deps=$(cd "$stage" && dpkg-shlibdeps -O -eusr/bin/typesetcraft -eusr/bin/typesetcraft-cli | sed -n 's/^shlibs:Depends=//p')
[ -n "$deps" ] || { echo 'Could not determine runtime dependencies' >&2; exit 1; }
cat > "$stage/DEBIAN/control" <<EOF
Package: typesetcraft
Version: $version
Architecture: $arch
Section: editors
Priority: optional
Maintainer: TypesetCraft contributors <noreply@users.noreply.github.com>
Homepage: https://github.com/NCQH/typesetcraft
Depends: $deps, curl, ca-certificates, libegl1, libgl1, libx11-6, libxcursor1, libxi6, libxrandr2, libxkbcommon0, libwayland-client0
Recommends: xdg-desktop-portal
Installed-Size: $(du -sk "$stage/usr" | cut -f1)
Description: Local-first LaTeX and Typst editor
 Native desktop editor with PDF preview and a headless CLI.
 TeX and Typst are external tools, not bundled in this package.
 Use Help > Install compilers to install missing compilers on request.
EOF
rm -r "$stage/debian"
package="$out/typesetcraft_${version}_${arch}.deb"
dpkg-deb --root-owner-group --build "$stage" "$package"
(cd "$out" && sha256sum "$(basename "$package")" > "$(basename "$package").sha256")
printf '\nPackage: %s\n' "$package"
