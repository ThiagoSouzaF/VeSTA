# 3. Receita de qualidade (o que separa arte de verdade de boneco articulado)

A pessoa reclamou de versões anteriores: "tudo muito estático, falta curvatura natural, as pessoas não estão realmente
sentadas, parecem quadrados conversando", "os braços se mexem como se tivessem pontos fixos; quero arte de verdade".
E amou a cena cyberpunk pronta do VeSTA. O que a fez funcionar, para você TRADUZIR para o estilo pedido:

1. **Mundo em camadas e vivo**: fundo distante, médio e próximo com parallax leve; dezenas de detalhes pequenos se
   mexendo (carros, drones, letreiros, chuva no vidro, vapor, cortina, plantas, um gato…). Atmosfera: luz com direção
   e cor, névoa/feixes, reflexos, grão.
2. **Cada estado tem objetos/interface do mundo** que aparecem e somem com animação: teclado holográfico e código
   rolando ao trabalhar; painel de chamada com onda de voz ao falar; timer/ampulheta girando ao esperar; um objeto na
   mão quando parado. (Mangá: balões, linhas de velocidade, retículas de emoção. Pixel art: interface de RPG, barra de
   XP, "!" e "?". Aquarela: esboços e cores que se pintam no ar.)
3. **Identidade forte por papel com um superpoder visual** (braço mecânico do Dev, olho óptico do Revisor, cabelo de
   fibra óptica do Líder; ou classes de RPG; ou ferramentas de ateliê). Silhueta própria e reconhecível.
4. **A mensagem é um objeto do mundo**: no `message` o remetente lança (cartão de dados, avião de papel, pergaminho,
   pássaro de papel); no `arrive` o destinatário recebe com efeito e reage.
5. **Pós-processamento no idioma do estilo**: bloom, glitch raro, grão; tremor de traço; dithering; papel e bordas
   que florescem.
6. **Desenho orgânico, não peças rígidas**: NADA de retângulo girando em pivô como braço. Membros como curvas que
   afinam, calculados por cinemática inversa até um alvo (ombro → cotovelo → mão); tronco que respira deformando o
   contorno; squash & stretch; movimento secundário com atraso (cabelo, roupa, fone, por mola); olhos com pálpebra que
   piscam e sacadas do olhar; bocas com formas diferentes ao falar. Ruído suave e tempos diferentes por personagem:
   nada em sincronia, nada de seno puro idêntico.
7. **Sentados de verdade**: cadeira, mesa à frente cobrindo as pernas, cotovelos na mesa ao trabalhar, perspectiva
   (os do fundo menores), luz e sombra coerentes.

# Polimento (acting)
1. Corpo que vira de verdade: ao falar com alguém, cabeça E tronco giram para ele (vista 3/4), não só os olhos.
2. Princípios de animação: antecipação antes do gesto, follow-through e assentamento depois, arcos nas mãos, tempos
   variados (rápido-devagar), pausas naturais. Nada de oscilação contínua mecânica.
3. Mãos com leitura: polegar + duas massas de dedos, pose diferente por ação (apontar, segurar, digitar, palma aberta).
4. No `arrive`, o destinatário reage na hora (sobressalto leve, levanta o olhar para o remetente, pega/lê, começa a
   trabalhar). No `message`, o remetente faz o gesto de envio.
5. Rostos e expressões legíveis na cena inteira: personagens grandes o bastante, contraste no rosto, sobrancelhas e
   boca marcadas.

# Desempenho
Camadas estáticas pintadas uma vez num canvas fora da tela; fundo em meia resolução se preciso; nada de `shadowBlur`
ou `clip` por quadro em muitas formas; texto pré-renderizado; um único `requestAnimationFrame`. 60 fps obrigatório.
O VeSTA mede os quadros por segundo com o canvas 2D desenhado na CPU, como num notebook sem aceleração de vídeo: com
GPU quase tudo chega a 60, sem ela uma cena pesada cai para 20. Abaixo de 50 fps a revisão manda deixar mais leve.

# Critérios de aceite
Sem erros no console; `ready` em menos de 1 s com todos os seats e anchors; todos os estados com movimento visível
nos closes; nenhum membro rígido em pivô; todos sentados e coerentes com o cenário; etiquetas sem cobrir rostos;
perto de 60 fps; funciona com 2 a 7 personagens.
