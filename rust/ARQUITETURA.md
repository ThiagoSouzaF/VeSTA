# VeSTA em Rust: arquitetura

Objetivo: gastar pouco do computador, manter a cara de mangá em preto e branco e poder crescer com controle.

```
            telas (ui)                     serviços (um crate por domínio)
  início  chat  uso  conexões ...     desk  chat  ai  memory  skills  files  backup ...
        \    |    /                        \     |     |      /
         \   |   /     pedidos e eventos    \    |     |     /
          +--------------------  hub  -----------------------+
                                  |
                       contract (tipos, pedidos, eventos)
```

- **`contract`**: tipos, `Request` e `Event`. Só dados e regras puras: sem disco, rede ou processo.
- **`hub`**: a peça central. `serve` registra quem atende um pedido, `ask` faz um pedido, `emit`/`listen` são os eventos,
  `on_stop` encerra os serviços na ordem inversa.
- **`store`**: SQLite. `chats`/`messages` têm tabela própria; as outras coleções usam `docs(kind)`; os registros únicos,
  `record(key)`.
- **Serviços**: um crate por domínio com `pub fn mount(hub: &Hub, ...)`, que registra os pedidos que ele atende.
- **`ui`**: gpui. Uma tela por módulo, cada uma dona do próprio estado.
- **`app`**: o executável. Só abre os dados, monta os serviços e abre a janela.

## Regras

1. Um serviço nunca importa outro serviço e uma tela nunca importa um serviço: os dois conhecem `contract` e `hub`.
   Bibliotecas (`store`, `ai`) não são serviços e podem ser importadas por quem precisa.
2. Nada de estado global nem de mandar o estado inteiro. Um evento leva só o que mudou.
3. Grave só o que mudou. Nunca leia todas as mensagens de um chat para mostrar as últimas.
4. Código simples e direto: funções curtas, nomes claros, sem camada que só repassa, sem opção que ninguém usa. Arquivos
   com até umas 300 linhas. Nomes em inglês; comentários, mensagens e textos de tela em português do Brasil. Comente o
   porquê, não o quê.
5. Erros são `anyhow::Result` com mensagem que a pessoa entende. `unwrap` só onde falhar é impossível, com `expect`
   dizendo por quê. Nada de `unsafe` fora de um módulo pequeno para o Windows.
6. Trabalho que bloqueia (disco pesado, compactação, criptografia) vai em `tokio::task::spawn_blocking`.
7. Testes ligados ao comportamento, sem redundância, no próprio crate. Dados de teste em `tempfile`.

## Segurança e privacidade

- Sem telemetria. Todo processo filho nasce de `vesta_proc::command` (ambiente com os opt-outs e sem janela).
- Segredos só pelo DPAPI (`vesta_proc::secret`), nunca em texto puro nem em log.
- Nunca grave em `~/.claude`, `~/.codex` ou `~/.agents`. Nunca encerre um processo pelo nome, só os que o VeSTA iniciou.
- Dados reais ficam em `%APPDATA%\VeSTA`. Testes e desenvolvimento usam `VESTA_DATA_DIR` numa pasta temporária.

## Rodar e verificar

- `cargo test --workspace` e `cargo clippy --workspace --all-targets`. Os testes de `places` precisam do Node e do Git Bash.
- Para abrir sem instalar: `VESTA_DATA_DIR` (pasta temporária) e `VESTA_RESOURCES` (uma pasta com `ai-memory.exe`, `skills/`,
  `systems/`, `mobile/` e `mermaid.min.js`). `VESTA_OFFSCREEN=1` abre a janela longe de qualquer monitor (`ui/src/native.rs`).
- `cargo build -p vesta-app --features driver` deixa um teste dirigir a janela por `GPUI_KIT_DRIVER=stdin`. Nunca vai na
  versão publicada.
- `node scripts/package.cjs` (na raiz do repositório) gera o instalador; com `--test <pasta>`, um que não toca no VeSTA instalado.
- O executor enviado às VPS (`crates/places/runner/*.cjs`) continua em Node: é o que existe lá.
