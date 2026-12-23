# Spec 08: Terminal na sessão

Status: implementada em 22/12/2026

## Objetivo

Rodar um comando na pasta do projeto sem sair do Claude nem abrir outra janela.

## Como fica

- O botão `terminal` e o `F4` abrem o seu shell (`$SHELL`) na pasta do projeto, do lado direito, e o teclado já vai para ele.
- Sozinho, usa o lado direito inteiro. Com o diff aberto, os dois dividem esse lado: diff em cima, terminal embaixo. O Claude não muda de tamanho.
- Entre os dois fica a mesma barra que separa o Claude do diff, deitada, sem nome.

| Ação | Efeito |
|---|---|
| `F4` ou clique em `terminal` | Mostra e esconde. Esconder não fecha: o que estava rodando continua |
| `F5` ou clique | Troca o teclado entre o Claude e o terminal |
| Arrastar a barra | Ajusta a altura |
| Subir a barra toda | O terminal ocupa o lado inteiro, e a barra fica embaixo do header, para puxar de volta |
| Descer a barra toda | O diff ocupa o lado inteiro, e a barra fica no rodapé |
| Dois cliques na barra | Volta à metade |
| Roda do mouse | Rola o histórico, até 2.000 linhas |
| `exit` | Fecha o terminal. O próximo `F4` abre um novo |

- O cursor aceso mostra quem está com o teclado. No outro ele fica cinza.
- Fora da vista com algo rodando, o botão ganha um ponto verde.
- `F3` ou `F4` de algo aberto que não está à vista (barra na ponta, tela pequena) mostra, em vez de fechar.
- Sem espaço para os dois, aparece o último que você abriu. Em janela estreita, um cobre o outro e o `F5` alterna.
- Sair do devtator encerra o terminal e o que estiver rodando nele, como fechar a janela.

## Como funciona

- O terminal é outro pseudo-terminal com o mesmo emulador do harness (`src/term.rs`). Só existe depois do primeiro `F4`.
- O teclado do terminal de verdade é um só, e cada programa pede ajustes diferentes (setas, colagem, protocolo de teclas, forma do cursor). O devtator guarda os pedidos de cada um. Ao trocar, desfaz os de um e refaz os do outro.
- Pergunta feita por quem está sem o teclado (ex.: a cor do fundo) tem a resposta devolvida a quem perguntou.
- Escondido, ele continua sendo lido, para nada travar, mas não desenha.

## Limites

A spec 11 muda esta parte: o terminal agora se divide, e a seleção fica só dentro dele.

- `F2` a `F5` são do devtator, então programas como `btop` e `mc` não recebem essas teclas. Sem terminal aberto, o `F5` vai para o harness.
- `Shift` + arrastar seleciona a linha inteira da janela, com o que estiver dos dois lados.

## Critérios de aceite

- [x] Tecla no terminal aparece em menos de 5 ms (medido: 1,4 ms, e 1,6 ms com o diff aberto).
- [x] O `F4` mostra o prompt em menos de 50 ms (medido: 13 ms).
- [x] Sem abrir o terminal, nada muda em memória nem em velocidade (medido: 5,2 MB, 1,3 ms por tecla).
- [x] Parado, 0% de CPU: aberto, escondido, com a barra segurada e depois de fechar (`cargo test --test terminal_fechado`).
- [x] Abrir e fechar 200 vezes não aumenta a memória nem deixa processo para trás. O histórico cheio usa até 6 MB, devolvidos no `exit`.
- [x] `bash`, `vi`, `nano`, `btop` e `less` funcionam, com colagem, `Ctrl+C`, `Ctrl+Z` e janela mudando de tamanho.
- [x] Trocar o teclado não deixa ajuste de um no outro. O Claude de verdade responde ao lado.
- [x] Fechar a janela com algo rodando não deixa processo órfão.
