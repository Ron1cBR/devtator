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
| `→` ou `/` | Entra na pasta selecionada e limpa o filtro (`confl/api` + `Enter` abre `confluenti/api`) |
| `←` ou Backspace com filtro vazio | Volta para a pasta de cima. Pode subir além da pasta base, até `/` |
| `Enter` | Abre o harness na pasta selecionada. Numa pasta sem subpastas, abre a pasta atual |
| `Esc` | Limpa o filtro. Com o filtro vazio, sai |
| `F2` ou `Ctrl+G` | Abre o menu de opções (ver `docs/ui.md`) |

- Pastas abertas recentemente aparecem no topo.
- Pastas ocultas (começam com `.`) não aparecem.

## Critérios de aceite

- [ ] Primeiro uso cria o config e não pergunta de novo.
- [ ] Digitar `confl` em `/var/www` deixa só `confluenti`.
- [ ] `→` entra, `←` volta, `Enter` abre o harness na pasta certa.
- [ ] Abre em menos de 50 ms.
- [ ] Depois de instalar o `.deb`, `dev` abre o devtator.

## Abrir o harness

- `Enter` abre o harness no mesmo terminal, no lugar do devtator.
- Ao fechar o harness, você volta para o shell de onde rodou `dt`.
- Funciona em qualquer emulador de terminal (Terminator, GNOME Terminal, VS Code etc.), porque não depende de nenhum deles.
- Como funciona: o devtator restaura o terminal, entra na pasta escolhida e troca o próprio processo pelo harness (`exec` de `sh -c "<harness>"`). O devtator deixa de existir, então quando o harness termina sobra só o shell.

## Instalação

`scripts/build-deb.sh` gera `target/devtator_<versão>_<arch>.deb`. Instale com `sudo dpkg -i <arquivo>`. O pacote coloca `/usr/bin/devtator` e o link `/usr/bin/dev`, que funciona como um alias em qualquer shell.
