# UI do devtator

Versão: **v26**

Prévia das telas: `docs/ui/preview.html` (abra no navegador e use o teclado). Artifact: https://claude.ai/artifact/5HcGuTvmQ3E9r9TRgBSGWh (privado; republicar sempre neste link).

## Layout

Tudo preto e branco, sem caixa em volta, com uma coluna de até 68 colunas no centro. Terminal estreito ou baixo troca o logo e as letras grandes por versões menores.

- **Logo**: DEVTATOR em blocos, do branco ao cinza, com um cursor piscando dentro do O e a versão embaixo.
- **Primeira vez**: "meus projetos ficam em" (caminho com sugestão) e "e eu abro com" (`←` `→` troca), com o aviso de que ele pede permissão antes de agir. `START` grava e abre a busca. Volta a aparecer se a pasta base não existir mais.
- **Busca**: em cima, o nome e a pasta atual. Embaixo, o campo numa linha normal, as últimas conversas e a lista de pastas. A selecionada fica branca, com `›`, e as outras apagam conforme se afastam. Letras encontradas ficam sublinhadas.
- **Continuar**: em cima das pastas, as 3 últimas conversas do Claude, com o nome, a pasta e há quanto tempo. A última já vem escolhida. Somem ao buscar, dentro de uma pasta e em terminal com menos de 20 linhas. Com menos de 66 colunas, a pasta sai da linha.
- **Header**: a primeira linha dentro do harness. À esquerda, a etiqueta do projeto (pasta de cima apagada, nome em destaque, fundo na cor dele) e a branch. À direita, os botões `terminal F4`, `diff F3` e `menu F2`; o que está à vista fica branco. Some em terminal com menos de 8 linhas. Com menos de 76 colunas, os botões ficam sem a tecla. Com menos de 60, a etiqueta fica só com o nome.
- **Uso do Claude**: na linha embaixo da caixa de texto dele, `contexto 42%   5h 9% zera em 2h40, às 16:00   7d 39% zera 23/12 às 11:00`. Só a porcentagem tem cor, em negrito: `usage_low`, `usage_high` a partir de 75% e `usage_full` a partir de 90%. Sem espaço, nesta ordem: sai o tempo que falta; ficam só os horários (`16:00` e `23/12 11:00`); o contexto sai.
- **Cor do projeto**: uma das 8 do tema, a menos usada na primeira vez, e a mesma em qualquer janela. Clicar na etiqueta troca.
- **Terminal**: o seu shell na pasta do projeto, do lado direito, com uma coluna de margem. Com o diff aberto, os dois dividem o lado: diff em cima, terminal embaixo. Escondido com algo rodando, o botão ganha um ponto verde.
- **Vários terminais**: a área do terminal se divide ao lado e embaixo, com a mesma linha fina das outras divisões. Cada um precisa de 10 colunas por 3 linhas; sem espaço, aparece só o que está com o teclado.
- **Menu do terminal**: caixa pequena junto do ponteiro, com copiar, colar, dividir na vertical, dividir na horizontal, ampliar e fechar. O que não dá para usar fica apagado. Com algo rodando, fechar vira `fechar mesmo assim`, em `error`, e pede outro clique.
- **Seleção**: inverte as cores do texto, como nos terminais. Fica só dentro do terminal onde começou.
- **Pasta do diff**: a primeira linha do painel, apagada, com `▾`. Clicar abre um campo na mesma linha, sem lista: o resto do nome aparece apagado e `Tab` completa.
- **Git diff**: ao lado do harness. Resumo, lista de arquivos (até 1/4 da altura) e, embaixo, o arquivo escolhido inteiro, com o código colorido e as mudanças no lugar delas: fundo verde na linha nova, vermelho na removida, e mais forte no pedaço exato que mudou. O nome fica preso em cima dele, sem o caminho, que está na lista. Abre um pouco antes da primeira mudança. A barra de rolagem marca onde estão as mudanças. Linha comprida quebra. Com menos de 76 colunas ocupa a tela toda.
- **Diff lateral**: opção `modo`. O arquivo antigo fica à esquerda e o novo à direita, cada linha na altura da que ela era, com `╱╱╱` onde um lado não tem linha. Precisa de 70 colunas: o painel cresce até caber, ou ocupa a tela toda. Em terminal mais estreito e em arquivo todo novo, fica em sequência.
- **Divisões**: linha entre o harness e o lado direito, outra deitada entre o diff e o terminal, e uma entre cada dois terminais, com uma parte grossa no meio. Todas abrem na metade. Arrastar ajusta, dois cliques voltam à metade. A do diff encosta embaixo do header ou no rodapé e continua à vista, para puxar de volta.
- **Título da janela**: `devtator` nas telas e `projeto · devtator` dentro do harness. Ao sair, volta o título anterior.
- **Menu**: por cima da tela apagada, com `options`, `help` e `quit`, pelo teclado ou pelo mouse. É o mesmo na busca e dentro do harness.
- **Options**: caixa de tamanho fixo, com pasta base, harness, permissão, comando, aparência (tema, fundo e cantos) e diff (modo, destaque e cores do código). As 3 linhas de baixo mostram a ajuda da opção, as sugestões de pasta ou uma amostra do diff. Em terminal baixo, a lista rola.

