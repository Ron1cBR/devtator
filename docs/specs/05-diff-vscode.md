# Spec 05: Diff com cara de VS Code

Status: implementada em 22/12/2026

## Objetivo

Ler o diff como no VS Code: código colorido, o pedaço exato que mudou em destaque e, se você quiser, o arquivo antigo ao lado do novo. Sem deixar nada mais lento.

## O que muda

- O diff abre na metade da tela. Dois cliques na divisão voltam à metade.
- As opções ficam só no menu, em options, na parte `diff`. Não há botão no painel.

| Opção | Valores | Padrão |
|---|---|---|
| modo | em sequência (antigo em cima, novo embaixo) ou lateral (antigo à esquerda, novo à direita) | em sequência |
| destaque | linha e trecho, ou só a linha | linha e trecho |
| cores do código | ligadas ou desligadas | ligadas |

Embaixo da lista de opções aparece uma amostra de duas linhas, desenhada pelo mesmo código do diff.

## Lateral

- Cada linha antiga fica na altura da nova mais parecida, sem trocar a ordem. Onde um lado não tem linha, aparece `╱╱╱`.
- Precisa de 70 colunas. Se a metade não chega nisso, o painel cresce até caber. Se nem assim couber com 38 colunas para o harness, o diff ocupa a tela toda. Com menos de 70 colunas no terminal, fica em sequência.
- Arquivo todo novo aparece em sequência: não há lado antigo.

## Trecho exato

- As linhas casadas são comparadas palavra por palavra. O que mudou ganha um fundo mais forte.
- Linhas com menos de 45% em comum não são casadas: marcar quase tudo não diria nada.

## Cores do código

- Go, PHP, Rust, YAML, Python, Dart, JSON, TypeScript e JavaScript, CSS e SCSS, HTML e Vue. Outros tipos aparecem só com o verde e o vermelho.
- O leitor é próprio e simples. A biblioteca `syntect` foi medida: 179 MB de RAM e até 0,5 s num arquivo de 535 linhas.
- As cores e os fundos ficam nos temas. Tema seu sem essas cores usa as do `devtator`, ou as do `devtator-claro` se o fundo dele for claro.

## Desempenho

- Cores e comparação são feitas uma vez, na thread do git. A digitação nunca espera por elas.
- Se o arquivo não mudou desde a última leitura, nada é refeito.
- Desenhar só trata as linhas visíveis. Trocar uma opção não lê o arquivo de novo.
- O quadro inteiro também ficou mais leve: copiar a tela do harness, desenhar o painel e apagar o fundo atrás do menu. Para medir cada parte: `cargo test --release mede -- --ignored --nocapture`.
- Limites: arquivo com mais de 1 MB fica sem cores. Bloco de mudança muito grande é casado linha a linha, sem procurar a mais parecida.

## Critérios de aceite

- [x] Tecla em menos de 5 ms com o diff aberto, nos dois modos (medido: 0,7 ms).
- [x] Trocar de arquivo em menos de 50 ms (medido: 12 ms com 5 mil linhas, 19 ms com todas elas mudadas). Um arquivo de 3,6 MB leva 69 ms, e 50 são do git.
- [x] Até 3 MB a mais num arquivo de 5 mil linhas (medido: 1,1 MB).
- [x] Nada fica mais lento do que na versão anterior: abrir, buscar, digitar, `F2` e `F3`.
- [x] Um teste por linguagem, com comentário e texto de várias linhas.
