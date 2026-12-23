# Spec 12: Pasta do diff

Status: implementada em 23/12/2026

## Objetivo

Ver o diff quando a pasta aberta não é um repositório, mas tem repositórios dentro. Ex.: `vendas`, com `motor-regras` e `site`.

## Como fica

- A primeira linha do painel mostra, apagada, a pasta de onde o diff vem.
- Pasta sem git: o devtator procura repositórios em até 3 níveis e abre o que tem o arquivo alterado mais recente. Se nenhum mudou, o usado por último.
- Clicar no caminho, ou `Shift+F3`, abre um campo, na mesma linha, com a pasta do projeto. Não há lista: o que falta do nome aparece apagado.

| No campo | Efeito |
|---|---|
| Digitar `mot` | Mostra `or-regras` apagado |
| `Tab` | Completa |
| `Enter` | Abre o diff da pasta. `mot` + `Enter` também vale |
| `Esc`, ou clicar fora | Cancela |

- A pasta escolhida vale até sair do devtator, também ao fechar e abrir com `F3`.
- Arrastar sobre o código seleciona e copia ao soltar, como no terminal (spec 11). Só o código: sem número de linha nem `+` e `-`, e a linha quebrada pela largura volta como uma só. Lado a lado, só o lado onde começou.
- Um clique no diff leva o teclado para ele: `Ctrl+C` copia a seleção (e nunca interrompe o programa ao lado), e as setas, `PgUp`, `PgDn`, `Home` e `End` rolam. Qualquer outra tecla volta para o programa que estava com o teclado.
- Depois de aberto, o diff não troca de repositório sozinho.
- Sem nenhum repositório dentro, aparece o aviso de sempre, com o caminho em cima.

## Critérios de aceite

- [x] Em `vendas`, `F3` abre um dos repositórios de dentro.
- [x] Clicar no caminho, digitar `mot` e `Enter` abre o `motor-regras`.
- [x] A procura não trava a digitação.
- [x] Copiar do diff um comando que quebrou em duas linhas devolve uma linha só.
