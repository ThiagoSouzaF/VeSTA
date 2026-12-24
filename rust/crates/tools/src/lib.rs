//! As ferramentas MCP que o VeSTA oferece às IAs das conversas, num servidor local: `vesta-quest` (o chat de uma quest
//! conduz a quest dele), `vesta-app` (preferências, backup e quests), `vesta-team` (o quadro de uma equipe) e `vesta-skills` (a biblioteca de skills). Cada
//! ferramenta é um punhado de pedidos ao hub. Veja `vesta_contract::tools`.

mod app;
mod quest;
mod rpc;
mod server;
mod skills;
mod team;
mod tool;
mod views;

use std::sync::Arc;

use anyhow::Result;
use vesta_contract::{chat::GetChat, tools::*};
use vesta_hub::Hub;

use crate::{server::Server, tool::Kind};

pub fn mount(hub: &Hub) {
    let server = Arc::new(Server::new(hub.clone()));
    let owner = server.clone();
    hub.serve(move |ToolsFor { chat }| {
        let server = owner.clone();
        async move { toolbox(&server, &chat).await }
    });
    hub.on_stop(move || async move { server.stop().await });
}

/// Os servidores que este chat pode usar agora, cada um com o seu token. Um que falhe não leva os outros junto.
async fn toolbox(server: &Arc<Server>, id: &str) -> Result<Toolbox> {
    let chat = server.hub.ask(GetChat(id.into())).await?;
    let mut toolbox = Toolbox::default();
    for kind in Kind::ALL {
        if !kind.allows(&server.hub, &chat).await {
            continue;
        }
        let (url, token) = server.endpoint(kind, id).await?;
        let (name, token_env) = (kind.name().to_owned(), kind.token_env().to_owned());
        toolbox.servers.push(ToolServer { name, url, token, token_env });
        toolbox.hints.extend(kind.hint(&server.hub, &chat).await);
    }
    Ok(toolbox)
}
