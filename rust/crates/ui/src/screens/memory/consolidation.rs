//! A consolidação: uma IA lê as conversas novas e junta o que se repete. Quem faz, quando e o que já fez.

use gpui_kit::{assets::IconName, prelude::FluentBuilder, *};
use vesta_contract::{
    Event,
    ai::{Connection, Connections},
    event::Domain,
    memory::{Consolidation, GetConsolidation, Run, RunConsolidation, RunStatus, SetConsolidation},
};

use crate::{
    bridge::{ask, listen, tell},
    format::{moment, plural},
    kit::{button, button_off, field, hud, icon, installed_ais, models_of, panel, picker, section},
    schedule::Scheduler,
    theme::ActiveInk,
};

pub struct ConsolidationView {
    config: Option<Consolidation>,
    connections: Vec<Connection>,
    scheduler: Entity<Scheduler>,
}

impl ConsolidationView {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        listen(cx, |this, event, cx| {
            if matches!(event, Event::Changed(Domain::Memory)) {
                this.load(cx);
            }
        });
        ask(Connections::default(), cx, |this: &mut Self, connections, cx| {
            this.connections = connections;
            cx.notify();
        });
        let scheduler = cx.new(|cx| {
            let save = |schedule, cx: &mut App| {
                tell(SetConsolidation { schedule: Some(schedule), ..Default::default() }, cx)
            };
            Scheduler::new(save, window, cx)
        });
        let mut this = Self { config: None, connections: Vec::new(), scheduler };
        this.load(cx);
        this
    }

    fn load(&mut self, cx: &mut Context<Self>) {
        ask(GetConsolidation, cx, |this, config, cx| {
            this.scheduler.update(cx, |s, cx| s.show(config.schedule.clone(), cx));
            this.config = Some(config);
            cx.notify();
        });
    }

    fn now(&self, config: &Consolidation, cx: &Context<Self>) -> Div {
        let ink = cx.ink();
        let running = config.runs.first().is_some_and(|r| r.status == RunStatus::Running);
        let title = match (running, config.waiting) {
            (true, _) => "Consolidando…".to_owned(),
            (false, 0) => "Nada esperando".into(),
            (false, n) => plural(n, "conversa esperando", "conversas esperando"),
        };
        let next = config.next_run_at.map_or_else(
            || "Só roda quando você mandar.".into(),
            |at| format!("Próxima execução: {}.", moment(at)),
        );
        let run = if running {
            button_off("Rodando…", cx).into_any_element()
        } else {
            button("run-consolidation", "Rodar agora", true, cx)
                .on_click(|_, _, cx| {
                    // A resposta é o id da execução; o andamento chega por evento.
                    tell(RunConsolidation, cx)
                })
                .into_any_element()
        };
        panel(cx)
            .flex()
            .items_center()
            .gap_4()
            .p_4()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .text_size(rems(1.4))
                            .font_weight(FontWeight::BOLD)
                            .text_color(ink.ink)
                            .child(title),
                    )
                    .child(div().text_color(ink.muted).child(next)),
            )
            .child(run)
    }

    fn who(&self, config: &Consolidation, cx: &Context<Self>) -> Div {
        let mut ais = installed_ais(&self.connections);
        // A escolha salva continua à vista mesmo que a IA tenha saído do computador.
        if !ais.iter().any(|a| a.0 == config.provider) {
            ais.push((config.provider, config.provider.name().into()));
        }
        let ai = picker("consolidation-ai", ais, &config.provider, cx, |provider, _, cx| {
            tell(SetConsolidation { provider: Some(provider), ..Default::default() }, cx)
        });
        let models = models_of(&self.connections, config.provider);
        let model = picker("consolidation-model", models, &config.model, cx, |model, _, cx| {
            tell(SetConsolidation { model: Some(model), ..Default::default() }, cx)
        });
        panel(cx).flex().flex_col().gap_3().p_4().child(section("Quem faz", cx)).child(
            div().flex().flex_wrap().gap_4().child(field("IA", ai, cx)).child(field("Modelo", model, cx)),
        )
    }
}

fn run_row(run: &Run, cx: &App) -> Div {
    let ink = cx.ink();
    let (mark, text) = match run.status {
        RunStatus::Running => (IconName::LoaderCircle, "Trabalhando…".to_owned()),
        RunStatus::Error => (IconName::TriangleAlert, run.error.clone()),
        RunStatus::Ok => (
            IconName::Check,
            format!(
                "{}, {}, {}, {}",
                plural(run.stretches, "conversa nova", "conversas novas"),
                plural(run.reviewed, "memória revisada", "memórias revisadas"),
                plural(run.pages, "página escrita", "páginas escritas"),
                plural(run.removed, "juntada ou removida", "juntadas ou removidas"),
            ),
        ),
    };
    let how = if run.trigger == "schedule" { "agendada" } else { "à mão" };
    div()
        .flex()
        .gap_3()
        .px_4()
        .py_2()
        .border_b_1()
        .border_color(ink.border)
        .child(icon(mark).text_color(ink.ink))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(
                    hud(format!("{} · {} · {how}", moment(run.at), run.provider.name()))
                        .text_color(ink.faint),
                )
                .child(
                    div()
                        .text_sm()
                        .when(run.status == RunStatus::Error, |d| d.font_weight(FontWeight::BOLD))
                        .child(text),
                ),
        )
}

impl Render for ConsolidationView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ink = cx.ink();
        let Some(config) = &self.config else { return div().into_any_element() };
        let runs = if config.runs.is_empty() {
            div().p_4().text_color(ink.muted).child("Ainda não rodou.")
        } else {
            div().children(config.runs.iter().take(10).map(|r| run_row(r, cx)))
        };
        div()
            .id("consolidation")
            .size_full()
            .overflow_y_scroll()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_4()
                    .child(self.now(config, cx))
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_stretch()
                            .gap_4()
                            .child(self.who(config, cx).w(px(330.)))
                            .child(div().flex_1().min_w(px(380.)).child(self.scheduler.clone())),
                    )
                    .child(
                        panel(cx)
                            .child(div().px_4().py_3().border_b_1().border_color(ink.border).child(section("Últimas execuções", cx)))
                            .child(runs),
                    )
                    .child(div().text_sm().text_color(ink.muted).child(
                        "A IA escolhida lê as conversas novas e as memórias que vieram de conversas (sem senhas e \
                         chaves), junta o que se repete e anota regras e decisões, usando a sua assinatura. O que \
                         você escreveu não é mexido.",
                    )),
            )
            .into_any_element()
    }
}
