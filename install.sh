#!/bin/sh
# Instala a última versão do devtator.
#   curl -fsSL https://raw.githubusercontent.com/mateusgomst/devtator/main/install.sh | sh
#
# Debian, Ubuntu e derivados: instala o .deb (pede sudo).
# Outras distros, ou sem sudo: põe o binário em ~/.local/bin.
set -eu

url=${DEVTATOR_URL:-https://github.com/mateusgomst/devtator/releases/latest/download}

fail() {
    echo "devtator: $1" >&2
    exit 1
}

has() {
    command -v "$1" > /dev/null 2>&1
}

# baixa $1 em $tmp e confere com o SHA256SUMS da mesma versão
download() {
    for file in "$1" SHA256SUMS; do
        if has curl; then
            curl -fsSL -o "$tmp/$file" "$url/$file"
        elif has wget; then
            wget -qO "$tmp/$file" "$url/$file"
        else
            fail "preciso do curl ou do wget"
        fi || fail "não consegui baixar $url/$file"
    done
    grep "  $1\$" "$tmp/SHA256SUMS" > "$tmp/sum" || fail "$1 não está no SHA256SUMS"
    (cd "$tmp" && sha256sum -c sum > /dev/null 2>&1) || fail "o arquivo baixado não confere com o SHA-256"
}

# tudo numa função: se o download deste script cair no meio, nada roda pela metade
main() {
    [ "$(uname -s)" = Linux ] || fail "por enquanto, só funciona no Linux"
    case $(uname -m) in
        x86_64 | amd64) ;;
        *) fail "por enquanto, só há versão para x86_64. Dá para compilar do código" ;;
    esac

    root=
    [ "$(id -u)" = 0 ] || root=sudo
    tmp=$(mktemp -d)
    trap 'rm -rf "$tmp"' EXIT

    if [ -f /etc/debian_version ] && has dpkg && { [ -z "$root" ] || has sudo; }; then
        download devtator_amd64.deb
        echo "Instalando o pacote${root:+ (o sudo pode pedir a sua senha)}"
        $root dpkg -i "$tmp/devtator_amd64.deb" > /dev/null
    else
        download devtator-linux-x86_64.tar.gz
        bin=$HOME/.local/bin
        mkdir -p "$bin"
        tar -xzf "$tmp/devtator-linux-x86_64.tar.gz" -C "$tmp" devtator
        chmod 755 "$tmp/devtator"
        mv -f "$tmp/devtator" "$bin/devtator"
        # `dev` só se o nome estiver livre, ou já for nosso
        if [ ! -e "$bin/dev" ] && [ ! -L "$bin/dev" ]; then
            ln -s devtator "$bin/dev"
        fi
        case ":$PATH:" in
            *":$bin:"*) ;;
            *) echo "Falta pôr $bin no PATH. Por exemplo, no ~/.profile: export PATH=\"\$HOME/.local/bin:\$PATH\"" ;;
        esac
    fi
    echo "Pronto. Abra com: dev"
}

main
