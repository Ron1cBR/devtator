# UI do devtator

Versão: **v3**

Prévia das telas: `docs/ui/preview.html` (abra no navegador). A direção **A. Paleta** é a implementada. As direções B, C e D ficam na página como registro da escolha. Artifact: ainda sem link, porque a publicação precisa de login no claude.ai.

## Layout

- **Paleta**: uma caixa só, centralizada, com a busca em cima, uma divisória e a lista embaixo. Parece o quick-open (`Ctrl+P`) do VS Code.
- Na borda de cima: o caminho atual à esquerda e o harness à direita (na cor de aviso se ele não estiver instalado).
- Embaixo da caixa: uma linha de teclas e, quando preciso, uma linha de aviso.
- Largura da caixa: ocupa terminais com menos de 64 colunas inteiros e fica entre 64 e 88 colunas nos largos.
- Opções (`F2`): a mesma caixa, com as opções em duas seções (geral e aparência) e a ajuda da opção selecionada embaixo da divisória.

## Temas

Cada tema tem 9 cores: `bg`, `fg`, `muted`, `line`, `accent`, `select`, `ok`, `warn` e `error`.

| Tema | Estilo |
|---|---|
| `devtator` | Padrão. Escuro, ciano frio |
| `devtator-claro` | Claro, azul de editor |
| `brasa` | Escuro quente, âmbar sobre marrom |
| `floresta` | Escuro calmo, verde-água |
| `papel` | Claro sépia, tinta cor de tijolo |
| `meia-noite` | Escuro roxo, o mais próximo do btop |

- Arquivos no repositório: `themes/*.toml`. O `.deb` instala em `/usr/share/devtator/themes/` e o binário embute os mesmos arquivos.
- Tema próprio: copie um tema para `~/.config/devtator/themes/<nome>.toml`, mude as cores e escolha nas opções. Cor que faltar usa a do `devtator`.

## Princípios de usabilidade

- Pouca coisa na tela: uma caixa, uma linha de teclas.
- Toda tecla útil aparece na linha de teclas.
- Opções salvas a cada mudança. Não existe passo de salvar.
- Primeiro uso é a tela de opções com os padrões, sem assistente de passos.
- Sair sempre pede confirmação (`Esc` ou `Ctrl+C` duas vezes).
- Erro de tema ou de harness vira aviso embaixo da caixa. O devtator não fecha por causa deles.

## Histórico

| Versão | Mudança |
|---|---|
| v3 | Layout Paleta (uma caixa só), 6 temas com 9 cores, opções salvas a cada mudança, primeiro uso sem assistente, confirmação ao sair. Saíram a caixa de prévia e a opção `show_preview` |
| v2 | Visual no estilo btop, temas próprios em arquivo, menu de opções (`F2`), passo Tema no assistente |
| v1 | Configuração dentro da TUI em 3 passos, busca com lista e prévia, autocomplete de pasta com cursor |
