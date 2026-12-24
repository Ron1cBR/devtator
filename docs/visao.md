# Visão do devtator

## O que é

Um workspace de terminal para desenvolvimento. Você digita `dev`, escolhe o projeto só pelo teclado e o harness padrão (ex.: Claude Code) abre nessa pasta, dentro do devtator.

Referências: VS Code, Claude Code, Orca e Plannotator.

## Princípios

- Rápido: abre na hora, sem esperar.
- Leve: binário único em Rust, poucos MB de RAM.
- Teclado primeiro. O mouse é um atalho, nunca o único caminho.
- Configuração num arquivo de texto que você edita à mão.

## Etapas

1. **Launcher**: primeira configuração, busca de pastas e abertura do harness. Ver `specs/01-launcher.md`.
2. **Busca em níveis**: achar um projeto pelo nome mesmo dentro de outra pasta. Ver `specs/02-busca.md`.
3. **Telas novas e sessão**: o devtator continua aberto em volta do harness, com título e menu. Ver `specs/03-telas-e-sessao.md`.
4. **Header e git diff**: botões em cima e o diff ao lado do harness. Ver `specs/04-header-e-git-diff.md`.
5. **Diff com cara de VS Code**: código colorido, trecho exato e o antigo ao lado do novo. Ver `specs/05-diff-vscode.md`.
6. **Continuar a conversa**: as últimas conversas do Claude na tela de busca. Ver `specs/06-continuar-conversa.md`.
7. **Header que identifica o projeto**: cor por projeto e branch. Ver `specs/07-header.md`.
8. **Terminal na sessão**: um shell na pasta do projeto, ao lado do harness. Ver `specs/08-terminal.md`.
9. **Publicação**: README, instalação com uma linha e versões no GitHub. Ver `specs/09-publicacao.md`.
10. **Uso do Claude**: contexto e limites do plano embaixo da caixa de texto. Ver `specs/10-uso-do-claude.md`.
11. **Dividir o terminal** (atual): seleção, menu do botão direito e vários terminais na tela. Ver `specs/11-dividir-terminal.md`.
12. **Pasta do diff** (atual): o diff de um repositório dentro da pasta aberta. Ver `specs/12-pasta-do-diff.md`.
13. **Windows** (atual): o mesmo devtator no Windows, com instalação de uma linha. Ver `specs/13-windows.md`.

## Depois (ideias, sem compromisso)

- Abrir a pasta selecionada no VS Code por um atalho.
- Abas de terminal.
- Mais de um harness configurado, com escolha na hora.
