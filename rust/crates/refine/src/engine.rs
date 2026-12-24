//! O refino conversado: abrir o chat, guardar o que a IA propõe e fazer o que a pessoa decidir.

use std::sync::Arc;

use anyhow::{Context, Result, bail};
use serde_json::{Value, json};
use vesta_contract::{Extra, agents::*, ai::Mode, chat::*, refine::*, skills::*};

use crate::{Ctx, brief, evidence, is_run, serve, target_of};

const MAX_TITLE: usize = 100;
const MAX_PROMPT: usize = 8000;
const MAX_CHANGES: usize = 12;
const MAX_TESTS: usize = 3;

pub fn serve_all(ctx: &Arc<Ctx>) {
    serve(ctx, start);
    serve(ctx, |c, GetProposal(target)| async move { proposal(&c, target).await });
    serve(ctx, |c, ApplyProposal(target)| async move {
        match target {
            Target::Skill { name } => c.hub.ask(ApplySkillProposal(name)).await,
            Target::Agent { id } => c.hub.ask(ApplyAgentProposal(id)).await,
        }
    });
    serve(ctx, |c, DiscardProposal(target)| async move {
        match target {
            Target::Skill { name } => c.hub.ask(DiscardSkillProposal(name)).await,
            Target::Agent { id } => c.hub.ask(DiscardAgentProposal(id)).await,
        }
    });
    serve(ctx, |c, RefineVersions(target)| async move { versions(&c, &target).await });
    serve(ctx, |c, r: ReadVersion| async move {
        match r.target {
            Target::Skill { name } => c.hub.ask(ReadSkillVersion { name, n: r.n }).await,
            Target::Agent { .. } => {
                let version = versions(&c, &r.target).await?.into_iter().find(|v| v.n == r.n);
                version.and_then(|v| v.prompt).context("Versão não encontrada")
            }
        }
    });
    serve(ctx, |c, r: RestoreVersion| async move {
        match r.target {
            Target::Skill { name } => c.hub.ask(RestoreSkillVersion { name, n: r.n }).await,
            Target::Agent { id } => c.hub.ask(RestoreAgentVersion { id, n: r.n }).await,
        }
    });
    serve(ctx, |c, RefineSignals(target)| async move {
        Ok(match target {
            Target::Skill { name } => evidence::skill_signals(&c, &c.skill(&name).await?.meta).await,
            Target::Agent { id } => evidence::agent_signals(&c, &c.agent(&id).await?).await,
        })
    });
    serve(ctx, |c, RefineBrief { chat }| async move {
        let chat = c.hub.ask(GetChat(chat)).await?;
        let Some(target) = target_of(&chat) else { return Ok(None) };
        let goal = chat.extra.get("refineGoal").and_then(Value::as_str).unwrap_or_default();
        brief::build(&c, &target, goal).await.map(Some)
    });
    serve(ctx, |c, RefineContext { chat }| async move {
        let target = refining(&c.hub.ask(GetChat(chat)).await?)?;
        Ok(RefineInfo {
            alvo: brief::label(&c, &target).await?,
            contexto: brief::build(&c, &target, "").await?,
        })
    });
    serve(ctx, propose);
}

fn refining(chat: &ChatHead) -> Result<Target> {
    target_of(chat).context("Este chat não está refinando nada")
}

/// Abre o chat de refino, ou segue no que já existe para o mesmo alvo.
async fn start(ctx: Arc<Ctx>, request: StartRefine) -> Result<String> {
    let StartRefine { target, provider, model, goal } = request;
    let goal = goal.trim().to_owned();
    let label = brief::label(&ctx, &target).await?;
    let _one = ctx.opening.lock().await;
    let chats = ctx.hub.ask(Chats).await?;
    if let Some(open) = chats.iter().find(|c| !is_run(c) && target_of(c).as_ref() == Some(&target)) {
        if !goal.is_empty() {
            let message = SendMessage { chat: open.id.clone(), text: goal, ..Default::default() };
            ctx.hub.ask(message).await?;
        }
        return Ok(open.id.clone());
    }
    let installed = ctx.installed().await?;
    let provider = provider.or_else(|| installed.first().copied()).context("Escolha a IA que vai refinar")?;
    if !installed.contains(&provider) {
        bail!("Essa IA não está instalada (tela Conexões)");
    }
    let (title, what, project) = match &target {
        Target::Skill { name } => (format!("Refinar {label}"), format!("a skill {name}"), None),
        Target::Agent { id } => {
            let project = ctx.agent(id).await?.project_id;
            (format!("Refinar agent {label}"), format!("o agent {label}"), project)
        }
    };
    let mut extra = Extra::new();
    extra.insert("refine".into(), serde_json::to_value(&target)?);
    extra.insert("refineGoal".into(), json!(goal));
    let chat = ctx
        .hub
        .ask(CreateChat {
            provider,
            model,
            mode: Mode::Read,
            project_id: project,
            title: title.chars().take(MAX_TITLE).collect(),
            extra,
            ..Default::default()
        })
        .await?;
    // Sem "/nome" no texto: ele carregaria a skill como se fosse para usar.
    let text = if goal.is_empty() { format!("Analise {what} e proponha melhorias.") } else { goal };
    let message = SendMessage { chat: chat.id.clone(), text, ..Default::default() };
    if let Err(e) = ctx.hub.ask(message).await {
        // O turno nem começou: o chat vazio vai junto.
        ctx.hub.ask(DeleteChat(chat.id)).await?;
        return Err(e);
    }
    Ok(chat.id)
}

