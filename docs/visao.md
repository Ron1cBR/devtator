# Visão do devtator

## O que é

Um workspace de terminal para desenvolvimento. Você digita `dev`, escolhe o projeto só pelo teclado e o harness padrão (ex.: Claude Code) abre nessa pasta.

Referências: VS Code, Claude Code, Orca e Plannotator.

## Princípios

- Rápido: abre na hora, sem esperar.
- Leve: binário único em Rust, poucos MB de RAM.
- Só teclado.
- Configuração num arquivo de texto que você edita à mão.

## Etapas

1. **Launcher** (atual): primeira configuração, busca de pastas e abertura do harness. Ver `specs/01-launcher.md`.

## Depois (ideias, sem compromisso)

- Abrir a pasta selecionada no VS Code por um atalho.
- Mais de um harness configurado, com escolha na hora.
