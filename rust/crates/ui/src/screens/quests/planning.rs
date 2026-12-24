//! O planejamento de uma quest em rascunho: o que está fazendo, o que deu errado e como pedir outro.

use gpui_kit::*;
use vesta_contract::quests::*;

use super::detail::Detail;
use crate::{
    bridge::tell,
    kit::{button, hud, installed_ais, models_of, picker, warning},
    nav::{self, Route},
    theme::ActiveInk,
};

impl Detail {
    /// O que o planejamento está fazendo, o que deu errado nele e como pedir outro.
    pub(super) fn planning(&self, quest: &Quest, cx: &Context<Self>) -> Option<Div> {
        if quest.status != QuestStatus::Draft {
            return None;
        }
        let ink = cx.ink();
        let planning = quest.planning.as_ref();
        let see = planning.map(|p| {
            let (chat, project) = (p.chat_id.clone(), quest.project_id.clone());
            button("plan-chat", "Ver o chat do plano", false, cx).on_click(move |_, _, cx| {
                nav::go(Route::Chat { chat: Some(chat.clone()), project: project.clone() }, cx)
            })
        });
        if let Some(p) = planning.filter(|p| p.status == PlanStatus::Running) {
            let text = format!("{} está montando o plano. Depois você revisa e edita.", p.provider.name());
            return Some(
                div().flex().flex_col().gap_2().child(warning(text, cx)).child(div().flex().children(see)),
            );
        }
        let error = planning.filter(|p| p.status == PlanStatus::Error).map(|p| {
            let why = p.error.as_deref().unwrap_or("o planejamento não terminou.");
            warning(format!("Não deu para montar o plano: {why}"), cx)
        });
        let notes = planning.filter(|p| !p.warnings.is_empty()).map(|p| warning(p.warnings.join(" "), cx));

        let ais = installed_ais(&self.connections);
        let fallback = planning.map(|p| p.provider).filter(|p| ais.iter().any(|a| a.0 == *p));
        let fallback = fallback.or_else(|| ais.first().map(|a| a.0));
        let (provider, model) = self.planner.clone().or(fallback.map(|p| (p, String::new())))?;
        let this = cx.entity();
        let ai = picker("replan-ai", ais, &provider, cx, move |ai, _, cx| {
            this.update(cx, |this, cx| (this.planner = Some((ai, String::new())), cx.notify()).1);
        });
        let this = cx.entity();
        let models = models_of(&self.connections, provider);
        let models = picker("replan-model", models, &model, cx, move |model, _, cx| {
            this.update(cx, |this, cx| (this.planner = Some((provider, model)), cx.notify()).1);
        });
        let id = quest.id.clone();
        let label = if planning.is_some() { "Planejar de novo" } else { "Planejar com IA" };
        let go = button("replan", label, false, cx)
            .on_click(move |_, _, cx| tell(Replan { id: id.clone(), provider, model: model.clone() }, cx));
        let row = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .child(hud("Planejador").text_color(ink.muted))
            .child(ai)
            .child(models)
            .child(go)
            .children(see);
        Some(div().flex().flex_col().gap_2().children(error).children(notes).child(row))
    }
}
