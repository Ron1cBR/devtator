# Spec 07: Header que identifica o projeto

Status: implementada em 22/12/2026

## Objetivo

Com várias janelas do devtator abertas, saber de relance qual é qual, sem ler.

## Como fica

```
 cliente/loja   main                                         terminal F4  diff F3  menu F2
```

- Sai o `devtator`. No lugar entra uma etiqueta com a cor do projeto: a pasta de cima apagada e o nome em destaque.
- Depois dela, só a branch. O nome da conversa chegou a aparecer ali e saiu na UI v17.
- O título da janela começa pelo projeto: `loja · devtator`. Ajuda no Alt+Tab.

## Cor do projeto

- Cada tema tem 8 cores, de `project_1` a `project_8`.
- Na primeira vez, o projeto ganha a cor menos usada. Depois é sempre a mesma, em qualquer janela.
- Clicar na etiqueta passa para a próxima cor.
- Ficam em `~/.config/devtator/cores.toml`, uma linha por pasta. Dá para editar à mão. Se o arquivo tiver erro, o devtator não mexe nele. Pasta que não existe mais sai na próxima gravação.

## Branch

- É lida no máximo uma vez por segundo, e só depois de o harness ou o terminal escrever algo.

## Pouco espaço

- Com menos de 60 colunas, a etiqueta mostra só o nome, sem a pasta de cima.
- A branch cabe inteira ou some. Os botões e a etiqueta ficam.

## Diff

- A faixa em cima do código mostra só o nome do arquivo. O caminho inteiro continua na lista.

## Critérios de aceite

- [x] Duas pastas novas ganham cores diferentes, e cada uma mantém a sua ao reabrir.
- [x] Trocar de branch aparece no header sem reabrir.
- [x] Parado, continua em 0% de CPU.
