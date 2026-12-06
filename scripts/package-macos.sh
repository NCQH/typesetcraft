#!/bin/sh
# Native, unsigned macOS preview; no compiler distribution is bundled.
set -eu
cd "$(dirname "$0")/.."
[ "$(uname -s)" = Darwin ] || { printf '%s\n' 'macOS is required' >&2; exit 1; }
version=$(python3 -c 'import tomllib; print(tomllib.load(open("Cargo.toml", "rb"))["workspace"]["package"]["version"])')
arch=$(uname -m)
out="$PWD/target/packages"
mkdir -p "$out"
stage=$(mktemp -d "$out/macos.XXXXXX")
trap 'rm -rf "$stage"' EXIT HUP INT TERM
cargo build --locked --release -p typesetcraft -p typesetcraft-cli
app="$stage/TypesetCraft.app/Contents"
mkdir -p "$app/MacOS" "$app/Resources"
cp target/release/typesetcraft "$app/MacOS/"
cp target/release/typesetcraft-cli "$stage/"
cp LICENSE-MIT LICENSE-APACHE NOTICE ATTRIBUTION.md "$stage/"
cat > "$app/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleExecutable</key><string>typesetcraft</string>
<key>CFBundleIdentifier</key><string>ai.storyteller.typesetcraft</string>
<key>CFBundleName</key><string>TypesetCraft</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleShortVersionString</key><string>$version</string>
<key>CFBundleVersion</key><string>$version</string>
<key>NSHighResolutionCapable</key><true/>
</dict></plist>
EOF
plutil -lint "$app/Info.plist"
codesign --force --deep --sign - "$stage/TypesetCraft.app"
"$stage/typesetcraft-cli" version
"$stage/typesetcraft-cli" setup --help
cat > "$stage/README-macOS.txt" <<EOF
TypesetCraft macOS $arch preview
Copy TypesetCraft.app into Applications. This preview is ad-hoc signed, not Developer ID signed
or notarized; Gatekeeper may block launch. Only approve it if you trust this download.
The standalone CLI is typesetcraft-cli. No TeX or Typst is bundled.
The Sample shortcut needs the source checkout. Open or create a project instead.
Built on macOS $(sw_vers -productVersion); native $arch only, not a universal binary.
EOF
package="typesetcraft_${version}_macos_${arch}.zip"
(cd "$stage" && ditto -c -k --sequesterRsrc . "$out/$package")
(cd "$out" && shasum -a 256 "$package" > "$package.sha256")
printf 'Package: %s\n' "$out/$package"
