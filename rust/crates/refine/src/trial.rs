//! Testa a proposta de uma skill antes do sim: a versão em uso e a nova atendem os mesmos pedidos, sem conversa nem
//! ferramentas, e um juiz que não sabe qual é qual compara. Numa skill "A IA decide", a descrição também é testada.

use std::sync::Arc;

use anyhow::{Context, Result, bail};
use vesta_contract::{
    ai::{AskAi, Provider},
    new_id,
    redact::redact,
    refine::*,
    skills::*,
};

use crate::{Ctx, locked, prompts, serve};

const MINUTES: u64 = 10;

struct Test {
    ctx: Arc<Ctx>,
    name: String,
    model: String,
    /// O andamento, gravado na proposta a cada passo.
    trial: Trial,
    /// A proposta testada; se outra a substituir, o resultado não é escrito nela.
    proposal_at: i64,
}

pub fn serve_all(ctx: &Arc<Ctx>) {
    serve(ctx, start);
}

async fn start(ctx: Arc<Ctx>, request: TestProposal) -> Result<()> {
    let TestProposal { name, provider, model } = request;
    ctx.skill(&name).await?;
    let files = ctx.hub.ask(ReadSkillProposal(name.clone())).await?.context("Não há proposta esperando")?;
    if !locked(&ctx.testing).insert(name.clone()) {
        bail!("Esta proposta já está sendo testada");
    }
    let trial = Trial {
        step: "Preparando os pedidos de teste".into(),
        at: ctx.now(),
        provider: provider.unwrap_or(files.meta.provider),
        ..Default::default()
    };
    let mut test = Test { ctx: ctx.clone(), name: name.clone(), model, trial, proposal_at: files.meta.at };
    if let Err(e) = test.save().await {
        locked(&ctx.testing).remove(&name);
        return Err(e);
    }
    ctx.hub.clone().spawn(async move {
        if let Err(e) = test.run(files).await {
            test.trial.status = TrialStatus::Error;
            test.trial.error = redact(&format!("{e:#}")).chars().take(400).collect();
        }
        test.trial.step = String::new();
        test.trial.ended_at = Some(test.ctx.now());
        if let Err(e) = test.save().await {
            eprintln!("Não deu para gravar o teste de /{}: {e:#}", test.name);
        }
        locked(&test.ctx.testing).remove(&test.name);
    });
    Ok(())
}

impl Test {
    async fn save(&self) -> Result<()> {
        let request =
            SetSkillTrial { name: self.name.clone(), at: self.proposal_at, trial: self.trial.clone() };
        self.ctx.hub.ask(request).await
    }

    async fn step(&mut self, step: String) -> Result<()> {
        self.trial.step = step;
        self.save().await
    }

    async fn ask(&self, prompt: String) -> Result<String> {
        let provider: Provider = self.trial.provider;
        let request = AskAi { minutes: MINUTES, ..AskAi::reading(provider, self.model.clone(), prompt) };
        self.ctx.hub.ask(request).await
    }

    async fn run(&mut self, files: SkillProposalFiles) -> Result<()> {
        let skill = self.ctx.skill(&self.name).await?;
        let wants_triggers = skill.meta.mode == SkillMode::Auto;
        let mut cases = files.meta.tests.clone();
        let mut triggers = Vec::new();
        if cases.is_empty() || wants_triggers {
            let prompt = prompts::plan(&self.name, &files.text, cases.is_empty(), wants_triggers);
            let (planned, found) = prompts::read_plan(&self.ask(prompt).await?);
            if cases.is_empty() {
                cases = planned;
            }
            if wants_triggers {
                triggers = found;
            }
        }
        if cases.is_empty() {
            bail!("A IA não preparou pedidos de teste.");
        }
        let mut answers = Vec::new();
        for (i, case) in cases.iter().enumerate() {
            self.step(format!("Rodando o pedido {} de {} nas duas versões", i + 1, cases.len())).await?;
            answers.push(tokio::try_join!(
                self.ask(prompts::trial(&files.current_body, &case.pedido)),
                self.ask(prompts::trial(&files.body, &case.pedido)),
            )?);
        }
        self.step("O juiz está comparando as respostas".into()).await?;
        // Um id aleatório decide a ordem: não precisa de mais um gerador.
        let flips: Vec<bool> = cases.iter().map(|_| new_id().as_bytes()[0].is_multiple_of(2)).collect();
        let reply = self.ask(prompts::judge(&cases, &answers, &flips)).await?;
        self.trial.cases = prompts::read_judge(&reply, &cases, &flips);
        for case in &self.trial.cases {
            match case.winner {
                Winner::Proposta => self.trial.wins.proposta += 1,
                Winner::Atual => self.trial.wins.atual += 1,
                Winner::Empate => self.trial.wins.empate += 1,
            }
        }
        if !triggers.is_empty() {
            self.step("Conferindo se a descrição faz a IA escolher a skill".into()).await?;
            self.trial.triggers = Some(self.routing(&files, &triggers).await?);
        }
        self.trial.status = TrialStatus::Done;
        Ok(())
    }

    async fn routing(&self, files: &SkillProposalFiles, triggers: &[prompts::Trigger]) -> Result<Triggers> {
        let others: Vec<(String, String)> = self
            .ctx
            .hub
            .ask(Skills)
            .await?
            .skills
            .into_iter()
            .filter(|s| s.name != self.name && s.enabled && s.mode == SkillMode::Auto)
            .map(|s| (s.name, s.description))
            .collect();
        let ask = async |description: &str| {
            let mut catalog = others.clone();
            catalog.push((self.name.clone(), description.to_owned()));
            let reply = self.ask(prompts::route(&catalog, triggers)).await?;
            anyhow::Ok(prompts::read_route(&reply, triggers, &self.name))
        };
        let same = files.current_description == files.description;
        let before = ask(&files.current_description).await?;
        let after = if same { before.clone() } else { ask(&files.description).await? };
        let hits = |list: &[bool]| list.iter().filter(|ok| **ok).count() as u32;
        Ok(Triggers {
            total: triggers.len() as u32,
            same,
            atual: hits(&before),
            proposta: hits(&after),
            misses: triggers
                .iter()
                .zip(before.iter().zip(&after))
                .filter(|(_, (a, p))| !**a || !**p)
                .map(|(t, (a, p))| Miss { pedido: t.pedido.clone(), deve: t.deve, atual: *a, proposta: *p })
                .collect(),
        })
    }
}

/// Um teste que o app fechou no meio fica marcado como falho.
pub async fn recover(ctx: Arc<Ctx>) {
    let Ok(overview) = ctx.hub.ask(Skills).await else { return };
    for skill in overview.skills {
        let meta = skill.proposal.and_then(|p| serde_json::from_value::<ProposalMeta>(p).ok());
        let Some(ProposalMeta { at, test: Some(mut trial), .. }) = meta else { continue };
        if trial.status != TrialStatus::Running || locked(&ctx.testing).contains(&skill.name) {
            continue;
        }
        trial.status = TrialStatus::Error;
        trial.step = String::new();
        trial.error = "O VeSTA fechou durante o teste.".into();
        if let Err(e) = ctx.hub.ask(SetSkillTrial { name: skill.name, at, trial }).await {
            eprintln!("Não deu para encerrar um teste antigo: {e:#}");
        }
    }
}