## Temas

Cada tema tem 34 cores:

- Interface: `bg`, `fg`, `muted`, `line`, `accent`, `select`, `marked` (texto selecionado com o mouse), `ok`, `warn` e `error`.
- Diff: `added` e `removed`, e os fundos `added_line`, `added_text`, `removed_line` e `removed_text`.
- Uso do Claude: `usage_low`, `usage_high` e `usage_full`.
- Código: `keyword`, `control`, `function`, `string`, `number`, `comment`, `type` e `variable`.
- Projetos, no header: de `project_1` a `project_8`. O texto em cima delas usa a cor `bg`.

| Tema | Estilo |
|---|---|
| `devtator` | Padrão. Preto e branco, nos tons do Terminator |
| `devtator-claro` | Claro, azul de editor |
| `brasa` | Escuro quente, âmbar sobre marrom |
| `floresta` | Escuro calmo, verde-água |
| `papel` | Claro sépia, tinta cor de tijolo |
| `meia-noite` | Escuro roxo, o mais próximo do btop |
| `ciano` | Escuro, ciano frio. Era o `devtator` até a v7 |

- Arquivos no repositório: `themes/*.toml`. O `.deb` instala em `/usr/share/devtator/themes/` e o binário embute os mesmos arquivos.
- Tema próprio: copie um tema para `~/.config/devtator/themes/<nome>.toml`, mude as cores e escolha nas opções. Cor que faltar usa a do `devtator`, ou a do `devtator-claro` se o fundo do seu tema for claro.

## Princípios de usabilidade

- Pouca coisa na tela: o campo, a lista e uma linha de teclas.
- Toda tecla útil aparece na linha de teclas.
- Opções salvas a cada mudança. Não existe passo de salvar.
- `Esc` abre o menu na busca (com texto digitado, limpa antes). Dentro do harness, `Esc` é dele e o menu abre com `F2`.
- Mouse: vale no menu, em options (clicar no valor muda, no `‹` volta, fora da caixa fecha) e na sessão. Em cima do harness, o mouse é dele. Na busca, o clique abre a conversa ou a pasta, e a roda move a seleção. No terminal e no código do diff, arrastar seleciona e copia, e o botão direito abre o menu dele. Num programa que usa o mouse, a seleção pede `Ctrl`. No resto da tela, `Shift` + arrastar seleciona texto.
- Teclado: fica no harness ou no terminal. `F5` ou um clique troca, e o cursor aceso mostra quem está com ele. `Shift+F5` vai para o próximo terminal, `F6` abre o menu dele e `Shift+F3` troca a pasta do diff. Um clique no diff leva o teclado para ele, e os cursores apagam: `Ctrl+C` copia a seleção, e `↑` `↓` `PgUp` `PgDn` `Home` `End` rolam. Qualquer outra tecla, `F5` ou um clique volta para quem estava com ele.
- `Ctrl+Backspace` apaga a palavra, no mesmo passo do `Ctrl+←`: na busca, nos campos, no Claude e no terminal (`bash`, `zsh`, PowerShell e `cmd`). Num programa aberto no terminal, como o `vim`, a tecla é dele.
- Sair é uma escolha no menu: `quit`. `Ctrl+C` na busca abre o menu já nele, e `Ctrl+C` de novo sai.
- Erro de tema ou de harness vira aviso embaixo da busca. O devtator não fecha por causa deles.

