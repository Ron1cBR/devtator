# Spec 10: Uso do Claude

Status: implementada em 22/12/2026

## Objetivo

Saber, sem sair da conversa, quanto do contexto e dos limites do plano já foi e quanto falta para o limite de 5 horas zerar.

## Como fica

```
────────────────────────────────────────────────
>
────────────────────────────────────────────────
  contexto 42%   5h 9% zera em 2h40, às 16:00   7d 39% zera 23/12 às 11:00
  ▸▸ bypass permissions on (shift+tab to cycle)
```

- **contexto**: o quanto a conversa já encheu, até o ponto em que o Claude compacta.
- **5h**: quanto do limite de 5 horas já foi, quanto falta para zerar (`2h40`, `35min`) e a hora.
- **7d**: quanto do limite da semana já foi, e a data e a hora em que zera.
- A porcentagem é verde, amarela a partir de 75% e vermelha a partir de 90%, em negrito. As cores estão em cada tema: `usage_low`, `usage_high` e `usage_full`.
- As horas são as do fuso do computador.
- Sem espaço, nesta ordem: sai o tempo que falta; ficam só os horários (`16:00` e `23/12 11:00`); o contexto sai.
- Tudo em cinza sumia embaixo da caixa, e barras ocupavam espaço demais.

## Por que nesta linha

A primeira ideia era o header. Mas o Claude só conta esses números para a *status line* dele, e ligar uma sempre ocupa uma linha embaixo da caixa de texto, mesmo sem escrever nada (testado com o Claude Code 2.1.355). Como a linha se perde de qualquer jeito, o uso fica nela. Os hooks não ocupam a linha, mas só trazem o contexto.

## De onde vêm os números

- O devtator abre o Claude com `claude --settings`, e se põe como a status line só daquela sessão. Nada muda em `~/.claude`.
- A cada resposta, e a cada minuto parado, o Claude chama `devtator --uso` com os dados, e ele escreve a linha. Não gasta tokens, e nada é gravado.
- Cada chamada leva 2 ms.

## Quando não aparece

- Os limites só existem nos planos por assinatura. Com chave de API, aparece só o contexto.
- O contexto aparece depois da primeira resposta, também ao continuar uma conversa. Antes dela, o Claude mede contra a janela inteira, e o número sairia menor do que é.
- Enquanto o Claude pede uma permissão ou mostra a ajuda, ele esconde a linha.
- Quem já tem uma status line, sua ou do projeto, continua com ela. O mesmo vale para um comando que já tenha `--settings`.
- Codex e Kiro não têm forma oficial de informar o uso.

## Fora desta spec

- Tokens, custo em dólar, memória e processador.

## Critérios de aceite

- [x] Os limites batem com o `/usage` do Claude.
- [x] O tempo diminui sozinho, com o Claude parado.
- [x] `~/.claude/settings.json` fica igual antes e depois da sessão, e os hooks do projeto continuam rodando.
- [x] Uma status line própria continua no lugar.
- [x] A linha cabe em qualquer largura, inclusive com o diff ao lado.
- [x] Parado, o devtator continua em 0% de CPU.
