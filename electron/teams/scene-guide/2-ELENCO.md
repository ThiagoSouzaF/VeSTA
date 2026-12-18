# 2. Elenco dinâmico (qualquer equipe)

Uma equipe tem de 1 a 6 agents com ids, nomes e papéis quaisquer, mais a pessoa (`voce`, sempre presente). A cena
funciona com QUALQUER equipe, só a partir do `init.members` (`{ id, name, role, lead }`). A equipe listada na
mensagem é a real de agora, mas não a escreva no código.

1. **Nada de ids fixos.** Só `voce` é fixo.
2. **Arquétipos pelo papel.** Cada arquétipo tem um "superpoder" visual, objetos por estado e acting próprios:
   - `lead: true` → Líder (um só; se ninguém for lead, o primeiro membro).
   - pelo `role` + `name`, sem acentos e em minúsculas, por palavras-chave (pt e en):
     revis/review/qa/test/qualidade/seguran/audit → Revisor; doc/escrev/escrit/redat/write/text/conteud/pesquis →
     Docs; o resto (dev, código, front, back, design, dados…) → Dev. Um 4º/5º arquétipo (design, dados) é bem-vindo.
   - Sem clones: quando dois membros caem no mesmo arquétipo, varie a aparência de forma determinística pelo id (hash):
     tom de pele, cabelo (forma e cor), roupa/cor de destaque, acessório e, de preferência, o gênero visual.
3. **Layout para 2 a 7 personagens no total.** A sala se arranja pelo tamanho do elenco: lugares distribuídos com
   intenção (fileiras, profundidade, escala por distância), sem sala vazia de um lado nem gente sobreposta; `voce` com
   o lugar de destaque (poltrona, mesa de aprovação, trono). Rostos nunca atrás de objetos. Pense nos casos 2, 3, 5 e 7.
4. **Mensagens** funcionam para qualquer par `from`/`to`, inclusive `voce`.
5. **Textos na arte** (balão, placa): curtos, com o `name` do membro ou genéricos do papel.
