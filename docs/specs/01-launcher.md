# Spec 01: Launcher

Status: rascunho

## Objetivo

Abrir o harness padrão numa pasta de projeto escolhida pelo teclado, a partir de uma pasta base.

## Primeiro uso

Se o arquivo de configuração não existir, o devtator pede:

1. **Pasta base** dos projetos. Ex.: `/var/www`.
2. **Comando do harness**. Padrão sugerido: `claude --dangerously-skip-permissions`.

Salva em `~/.config/devtator/config.toml`:

```toml
base_dir = "/var/www"
harness = "claude --dangerously-skip-permissions"
```

O arquivo pode ser editado à mão. `devtator --config` refaz as perguntas.

## Uso normal

Abre a lista das subpastas da pasta base.

| Tecla | Ação |
|---|---|
| Digitar | Filtra a lista (fuzzy: `cfl` encontra `confluenti`) |
| `↑` `↓` | Move a seleção |
| `→` | Entra na pasta selecionada e limpa o filtro |
| `←` ou Backspace com filtro vazio | Volta para a pasta de cima (não sobe acima da base) |
| `Enter` | Abre o harness na pasta selecionada |
| `Esc` | Sai |

- Pastas abertas recentemente aparecem no topo.
- Pastas ocultas (começam com `.`) não aparecem.

## Critérios de aceite

- [ ] Primeiro uso cria o config e não pergunta de novo.
- [ ] Digitar `confl` em `/var/www` deixa só `confluenti`.
- [ ] `→` entra, `←` volta, `Enter` abre o harness na pasta certa.
- [ ] Abre em menos de 50 ms.

## Em aberto

- `Enter`: o harness substitui o devtator no mesmo terminal, ou abre numa aba/janela nova?
- Ao fechar o harness, volta para o devtator ou para o shell?
