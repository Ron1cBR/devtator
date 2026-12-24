# Spec 13: Windows

Status: proposta, com a implementação no mesmo PR

## Objetivo

Usar o devtator no Windows como no Linux: a mesma busca, a sessão, o git diff, os terminais e as mesmas teclas.

## Instalar

- `install.ps1`, na raiz, faz o que o `install.sh` faz: baixa a última versão, confere o SHA-256 e instala. Vai para `%LOCALAPPDATA%\Programs\devtator`, sem pedir administrador, e essa pasta entra no PATH do usuário.
- `dev` é o mesmo arquivo com outro nome. Só é criado se nenhum outro programa já se chamar assim.
- Rodar de novo atualiza, também com o devtator aberto.
- Precisa do Windows 10 1809 ou mais novo, de 64 bits: é o primeiro com o ConPTY, o pseudo-terminal do Windows.

## O que muda no Windows

| | Linux | Windows |
|---|---|---|
| Pasta base sugerida | `/var/www` | `~`, a sua pasta de usuário |
| Harness | `sh -c` | Direto. Um `.cmd` do npm, ou um comando com `\|` ou `&&`, abre pelo `cmd` |
| Terminal do `F4` | `$SHELL` | `SHELL`, se existir (o Git Bash define), depois `pwsh`, `powershell` e `cmd` |
| Copiar e colar | `wl-copy` ou `xclip` | A área de transferência do Windows. Por SSH, `OSC 52` |
| `Ctrl+Z` no harness | Pausa e volta ao shell | É uma tecla comum: o Windows não pausa programas |

- A configuração fica no mesmo lugar, `~/.config/devtator`, e os caminhos aparecem com `/`, também no `config.toml`.
- Pasta com o atributo de oculta vai para o fim da lista, junto das que começam com `.`.
- Um `claude.cmd` dentro do projeto nunca abre no lugar do instalado: o devtator procura o programa no PATH e passa o caminho inteiro. Vale também para o que o `cmd` abre depois, como o `node` de um `.cmd` do npm ou o que vem depois de um `&&`: o harness abre com `NoDefaultCurrentDirectoryInExePath`, e o `cmd` não procura na pasta do projeto. Para rodar um programa de lá, `.\programa`.
- Nos campos de pasta valem as aspas do "Copiar como caminho" do Explorer, e o `Tab` completa com qualquer maiúscula.

## Como funciona

- Tudo o que depende do sistema fica em `src/sys/`: `unix.rs`, com o que já existia, e `windows.rs`, com as mesmas funções. As telas e a sessão não sabem em que sistema estão.
- `src/sys/conpty.rs` abre um programa num ConPTY. O Windows não tem um `poll` para ele, então cada programa tem uma thread que lê e outra que escreve, e todas acordam o loop pelo mesmo evento. Parado, ninguém acorda.
- Na sessão o console entrega as teclas como os bytes que um terminal do Linux mandaria, e o resto do código é o mesmo. Nas telas quem lê é o crossterm.
- O Claude pede ao terminal o protocolo novo de teclado, e nele o `Esc` chega como `ESC [ 27 u`, que o crossterm não lê no Windows. Enquanto um menu está aberto, o devtator desfaz esses pedidos, e refaz ao fechar.
- O ConPTY não conhece o histórico: quando a tela cresce, ele redesenha o que estava nela, a partir do topo. Por isso o histórico não volta para a tela, como no Linux: seria apagado.
- Fechar a janela encerra o devtator, e os ConPTY dele fecham junto. O Windows avisa quem estava neles.
- O PowerShell não muda a pasta do processo no `cd`. Para dividir na pasta certa, o devtator acrescenta isso ao prompt, que continua o da pessoa.
- A linha de uso do Claude (spec 10) vai num arquivo, `uso.json`, na pasta da configuração: as aspas do JSON não passariam inteiras por um `claude.cmd`.

## Limites

- O terminal do Git Bash (mintty) só funciona direto com o pseudo-console do MSYS ligado, como no Git 2.52. Sem ele o devtator avisa, e abre com `winpty devtator`. O Git Bash dentro do Windows Terminal funciona direto.
- Ao encolher a janela, o que sai por cima fica no histórico, mas não volta sozinho para a tela quando ela cresce.
- No PowerShell do `F4`, `Shift+Enter` vale como `Enter`: roda o comando em vez de abrir outra linha. No Claude ele funciona, porque o Claude pede o protocolo novo de teclado.
- O `cmd` não abre pasta de rede (`\\servidor\...`). Com um harness `.cmd`, o devtator avisa em vez de abrir em `C:\Windows`. Com a pasta ligada a uma letra, funciona.
- Um programa que abre outra janela pelo terminal, como o `start`, conta como rodando nele: a bolinha fica acesa, e fechar o terminal pergunta antes. Fechar não encerra essa janela.
- No console antigo do Windows, letras com o acento separado (como nos nomes de arquivo do macOS) e bandeiras desalinham a linha. Os acentos comuns não têm esse problema.
- O `.exe` não é assinado.

## Critérios de aceite

- [x] Busca, sessão, diff, terminais, menu, options, mouse e acentos, num ConPTY, como o do Windows Terminal.
- [x] O Claude Code abre, recebe acentos e `Ctrl+Backspace`, acompanha o tamanho da janela e mostra a linha de uso.
- [x] Com o Claude aberto e as teclas como o Windows Terminal manda, o `Esc` volta dos menus e o `Ctrl+C` copia no diff.
- [x] O histórico do terminal continua inteiro ao dividir, abrir o diff e mudar o tamanho da janela.
- [x] Nenhum programa de dentro do projeto roda no lugar do instalado.
- [x] Fechar a janela em qualquer tela, ou sair pelo menu, não deixa nenhum processo (`tests/windows.rs`).
- [x] Parado, 0% de CPU, com divisões e no meio de uma seleção.
- [x] Mudar o tamanho da janela sem parar não quebra nenhuma tela.
- [x] Dividir segue a pasta do `cmd`, do PowerShell e do Git Bash.
- [x] `install.ps1` instala, atualiza com o devtator aberto, preserva o PATH e recusa um arquivo que não confere.
- [x] No Linux, os testes dão o mesmo resultado de antes.
- [ ] A tag publica o `.zip` do Windows junto com o `.deb`.
- [ ] Windows 10.

## Fora desta versão

ARM nativo, winget e assinatura do `.exe`.
