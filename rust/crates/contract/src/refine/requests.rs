//! Os pedidos do refino. Quem atende é o `vesta-refine`.

use super::*;
use crate::{memory::Schedule, request};

/// Abre o chat de refino (ou segue no que já existe). Responde o id do chat.
pub struct StartRefine {
    pub target: Target,
    /// `None`: a primeira IA instalada.
    pub provider: Option<Provider>,
    pub model: String,
    /// O que a pessoa quer melhorar; pode ser vazio.
    pub goal: String,
}
pub struct GetProposal(pub Target);
pub struct ApplyProposal(pub Target);
pub struct DiscardProposal(pub Target);
/// A mais nova primeiro.
pub struct RefineVersions(pub Target);
/// O SKILL.md ou a tarefa de uma versão.
pub struct ReadVersion {
    pub target: Target,
    pub n: u64,
}
pub struct RestoreVersion {
    pub target: Target,
    pub n: u64,
}
/// Testa em segundo plano a proposta de uma skill; o andamento fica em `ProposalMeta::test`.
pub struct TestProposal {
    pub name: String,
    /// `None`: a IA que propôs.
    pub provider: Option<Provider>,
    pub model: String,
}
pub struct RefineSignals(pub Target);
/// O que pede uma revisão agora, o mais urgente primeiro.
pub struct RefineCandidates;
pub struct RefineAutoStatus;
/// Só os campos preenchidos mudam.
#[derive(Default)]
pub struct SetRefineAuto {
    pub enabled: Option<bool>,
    pub provider: Option<Provider>,
    pub model: Option<String>,
    pub schedule: Option<Schedule>,
    pub per_run: Option<u32>,
}
/// "Revisar agora". Responde o id da revisão assim que ela começa.
pub struct RunRefineAuto;
/// O contexto que a IA de um chat de refino recebe antes de responder; `None` nos outros chats.
pub struct RefineBrief {
    pub chat: String,
}
/// Ferramenta `vesta_refine_context`.
pub struct RefineContext {
    pub chat: String,
}
/// Ferramenta `vesta_refine_propose`; `args` é o que a IA mandou.
pub struct ProposeRefine {
    pub chat: String,
    pub args: serde_json::Value,
}

request! {
    StartRefine => String;
    GetProposal => Option<Proposal>;
    ApplyProposal => ();
    DiscardProposal => ();
    RefineVersions => Vec<Version>;
    ReadVersion => String;
    RestoreVersion => ();
    TestProposal => ();
    RefineSignals => Signals;
    RefineCandidates => Vec<Candidate>;
    RefineAutoStatus => RefineAuto;
    SetRefineAuto => RefineAuto;
    RunRefineAuto => String;
    RefineBrief => Option<String>;
    RefineContext => RefineInfo;
    ProposeRefine => Proposed;
}
