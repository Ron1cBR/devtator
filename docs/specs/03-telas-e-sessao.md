# Spec 03: Telas novas e sessão

Status: implementada em 21/12/2026. A spec 04 trocou a barra de baixo pelo header e o jeito de desenhar a sessão.

## Objetivo

Perceber que você está no devtator também com o harness aberto, e ter um menu só para tudo. As telas estão descritas em `../ui.md` e na prévia `../ui/preview.html`.

## Sessão

O devtator não some mais ao abrir o harness. Ele roda o harness num pseudo-terminal com uma linha a menos:

- O que o harness escreve vai direto para o terminal de verdade. Rolagem, seleção e cores continuam como sempre.
- A última linha fica fora da área de rolagem e mostra a barra.
- Uma cópia da tela fica na memória só para desenhar o fundo apagado do menu.
- O título que o harness tenta pôr na janela é ignorado. O título é do devtator.
- O harness recebe a variável `DEVTATOR` com a versão.

| Tecla | Dentro do harness |
|---|---|
| `F2` | Abre o menu. O harness continua trabalhando e o que ele escrever aparece ao fechar |
| `Ctrl+Z` | Pausa os dois e volta ao shell. `fg` continua |
| Outras | Vão para o harness, inclusive `Esc` e `Ctrl+C` |

- Quando o harness fecha, o devtator fecha junto, com o mesmo código de saída.
- `quit` pede para o harness fechar, espera até 3 segundos e sai com código 0.
- Terminal com menos de 8 linhas fica sem a barra.

## Critérios de aceite

- [x] A rolagem guarda todas as linhas e a barra não entra no histórico.
- [x] Redimensionar, até com o menu aberto, mantém a barra na última linha.
- [x] Maximizar, restaurar ou mudar de tamanho sem parar não quebra nenhuma tela, com diff, terminal e menu abertos ou não, e a tela fica certa no fim (`cargo test --test terminal_fechado`).
- [x] Se o devtator quebrar, o terminal volta para o shell limpo: sem mouse, colagem ou teclado ligados.
- [x] Abrir e fechar o menu devolve a tela igual (testado no Claude Code e no `vi`).
- [x] O título volta ao anterior ao sair e no `Ctrl+Z`.
- [x] O devtator gasta menos de 5 MB com o harness aberto.
