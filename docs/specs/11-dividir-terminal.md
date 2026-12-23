# Spec 11: Dividir, selecionar e copiar no terminal

Status: implementada em 23/12/2026

## Objetivo

O terminal da sessão se comportar como um terminal de verdade: selecionar, copiar, dividir e fechar, em qualquer emulador (Terminator, tmux ou o padrão).

## Por que é o devtator que faz

O devtator recebe o mouse inteiro, por causa dos botões, das barras e do diff. O emulador nem fica sabendo do clique, então a seleção, o menu e as divisões são nossos.

## Como fica

| Ação | Efeito |
|---|---|
| Arrastar | Seleciona só o texto daquele terminal e copia ao soltar |
| Dois cliques, três cliques | Seleciona a palavra, a linha |
| `Ctrl` + arrastar | O mesmo, num programa que usa o mouse (`btop`, `vim`) |
| Botão direito, ou `F6` | Abre o menu daquele terminal |
| `Ctrl+Shift+V` | Cola no terminal que está com o teclado. Quem cola é o emulador |
| `F5` | Troca o teclado entre o Claude e o último terminal usado |
| `Shift+F5` | Próximo terminal |

O menu:

| Item | Efeito |
|---|---|
| copiar | Copia a seleção de novo. Apagado sem seleção |
| colar | Cola o que foi copiado |
| `◫` dividir na vertical (um ao lado do outro), `⊟` dividir na horizontal (um embaixo do outro) | Abre outro terminal na pasta em que aquele está |
| ampliar | Ele ocupa a área toda. De novo, volta |
| fechar | Fecha só ele, e o vizinho ocupa o espaço. Com algo rodando, pede confirmação |

- `F4` esconde e mostra todos, sem fechar nada. Ao reabrir o projeto, começa com um só.
- `exit` fecha só aquele terminal.
- A linha entre dois terminais arrasta, e dois cliques voltam à metade.

## Como funciona

- `src/panes.rs` guarda uma árvore: cada ponta é um terminal, cada nó é uma divisão. Só ele sabe onde cada um fica.
- Enquanto você arrasta, a saída daquele terminal espera, para o texto não correr embaixo do mouse. Saída nova ou uma tecla apaga o destaque.
- Linha quebrada pela largura é copiada como uma só. Quando a largura muda, `rewrap` (`src/term.rs`) quebra tudo de novo, com o histórico, como faz o Terminator: o emulador sozinho cortaria o fim das linhas.
- O que a pessoa faz no devtator (menu, seleção) é desenhado na hora, mesmo com um programa no meio de um quadro.
- Copiar usa `wl-copy` no Wayland e `xclip` no X11. Sem nenhum, o comando `OSC 52` do terminal, que nem todos aceitam.
- Colar pelo menu tira os caracteres de comando do texto.

## Limites

- Cada terminal precisa de 10 colunas por 3 linhas. Sem espaço, dividir fica apagado. Se a janela encolher demais, aparece só o que está com o teclado.
- O histórico cheio usa até 6 MB em cada terminal.
- O `Ctrl+Shift+C` do Terminator não copia a nossa seleção: ele fica com a tecla. Por isso soltar o mouse já copia.
- Com um programa de tela inteira aberto (`vim`, `btop`), mudar a largura ainda corta o que está atrás dele.
- Abas ficam para depois.

## Critérios de aceite

- [x] Selecionar, copiar e colar entre dois terminais, com `xclip`. O texto continua disponível depois de fechar o devtator.
- [x] 15 terminais: `F4` duas vezes mantém os mesmos processos, e sair não deixa nenhum para trás.
- [x] Parado, 0% de CPU, com divisões e no meio de uma seleção.
- [x] Mudar o tamanho da janela com divisões não quebra a tela.
- [x] Tecla em menos de 5 ms (medido: 1,8 ms, igual a antes, também com 4 terminais). Sem terminal aberto, a mesma memória (5,2 a 5,3 MB).
- [x] Um comando que quebrou em duas linhas é copiado como uma só, também depois de mudar a largura.
- [x] O menu do botão direito abre em menos de 5 ms (medido: 2,6 ms; eram até 84 ms com um programa no meio de um quadro). Com saída pesada, 9 ms.
