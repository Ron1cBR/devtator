#!/usr/bin/env bash
# Gera em target/dist os arquivos de uma versão: o .deb, o .tar.gz e o SHA256SUMS.
# Os nomes não levam a versão: assim o link releases/latest/download/... nunca muda.
set -euo pipefail
cd "$(dirname "$0")/.."

# musl: binário estático, que não depende da glibc de quem instala
target=x86_64-unknown-linux-musl
cargo build --release --locked --target "$target"
bin=target/$target/release/devtator

version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
dist=target/dist
pkg=target/deb/devtator

rm -rf "$pkg" "$dist"
mkdir -p "$dist" "$pkg/DEBIAN" "$pkg/usr/bin" "$pkg/usr/share/devtator/themes" "$pkg/usr/share/doc/devtator"
chmod -R u=rwX,go=rX "$pkg"
install -m 755 "$bin" "$pkg/usr/bin/devtator"
install -m 644 themes/*.toml "$pkg/usr/share/devtator/themes/"
install -m 644 LICENSE "$pkg/usr/share/doc/devtator/copyright"
ln -s devtator "$pkg/usr/bin/dev"

cat > "$pkg/DEBIAN/control" <<EOF
Package: devtator
Version: $version
Architecture: amd64
Maintainer: Mateus Gomes <mateusgomes9119@gmail.com>
Installed-Size: $(du -sk "$pkg/usr" | cut -f1)
Recommends: git, xclip | wl-clipboard
Section: devel
Priority: optional
Homepage: https://github.com/mateusgomst/devtator
Description: Launcher de terminal para abrir projetos com um harness de IA
 Escolha o projeto pelo teclado e abra o Claude Code, o Codex ou o Kiro nele,
 com o git diff e um terminal ao lado.
EOF

# xz: o padrão do Ubuntu (zstd) não abre no dpkg de Debian mais antigo
dpkg-deb -Zxz --build --root-owner-group "$pkg" "$dist/devtator_amd64.deb" > /dev/null
tar -czf "$dist/devtator-linux-x86_64.tar.gz" --owner=0 --group=0 --mode=u=rwX,go=rX \
    -C "$(dirname "$bin")" devtator -C "$PWD" LICENSE
(cd "$dist" && sha256sum devtator_amd64.deb devtator-linux-x86_64.tar.gz > SHA256SUMS)

echo "devtator $version em $dist"
echo "Instale com: sudo dpkg -i $dist/devtator_amd64.deb"
