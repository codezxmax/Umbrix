#!/bin/sh
# Instala Umbrix en Linux y macOS, sin permisos de administrador:
#   curl -fsSL https://raw.githubusercontent.com/codezxmax/Umbrix/main/install.sh | sh
# Deja el programa en ~/.umbrix/bin. Con UMBRIX_VERSION=v1.3.0 instala esa versión.
set -eu

repo="codezxmax/Umbrix"
dest="${UMBRIX_HOME:-$HOME/.umbrix}"

fail() {
    echo "Error: $1" >&2
    exit 1
}

command -v curl >/dev/null 2>&1 || fail "se necesita curl"

case "$(uname -s)-$(uname -m)" in
    Linux-x86_64) target="linux-x86_64" ;;
    Darwin-arm64) target="macos-aarch64" ;;
    Darwin-x86_64) target="macos-x86_64" ;;
    *) fail "no hay una descarga para $(uname -s) $(uname -m). Compila desde el código: https://github.com/$repo" ;;
esac

file="umbrix-$target.tar.gz"
if [ -n "${UMBRIX_VERSION:-}" ]; then
    base="https://github.com/$repo/releases/download/$UMBRIX_VERSION"
else
    base="https://github.com/$repo/releases/latest/download"
fi

tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT

echo "Descargando $file ..."
curl -fsSL --proto '=https' -o "$tmp/$file" "$base/$file" || fail "no se pudo descargar $base/$file"
curl -fsSL --proto '=https' -o "$tmp/$file.sha256" "$base/$file.sha256" || fail "no se pudo descargar la suma SHA-256"

expected="$(cut -d ' ' -f 1 "$tmp/$file.sha256")"
if command -v sha256sum >/dev/null 2>&1; then
    actual="$(sha256sum "$tmp/$file" | cut -d ' ' -f 1)"
else
    actual="$(shasum -a 256 "$tmp/$file" | cut -d ' ' -f 1)"
fi
[ -n "$expected" ] && [ "$expected" = "$actual" ] || fail "la descarga no coincide con su suma SHA-256"

tar -xzf "$tmp/$file" -C "$tmp"
mkdir -p "$dest/bin" "$dest/std"
cp "$tmp/umbrix/std/"*.urx "$dest/std/"
# Se renombra al final: así se puede actualizar aunque umbrix esté en uso.
cp "$tmp/umbrix/umbrix" "$dest/bin/umbrix.nuevo"
chmod 755 "$dest/bin/umbrix.nuevo"
mv -f "$dest/bin/umbrix.nuevo" "$dest/bin/umbrix"

echo "Instalado: $("$dest/bin/umbrix" --version) en $dest/bin"
case ":$PATH:" in
    *":$dest/bin:"*) ;;
    *)
        echo
        echo "Para usarlo desde cualquier carpeta agrega esta línea a tu ~/.bashrc o ~/.zshrc:"
        echo "  export PATH=\"$dest/bin:\$PATH\""
        ;;
esac
