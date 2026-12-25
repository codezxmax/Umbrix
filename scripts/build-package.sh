#!/bin/sh
# Genera target/umbrix-<sistema>-<arquitectura>.tar.gz y su suma SHA-256.
# Uso: scripts/build-package.sh [triple de Rust, si se compila para otra arquitectura]
set -eu
cd "$(dirname "$0")/.."

triple="${1:-$(rustc -vV | sed -n 's/^host: //p')}"
case "$triple" in
    x86_64-unknown-linux-*) name="linux-x86_64" ;;
    aarch64-apple-darwin) name="macos-aarch64" ;;
    x86_64-apple-darwin) name="macos-x86_64" ;;
    *) echo "Sistema sin paquete: $triple" >&2; exit 1 ;;
esac

cargo build --release --locked -p umbrix-cli --target "$triple"

stage="target/paquete"
rm -rf "$stage"
mkdir -p "$stage/umbrix"
cp "target/$triple/release/umbrix" "$stage/umbrix/"
cp -R std LICENSE README.md CHANGELOG.md "$stage/umbrix/"

file="umbrix-$name.tar.gz"
tar -czf "target/$file" -C "$stage" umbrix
cd target
if command -v sha256sum >/dev/null 2>&1; then
    sha256sum "$file" > "$file.sha256"
else
    shasum -a 256 "$file" > "$file.sha256"
fi
cat "$file.sha256"
