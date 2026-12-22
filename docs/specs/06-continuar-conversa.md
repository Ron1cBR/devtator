# Spec 06: Continuar a conversa

Status: implementada em 22/12/2026

## Objetivo

Fechar o Claude e voltar para a mesma conversa com um Enter ou um clique. Hoje é preciso abrir a pasta e dar `/resume` lá dentro.

## Como fica

```
devtator  /var/www

digite para buscar

continuar
› Cálculo do frete por faixa de CEP  cliente/loja         há 5 min
  Login com código por e-mail        painel                 há 2 h
  Página do evento no celular        site-evento             ontem

pastas
  blog                                               main
  cliente
```

- As 3 últimas conversas, com o nome que o Claude deu, a pasta e há quanto tempo você mexeu nela. Sem nome, aparece o começo da sua última mensagem.
- A última já vem escolhida: `dev` e Enter voltam para onde você estava. `↓` desce para as pastas.
- Enter numa pasta continua abrindo uma conversa nova.
- Ao digitar ou entrar numa pasta, as conversas somem. A busca não muda.
- Conversa aberta em outra janela não aparece, para não abrir a mesma duas vezes. A vaga fica para a próxima.
- Só entram conversas de pastas dentro da pasta base em que você escreveu algo. Sem nenhuma, a tela fica como é hoje.
- Tempo: `agora`, `há 5 min`, `há 2 h`, `ontem`, `há 3 dias` e, depois de uma semana, a data (`12/11`).
- O clique vale nas conversas e nas pastas. Para isso o devtator passa a receber o mouse nesta tela, e selecionar texto nela pede `Shift`.

## De onde vem

O devtator não grava nada. O Claude já guarda cada conversa em `~/.claude/projects/<pasta>/<número>.jsonl`:

- A hora da última alteração do arquivo diz há quanto tempo foi.
- O nome (`ai-title`) e a última mensagem (`last-prompt`) estão no fim do arquivo. A pasta original está no começo.
- `~/.claude/sessions/*.json` diz quais estão abertas agora.
- Para voltar: o comando do harness mais `--resume <número>`, na pasta original. O número só é aceito se for um UUID, porque o comando passa pelo `sh`.

Vale também depois de fechar a janela no X ou de a máquina desligar, e as conversas que você já tem aparecem desde o primeiro uso.

Esse formato é interno do Claude. Se mudar numa versão futura, as conversas deixam de aparecer e o resto continua funcionando.

## Limites

- Só com o Claude Code como harness. Kiro e Codex ficam para depois.
- Só é lido o começo e o fim (64 KB) das conversas mais recentes, uma vez, ao abrir. Se a última mensagem for maior que isso, até 1 MB do fim.
- Só com espaço na tela: com menos de 20 linhas, fica só a lista de pastas.
- Conversa aberta por script (`claude -p`) não aparece.
- Comando que já escolhe a conversa (`--continue`, `--resume`) ou que usa recursos do shell (`|`, `;`) fica sem o histórico.

## Critérios de aceite

- [x] Fechar e abrir de novo volta para a mesma conversa, por Enter e por clique.
- [x] A primeira tela continua aparecendo em menos de 5 ms (medido: 0,5 ms a mais com 55 conversas; a leitura leva 0,26 ms).
- [x] Conversa aberta em outra janela não aparece.
- [x] Arquivo estranho, vazio ou cortado não derruba a tela.
- [x] Sem o Claude instalado ou sem conversas, a tela é a de hoje.
