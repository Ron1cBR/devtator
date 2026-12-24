# devtator

Launcher de terminal para abrir projetos com um harness de IA (ex.: Claude Code). Projeto pessoal.

## Regras do projeto

- Linguagem: Rust (edição estável mais recente). TUI com `ratatui` + `crossterm`. Prioridade: abrir instantâneo e gastar pouca RAM.
- Docs primeiro: toda funcionalidade nasce como spec em `docs/specs/` e só vira código depois de aprovada.
- `docs/visao.md` guarda a ideia geral; atualizar quando uma decisão mudar o rumo.
- Começar pequeno: só o que a spec atual pede. Ideias futuras vão para a seção "Depois" da visão.
- Textos da interface e docs em português.
- Linux e Windows: o que depende do sistema fica em `src/sys/`, com as mesmas funções em `unix.rs` e `windows.rs`. Nada de `cfg` de sistema nas telas.
- Comando: `devtator`. O pacote `.deb` (`scripts/build-deb.sh`) cria o link `/usr/bin/dev`. Como publicar uma versão: `docs/specs/09-publicacao.md`.

## UI

- Toda mudança visual (tela, tecla, cor, texto da interface) atualiza junto:
  1. `docs/ui/preview.html`, a prévia das telas, e `scripts/telas.sh`, que refaz as imagens do README;
  2. `docs/ui.md`: versão +1 e uma linha no histórico;
  3. o artifact da prévia, quando a sessão tiver login no claude.ai (republicar no mesmo link de `docs/ui.md`).
- O PR que muda a UI cita a prévia (link do artifact ou o arquivo) na descrição.
- Cores só nos temas (`themes/*.toml`, lidos por `src/theme.rs`). Nunca cor fixa nas telas. A prévia usa os mesmos valores.
- Opção nova entra em `OPTIONS` (`src/config.rs`) com a descrição. O mesmo texto vira o comentário do `config.toml` e a ajuda do menu `F2`.
