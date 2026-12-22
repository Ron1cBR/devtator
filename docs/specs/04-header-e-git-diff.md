# Spec 04: Header e git diff

Status: implementada em 22/12/2026. A spec 07 mudou o que o header mostra e a 08 incluiu o terminal ao lado.

## Objetivo

Ver o que o harness está mudando sem sair dele, e ter um lugar para botões. O visual está em `../ui.md` e na prévia `../ui/preview.html`.

## Como a sessão desenha

O harness escreve num emulador de terminal na memória (`vt100`). O devtator monta a tela inteira (header, harness, divisão e diff) e manda para o terminal só o que mudou.

- No máximo um quadro a cada 8 ms. Tecla sozinha é desenhada na hora.
- Perguntas sobre cores, teclado e versão vão para o terminal de verdade. A posição do cursor quem responde é o devtator.
- O mouse é do devtator. Em cima do harness, é repassado do jeito que ele pediu, já na coluna e linha dele.
- Harness que não usa a tela inteira ganha um histórico de 2000 linhas pela roda do mouse. Ao sair, o que ele escreveu fica no terminal.
- Links clicáveis do harness (OSC 8) aparecem como texto comum.

## Git diff

- A lista tem tudo o que mudou desde o último commit, incluindo arquivos novos. Em repositório sem commit, tem tudo.
- Embaixo fica um arquivo só, inteiro, com as mudanças no lugar delas. A rolagem não sai dele: para ver outro, clique na lista.
- Só o arquivo escolhido fica na memória. Se ele deixar de ter mudanças, volta para o primeiro da lista.
- O git roda em outra thread, com `--no-optional-locks`, para nunca travar a digitação nem os comandos do harness.
- Atualiza até 1 s depois de o harness escrever algo, e a cada 5 s com ele parado. Em repositório lento, a espera cresce para o git usar no máximo 1/10 do tempo.
- Avisos do git são ignorados: milhares deles travavam a leitura (ex.: repositório com `core.autocrlf`).
- As cores do código, o trecho exato e o modo lateral estão na spec 05.
- Só as linhas visíveis são desenhadas. Ao atualizar, você continua no ponto que estava lendo, mesmo se entrarem linhas acima.
- Limites: 4 MB por arquivo e 500 arquivos novos na lista (o resumo avisa "ou mais"). Arquivo novo com mais de 1 MB aparece sem a contagem de linhas.

| Ação | Efeito |
|---|---|
| `F3` ou clique em `diff` | Abre e fecha |
| Roda do mouse | Rola o que está embaixo do ponteiro |
| Clique num arquivo | Abre ele, um pouco antes da primeira mudança |
| Arrastar a barra da direita | Rola direto para um ponto |
| Arrastar a divisão | Ajusta o tamanho |
| Dois cliques na divisão | Volta ao tamanho inicial |

## Critérios de aceite

- [x] Tecla aparece em menos de 5 ms, com e sem o diff (medido: 1,4 ms).
- [x] Com 300 arquivos alterados, o diff aparece em menos de 100 ms (medido: 50 ms) e trocar de arquivo leva menos de 50 ms (medido: 16 ms).
- [x] Parado e sem o diff, 0% de CPU. Com o diff, menos de 1%.
- [x] Nada deixa o devtator em 100% de um núcleo: terminal fechado, divisão segurada com o mouse parado, botão solto com o menu aberto ou leitura do git interrompida (`cargo test --test terminal_fechado`).
- [x] A memória não cresce com o uso (medido: igual depois de abrir e fechar o diff 200 vezes, o menu 160 e mudar a janela 240). O histórico para em 2.000 linhas, até 11 MB.
- [x] O diff aberto gasta menos de 2 MB a mais em arquivos comuns (medido: 0,2 MB com 300 arquivos alterados).
- [x] Claude Code, `vi` e `bash` funcionam com o diff aberto, inclusive ao redimensionar, colar e pausar com `Ctrl+Z`.
