# 1. Protocolo da cena (o contrato técnico)

A cena é UM documento HTML autocontido (`scene.html`). Use a técnica que quiser: canvas 2D, SVG (inclusive morph de
`d` entre poses), CSS, JavaScript, quadros desenhados à mão, animação procedural (molas, ruído, easing). O VeSTA não
olha dentro da arte: só conversa com ela por mensagens.

## Onde roda
- Num `<iframe sandbox="allow-scripts">` sem `allow-same-origin` (origem opaca), com a CSP
  `default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; img-src data: blob:; font-src data:; media-src data: blob:`.
- NADA de rede: sem fetch/XHR/WebSocket, sem `<script src>`, sem imagens ou fontes externas, sem `http(s)://` nem `//`
  em `src`, `href`, `url()` ou `@import` (o VeSTA recusa o arquivo). Sem localStorage/cookies. Fontes do sistema
  (`system-ui`, `Georgia`, `Consolas`…) ou desenhe as letras. Imagens só como `data:` geradas por você (prefira desenhar).
- Ocupa a mesa inteira em 16:9. Desenhe num espaço lógico de **1600 x 900** e escale para `innerWidth`/`innerHeight`
  (e no evento `resize`), cobrindo tudo, sem barras. Para canvas, use `devicePixelRatio` para ficar nítido.
- Tamanho máximo 1,5 MB (mire < 400 KB). Leve: 60 fps num notebook comum.

## VeSTA → cena (`addEventListener('message', e => …)`, leia `e.data`)
- `{ type: 'init', members: [{ id, name, role, lead }], reducedMotion }`: uma vez, logo que a cena carrega. Inclui a
  pessoa, id `voce`. Só depois do `init` você sabe quem está na sala.
- `{ type: 'state', id, state }`: o que aquele personagem faz agora:
  `idle` parado (sempre com vida: respira, pisca, gesto ocioso de vez em quando) · `working` trabalhando (digita,
  escreve, lê) · `talking` falando (vira para com quem fala: use a última `message`) · `waiting` esperando resposta ou
  aprovação (impaciente, olha o relógio). Estado desconhecido = `idle`. Transição interpolada (0,3–0,6 s), nunca seca.
- `{ type: 'message', from, to, kind }`: uma mensagem saiu de `from` para `to` (`task`, `ask`, `answer`, `review`,
  `human`). O remetente faz o gesto de envio.
- `{ type: 'arrive', from, to, kind }`: a mensagem CHEGOU em `to` (~1,6 s depois). O destinatário reage na hora.
- `{ type: 'pause' }` / `{ type: 'resume' }`: pare e retome o laço de animação.
- `reducedMotion: true`: movimentos menores, nada piscando rápido.

## Cena → VeSTA (`parent.postMessage(dados, '*')`)
- `{ type: 'ready', seats: { <id>: { x, y } }, anchors: { <id>: [x, y] } }`: assim que estiver desenhada, no máximo
  1 s depois do `init` (sem `ready` em 5 s o VeSTA desiste da cena). Coordenadas no espaço 1600 x 900, TODOS os ids do
  `init`, números dentro do espaço.
  - `seats`: ponto logo ABAIXO de cada personagem onde o VeSTA põe a etiqueta (nome + estado, ~170 x 36 px, centrada
    em x, começando em y). Não pode cobrir rostos nem se sobrepor a outra etiqueta nem sair da mesa.
  - `anchors`: de onde saem os fios de cada um (o peito). Fios curvos ligam o líder aos outros.
- `{ type: 'anchors', anchors }`: mande de novo se os personagens mudarem de lugar.

## O que o VeSTA desenha por cima (não desenhe)
Etiqueta com nome e estado sob cada `seat`; fios curvos entre os `anchors` e o pacote da mensagem viajando. Não
escreva os nomes dos membros como etiqueta na arte.
