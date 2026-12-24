# Spec 09: Publicação

Status: implementada em 22/12/2026

## Objetivo

Qualquer pessoa instala a última versão com uma linha, e publicar uma versão nova não dá trabalho.

## Instalar

- `install.sh`, na raiz, baixa a última versão, confere o SHA-256 e instala. No Debian e derivados usa o `.deb`. Nas outras distros, ou sem `sudo`, põe o binário e o link `dev` em `~/.local/bin`.
- O `.deb` também tem um link fixo: `releases/latest/download/devtator_amd64.deb`. Por isso os nomes dos arquivos não levam a versão.
- O binário é estático (musl), então não depende da glibc de quem instala.
- No Windows é o `install.ps1`. Ver `13-windows.md`.

## Publicar uma versão

1. Mudar `version` no `Cargo.toml` e rodar `cargo build`, que atualiza o `Cargo.lock`.
2. Commit e push na `main`.
3. `git tag -a v0.2.0 -m "O que mudou"` e `git push origin v0.2.0`.

O `.github/workflows/release.yml` roda os testes, gera os pacotes com `scripts/build-deb.sh`, e o `.zip` do Windows numa máquina Windows, e cria a versão no GitHub, com a mensagem da tag como texto. Se os testes falharem num dos dois, nada é publicado. Tag diferente do `Cargo.toml` é recusada.

O `.deb` não entra no git: fica na página de versões, com as antigas junto.

## Permissão

Quem instala não conhece o devtator, então o harness abre pedindo permissão. A opção `permissão`, em options, troca para abrir sem pedir. Ela só muda o comando salvo em `harness`.

## Imagens do README

`scripts/telas.sh` gera `docs/img/*.png` a partir da prévia, com o Firefox. São telas de exemplo, sem projeto real.

## Critérios de aceite

- [x] `install.sh` instala no Debian 12, no Ubuntu 22.04, no Fedora e no Alpine.
- [x] Rodar de novo atualiza. Arquivo que não confere com o SHA-256 não é instalado.
- [x] A tag `v0.1.0` publica a versão, e o link fixo baixa o `.deb`.

## Fora desta versão

ARM, macOS, repositório apt e README em inglês.
