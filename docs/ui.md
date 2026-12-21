# UI do devtator

Versão: **v2**

Prévia das telas: `docs/ui/preview.html` (abra no navegador). Artifact: ainda sem link, porque a publicação precisa de login no claude.ai.

## Identidade visual

- Inspirada no btop: caixas com borda arredondada, título na borda entre `┐` e `┌`, número ¹²³ em cada caixa e atalhos como botões na borda de baixo.
- Cor principal: ciano `#5fd7ff`, sobre fundo azul-ardósia `#11151a`.
- Cada caixa tem a cor da sua função: busca (ciano), projetos (azul), prévia (roxo), configuração (ciano).
- Todas as cores vêm do tema. Nenhuma tela usa cor fixa no código.

## Temas

| Tema | Uso |
|---|---|
| `devtator` | Padrão, terminal escuro |
| `devtator-claro` | Terminal claro |

- Arquivos no repositório: `themes/*.toml`. O `.deb` instala em `/usr/share/devtator/themes/` e o binário embute os mesmos arquivos.
- Tema próprio: copie um tema para `~/.config/devtator/themes/<nome>.toml`, mude as cores e escolha no `F2`. Cor que faltar usa a do `devtator`. Um tema seu com o nome de um tema do app substitui o original.

## Telas

| Tela | Quando abre |
|---|---|
| Busca | Uso normal |
| Menu de opções | `F2` ou `Ctrl+G` na busca |
| Assistente | Primeiro uso, `dev --config`, ou quando a pasta base não existe mais |

## Princípios de usabilidade

- Toda tecla útil aparece na tela, como botão na borda.
- As mesmas teclas fazem a mesma coisa em todas as telas.
- `Esc` nunca sai sem querer: primeiro limpa o filtro ou desfaz.
- O menu de opções aplica tudo na hora. `Enter` salva, `Esc` desfaz.
- Erro de tema ou de harness vira aviso na borda. O devtator não fecha por causa deles.

## Histórico

| Versão | Mudança |
|---|---|
| v2 | Visual no estilo btop, temas próprios em arquivo, menu de opções (`F2`) com 9 opções, passo Tema no assistente, branch das subpastas na prévia |
| v1 | Configuração dentro da TUI em 3 passos, busca com lista e prévia, autocomplete de pasta com cursor |