fn text_of(value: &Value, max: usize) -> String {
    value.as_str().unwrap_or_default().trim().chars().take(max).collect()
}

fn lines(value: &Value, max: usize) -> Vec<String> {
    let items = value.as_array().into_iter().flatten().filter_map(Value::as_str);
    items.map(clean_note).filter(|l| !l.is_empty()).take(max).collect()
}

pub fn clean_tests(value: &Value) -> Vec<TestCase> {
    let items = value.as_array().into_iter().flatten();
    items
        .map(|t| TestCase {
            pedido: text_of(&t["pedido"], 1500),
            esperado: text_of(&t["esperado"], 400).split_whitespace().collect::<Vec<_>>().join(" "),
        })
        .filter(|t| !t.pedido.is_empty())
        .take(MAX_TESTS)
        .collect()
}

fn lesson_list(value: &Value) -> Option<Vec<String>> {
    let mut lessons: Vec<String> = Vec::new();
    for item in value.as_array()?.iter().filter_map(Value::as_str) {
        let line: String = item.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(240).collect();
        if !line.is_empty() && !lessons.contains(&line) {
            lessons.push(line);
        }
    }
    lessons.truncate(20);
    Some(lessons)
}

/// O que a IA propôs: fica esperando o sim, sem mudar nada em uso.
async fn propose(ctx: Arc<Ctx>, ProposeRefine { chat, args }: ProposeRefine) -> Result<Proposed> {
    let chat = ctx.hub.ask(GetChat(chat)).await?;
    let target = refining(&chat)?;
    let changes = lines(&args["mudancas"], MAX_CHANGES);
    if changes.is_empty() {
        bail!("Diga em \"mudancas\" o que mudou, uma linha por mudança.");
    }
    // O chat de uma revisão automática some quando ela termina: não há o que abrir.
    let auto = is_run(&chat);
    let mut meta = ProposalMeta {
        at: ctx.now(),
        chat_id: (!auto).then(|| chat.id.clone()),
        provider: chat.provider,
        from: if auto { "auto" } else { "chat" }.into(),
        changes,
        ..Default::default()
    };
    let (avisos, proximo) = match target {
        Target::Skill { name } => {
            meta.tests = clean_tests(&args["testes"]);
            let text = args["texto"].as_str().unwrap_or_default().to_owned();
            let warnings = ctx.hub.ask(ProposeSkill { name, text, meta }).await?;
            (warnings, "A pessoa vê as diferenças e aplica na tela Skills ou na barra deste chat.")
        }
        Target::Agent { id } => {
            let prompt = args["pedido"].as_str().unwrap_or_default().trim().to_owned();
            if prompt.is_empty() {
                bail!("Mande em \"pedido\" a tarefa completa do agent.");
            }
            if prompt.chars().count() > MAX_PROMPT {
                bail!("A tarefa passou de {MAX_PROMPT} caracteres: enxugue.");
            }
            let proposal = AgentProposal { prompt, lessons: lesson_list(&args["licoes"]), meta };
            ctx.hub.ask(ProposeAgent { id, proposal }).await?;
            (Vec::new(), "A pessoa vê as diferenças e aplica no Agent Mode ou na barra deste chat.")
        }
    };
    Ok(Proposed { guardada: true, avisos, proximo: proximo.into() })
}

async fn proposal(ctx: &Ctx, target: Target) -> Result<Option<Proposal>> {
    Ok(match target {
        Target::Skill { name } => ctx.hub.ask(ReadSkillProposal(name)).await?.map(|p| Proposal {
            meta: p.meta,
            text: p.text,
            current: p.current,
            ..Default::default()
        }),
        Target::Agent { id } => {
            let agent = ctx.agent(&id).await?;
            let current_lessons = agent.kept_lessons();
            agent.proposal.map(|p| Proposal {
                meta: p.meta,
                text: p.prompt,
                lessons: p.lessons,
                current: agent.prompt,
                current_lessons,
            })
        }
    })
}

async fn versions(ctx: &Ctx, target: &Target) -> Result<Vec<Version>> {
    Ok(match target {
        Target::Skill { name } => {
            let versions = ctx.skill(name).await?.meta.versions;
            versions.into_iter().filter_map(|v| serde_json::from_value(v).ok()).collect()
        }
        Target::Agent { id } => ctx.agent(id).await?.versions,
    })
}
