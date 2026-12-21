#!/usr/bin/env bash
# Gera target/devtator_<versão>_<arch>.deb com /usr/bin/devtator e o link /usr/bin/dev.
set -euo pipefail
cd "$(dirname "$0")/.."

cargo build --release

version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
arch=$(dpkg --print-architecture)
pkg=target/deb/devtator
out="target/devtator_${version}_${arch}.deb"

rm -rf "$pkg"
mkdir -p "$pkg/DEBIAN" "$pkg/usr/bin" "$pkg/usr/share/devtator/themes"
install -m 755 target/release/devtator "$pkg/usr/bin/devtator"
install -m 644 themes/*.toml "$pkg/usr/share/devtator/themes/"
ln -s devtator "$pkg/usr/bin/dev"

cat > "$pkg/DEBIAN/control" <<EOF
Package: devtator
Version: $version
Architecture: $arch
Maintainer: Mateus Gomes <mateusgomes9119@gmail.com>
Description: Launcher de terminal para abrir projetos com um harness de IA
EOF

dpkg-deb --build --root-owner-group "$pkg" "$out"
echo "Instale com: sudo dpkg -i $out"
