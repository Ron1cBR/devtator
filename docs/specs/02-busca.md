# Spec 02: Busca em níveis

Status: implementada em 21/12/2026

As telas mudaram na `03-telas-e-sessao.md`; as regras da busca continuam estas.

## Objetivo

Achar um projeto pelo nome mesmo quando ele está dentro de outra pasta. Hoje, digitar `loja` em `/var/www` não encontra `conflor/loja`, porque a busca só olha as subpastas diretas.

## Como funciona

- **Sem filtro:** nada muda. A lista mostra só as subpastas da pasta atual.
- **Com filtro:** a busca olha até **3 níveis** abaixo da pasta atual.

```
╭─ /var/www ─────────────────────────────────── claude ─╮
│ › painel                                              │
├───────────────────────────────────────────────────────┤
│▌conflor/painel                              develop   │
│ conflor/painel-docs                                   │
│ conflor/painel-login                                  │
│ conflor/vendas/painel-vendas                          │
╰───────────────────────────────────────────────────────╯
```

### Onde a busca entra

1. O nível 1 são as subpastas diretas, as mesmas da lista sem filtro.
2. Pasta com `.git` (pasta ou arquivo, como nos worktrees) é um **projeto**: aparece no resultado, mas a busca não entra nela.
3. A busca não entra em `node_modules`, `vendor` e `target`. Abaixo do nível 1, essas pastas também não aparecem.
4. Link simbólico para pasta aparece, mas a busca não entra nele.
5. Pastas ocultas aparecem sempre, depois das outras.
6. Pasta sem permissão de leitura é pulada, sem erro.
7. **Dentro de um projeto** (a pasta atual ou alguma acima dela tem `.git`), a busca olha só as subpastas diretas, como hoje.

### O que casa e em que ordem

1. O filtro é comparado com o **nome** da pasta. `conf` mostra só `conflor`, não o que está dentro dela.
2. Só se nenhum nome casar, o filtro é comparado com o **caminho** a partir da pasta atual. `confloja` encontra `conflor/loja`.
3. Ordem dos resultados: melhor pontuação, depois o nome exato (`loja` antes de `loja-antiga`), depois o nível mais raso, depois ordem alfabética.

### Teclas

Nenhuma tecla nova.

| Tecla | Com um resultado selecionado |
|---|---|
| `Enter` | Abre o harness nessa pasta |
| `→` ou `/` | Entra nessa pasta e limpa o filtro. Depois disso, `←` volta para a pasta de cima dela (de `conflor/loja` para `conflor`) |
| `←` | Igual a hoje: sobe a partir da pasta atual, não do resultado |
| `Esc` | Limpa o filtro e volta à lista normal |

### Na tela

- O caminho (`conflor/`) aparece apagado (`muted`) e o nome na cor do texto. As letras que casaram ficam em destaque (`accent`).
- Resultado largo demais: corta primeiro o começo do caminho, com `…`, e mantém o nome. Se nem o nome couber, corta o fim dele com `…`.
- A branch aparece como hoje.

## Limite

A busca lê no máximo **1.000 pastas** e então para, sem aviso. Ela anda por nível, então o que pode faltar são as pastas mais fundas. Em pastas de projeto isso não acontece: `/var/www` lê 5.

Os 3 níveis, o limite e a lista de pastas ignoradas ficam fixos no código. Viram opção só se fizerem falta.

## Implementação

- `src/config.rs`: `find_subdirs` percorre os níveis e devolve os caminhos relativos.
- `src/search.rs`: a leitura acontece uma vez, na primeira letra. Depois o filtro roda em memória, até mudar de pasta ou de opção. A branch é lida só para as linhas que aparecem.
- Sem dependência nova, sem índice em disco e sem thread.

Medido no binário final em 21/12/2026, disco em cache, da tecla até a tela mudar: 1,2 ms em `/var/www` e 23 ms em `/`.

## Critérios de aceite

Com a pasta base em `/var/www`:

- [x] `loja` mostra `conflor/loja`, e `Enter` abre o harness nessa pasta.
- [x] `motor` mostra `conflor/vendas/motor-regras` em primeiro (nível 3).
- [x] `confl` continua deixando só `conflor` (critério da spec 01).
- [x] `confloja` encontra `conflor/loja`.
- [x] Um projeto aparece, mas as pastas de dentro dele não.
- [x] Dentro de um projeto, a busca mostra só as subpastas diretas.
- [x] Sem filtro, a lista é igual à de hoje.
- [x] A abertura continua abaixo de 50 ms, e a primeira letra em `/var/www` responde em menos de 16 ms.
- [x] Em `/`, a primeira letra não trava a tela.
- [x] Testes automáticos cobrem: parar no `.git` (pasta e arquivo), pastas ignoradas, link simbólico, limite de níveis, limite de pastas lidas, nome antes do caminho e ordem no empate.

## Documentos que mudam junto com o código

- `docs/ui/preview.html` e `docs/ui.md` (v4), com a tela de resultado em níveis.
- `docs/specs/01-launcher.md`: a linha "Digitar" da tabela de teclas aponta para esta spec.
- `docs/visao.md`: nova etapa "Busca em níveis".

## Fora desta spec

- Mostrar a branch dos worktrees.
- Ajustar a altura da caixa ao conteúdo.
