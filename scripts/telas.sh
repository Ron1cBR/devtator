#!/usr/bin/env bash
# Gera as imagens do README (docs/img/*.png) a partir da prévia das telas, com o Firefox.
# Rode depois de mudar docs/ui/preview.html.
set -euo pipefail
cd "$(dirname "$0")/.."

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
mkdir -p docs/img
width=1040

# $1 = nome da imagem, $2 = linhas do terminal, $3 = o que fazer na prévia antes da foto
shot() {
    local dir=$tmp/$1 page
    mkdir -p "$dir/profile"
    # sem o cursor piscando: a foto sai sempre igual
    echo 'user_pref("ui.prefersReducedMotion", 1);' > "$dir/profile/user.js"
    page=$(< docs/ui/preview.html)
    page=${page/<\/style>/'main{max-width:none;padding:0}main>:not(#win){display:none}'"#win{border:0;width:${width}px;transform:scale(2);transform-origin:0 0}</style><script>devicePixelRatio=2</script>"}
    page=${page/%$'}\n</script>\n</body>\n</html>'/"rows=$2;$3"$'\n}\n</script>\n</body>\n</html>'}
    printf '%s' "$page" > "$dir/page.html"
    # no dobro do tamanho, para ficar nítida. Altura: 33 px da barra de título e 17 por linha
    timeout 60 firefox --headless --no-remote --profile "$dir/profile" --window-size "$((width * 2)),$(((33 + $2 * 17) * 2))" \
        --screenshot "$PWD/docs/img/$1.png" "file://$dir/page.html" > /dev/null 2>&1
    echo "docs/img/$1.png"
}

shot primeira-vez 33 "go('inicio')" &
shot busca 28 "go('lista')" &
shot sessao 38 "go('claude');toggle();tterm();run('git status');splitT(1);run('npm run dev');tl.push(['','GET /frete 200 em 9 ms',MUTED]);focus='claude';hsp=.7;top=12" &
shot menu 33 "go('claude');key('F2')" &
wait
