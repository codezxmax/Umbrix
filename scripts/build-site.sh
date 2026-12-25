#!/bin/sh
# Genera el sitio web en target/sitio. Para verlo:
#   scripts/build-site.sh && python3 -m http.server -d target/sitio 8000
# Necesita: rustup target add wasm32-unknown-unknown
set -eu
cd "$(dirname "$0")/.."

cargo build --release --locked -p umbrix-web --target wasm32-unknown-unknown

out="target/sitio"
mkdir -p "$out"
cp -R site/. "$out/"
cp examples/juego.urx "$out/ejemplos/"
cp target/wasm32-unknown-unknown/release/umbrix_web.wasm assets/umbrix-icon.svg docs/api.html "$out/"
echo "Sitio generado en $out"