## Histórico

| Versão | Mudança |
|---|---|
| v26 | No Windows, a ajuda de `pasta base` e de `comando` fala do disco e do PowerShell. As telas são as mesmas, com os caminhos em `/` |
| v25 | Um clique no diff leva o teclado para ele: `Ctrl+C` copia e as setas rolam |
| v24 | O menu do terminal ganha ícone em todos os itens, e os de dividir viram `◫ dividir na vertical` e `⊟ dividir na horizontal`, como no Terminator |
| v23 | Texto selecionado com o mouse em azul (`marked` nos temas), com uma cor de letra só |
| v22 | A pasta do diff vira um campo só, sem lista, com `Tab`. O código do diff seleciona e copia. Linha quebrada pela largura é copiada como uma só |
| v21 | O terminal se divide, seleciona, copia e ganha um menu no botão direito (`F6`). O diff mostra de que pasta vem, deixa trocar (`Shift+F3`) e, numa pasta sem git, abre o repositório de dentro que mudou por último |
| v20 | O uso do Claude fica mais fácil de enxergar: texto na cor normal e porcentagem colorida, em negrito. O 5h ganha a hora em que zera, e o 7d a data e a hora. 1 cor nova nos temas |
| v19 | O uso do Claude embaixo da caixa de texto dele: contexto, limite de 5 horas com o tempo que falta para zerar, e limite de 7 dias. 2 cores novas nos temas |
| v18 | O harness abre pedindo permissão. A opção `permissão`, em options, troca para abrir sem pedir. Quem já tem o comando salvo continua como está |
| v17 | O nome da conversa saiu do header: ficam só a etiqueta do projeto e a branch |
| v16 | Terminal na pasta do projeto (`F4`), sozinho ou junto com o diff, com barra arrastável, e `F5` para trocar o teclado. O header ganha a etiqueta com a cor do projeto e o nome da conversa, no lugar do `devtator`. O título da janela começa pelo projeto. O diff mostra só o nome do arquivo em cima do código. 8 cores novas nos temas |
| v15 | As 3 últimas conversas em cima das pastas, para continuar de onde parou. Clique e roda do mouse na busca |
| v14 | Diff com o código colorido, o pedaço exato que mudou em destaque e o modo lateral. Options ganha a parte `diff`, com amostra. O diff abre na metade da tela. 12 cores novas nos temas |
| v13 | O diff mostra um arquivo por vez, inteiro, com as mudanças no lugar. A lista em cima troca de arquivo. Marcas na barra de rolagem mostram onde estão as mudanças |
| v12 | O menu abre na hora, sem a animação do fundo apagando |
| v11 | Header em cima, no lugar da barra de baixo, com botões clicáveis. Git diff ao lado do harness, com rolagem e divisão arrastável. Cores `added` e `removed` nos temas |
| v10 | Options sempre do mesmo tamanho. Saíram as opções de pastas ocultas e de branch: as duas coisas ficam sempre ligadas, com as ocultas no fim da lista. Menu e options aceitam clique |
| v9 | O campo da busca virou uma linha normal, sem letras grandes |
| v8 | Telas novas em preto e branco: logo em blocos, primeira vez numa frase, busca em letras grandes. Menu com options, help e quit no lugar da pergunta de sair. Barra, título e menu dentro do harness. Tema `ciano` guarda as cores antigas |
| v7 | Saiu o contador de pastas (`7 / 7`) da linha de busca |
| v6 | Lista única em ordem alfabética. Saíram os recentes, a linha "abrir esta pasta" e a opção `max_recents` |
| v5 | Recentes de qualquer nível na tela inicial, com o tempo desde a abertura. Linha "abrir esta pasta" |
| v4 | Busca em até 3 níveis, com o caminho apagado e o nome em evidência. Pergunta de sair com `F` sai em vermelho e `Esc` continua em verde |
| v3 | Layout Paleta (uma caixa só), 6 temas com 9 cores, opções salvas a cada mudança, primeiro uso sem assistente, confirmação ao sair. Saíram a caixa de prévia e a opção `show_preview` |
| v2 | Visual no estilo btop, temas próprios em arquivo, menu de opções (`F2`), passo Tema no assistente |
| v1 | Configuração dentro da TUI em 3 passos, busca com lista e prévia, autocomplete de pasta com cursor |
