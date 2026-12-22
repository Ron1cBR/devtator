# Spec 01: Launcher

Status: implementada. As telas, o menu e o jeito de abrir o harness mudaram na `03-telas-e-sessao.md`

## Objetivo

Abrir o harness padrão numa pasta de projeto escolhida pelo teclado, a partir de uma pasta base.

## Primeiro uso

Se o arquivo de configuração não existir, o devtator pede:

1. **Pasta base** dos projetos. Ex.: `/var/www`.
2. **Harness**. O padrão é o primeiro instalado, pedindo permissão antes de agir. Abrir sem pedir é uma escolha em options.

Salva em `~/.config/devtator/config.toml`:

```toml
base_dir = "/var/www"
harness = "claude"
```

O arquivo pode ser editado à mão. `devtator --config` abre direto nas opções.

## Uso normal

Abre a lista das subpastas da pasta base.

| Tecla | Ação |
|---|---|
| Digitar | Filtra as pastas em até 3 níveis (fuzzy: `cfl` encontra `conflor`). Ver `02-busca.md` |
| `↑` `↓` | Move a seleção |
| `→` ou `/` | Entra na pasta selecionada e limpa o filtro (`confl/api` + `Enter` abre `conflor/api`) |
| `←` ou Backspace com filtro vazio | Volta para a pasta de cima. Pode subir além da pasta base, até `/` |
| `Enter` | Abre o harness na pasta selecionada. Numa pasta sem subpastas, abre a pasta atual |
| `Esc` | Limpa o filtro. Com o filtro vazio, abre o menu |
| `F2` | Abre o menu |

- A lista é sempre em ordem alfabética. Não há lista de recentes.
- Pastas ocultas (começam com `.`) aparecem no fim da lista.

## Critérios de aceite

- [ ] Primeiro uso cria o config e não pergunta de novo.
- [ ] Digitar `confl` em `/var/www` deixa só `conflor`.
- [ ] `→` entra, `←` volta, `Enter` abre o harness na pasta certa.
- [ ] Abre em menos de 50 ms.
- [ ] Depois de instalar o `.deb`, `dev` abre o devtator.

## Abrir o harness

- `Enter` abre o harness no mesmo terminal, dentro do devtator.
- Ao fechar o harness, você volta para o shell de onde rodou `dev`.
- Funciona em qualquer emulador de terminal (Terminator, GNOME Terminal, VS Code etc.), porque não depende de nenhum deles.
- Como funciona: ver `03-telas-e-sessao.md`.

## Instalação

O pacote coloca `/usr/bin/devtator` e o link `/usr/bin/dev`, que funciona como um alias em qualquer shell. Como gerar e publicar: ver `09-publicacao.md`.
