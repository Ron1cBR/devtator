# devtator

Launcher de terminal para abrir projetos com um harness de IA (ex.: Claude Code). Projeto pessoal.

## Regras do projeto

- Linguagem: Rust (edição estável mais recente). TUI com `ratatui` + `crossterm`. Prioridade: abrir instantâneo e gastar pouca RAM.
- Docs primeiro: toda funcionalidade nasce como spec em `docs/specs/` e só vira código depois de aprovada.
- `docs/visao.md` guarda a ideia geral; atualizar quando uma decisão mudar o rumo.
- Começar pequeno: só o que a spec atual pede. Ideias futuras vão para a seção "Depois" da visão.
- Textos da interface e docs em português.
- Comando: `devtator`. O pacote `.deb` (`scripts/build-deb.sh`) cria o link `/usr/bin/dev`.
