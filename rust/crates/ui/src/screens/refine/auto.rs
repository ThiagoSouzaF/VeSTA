//! O refino automático: o que está na fila, ligar e desligar, quem revisa, quando, e as últimas revisões.

use gpui_kit::{assets::IconName, component::switch::Switch, prelude::FluentBuilder, *};
use vesta_contract::{
    Event,
    agents::Agents,
    ai::{Connection, Connections},
    event::Domain,
    memory::RunStatus,
    refine::*,
    skills::Skills,
};

use super::queue::{self, Waiting};
use crate::{
    bridge::{ask, listen, tell},
    format::{moment, plural},
    kit::{
        button, button_off, empty, field, heading, hud, icon, installed_ais, models_of, page, panel, picker,
        section, segmented,
    },
    nav::{self, Route},
    schedule::Scheduler,
    theme::ActiveInk,
};

pub struct RefineAutoScreen {
    config: Option<RefineAuto>,
    candidates: Vec<Candidate>,
    skills: Vec<Waiting>,
    agents: Vec<Waiting>,
    connections: Vec<Connection>,
    scheduler: Entity<Scheduler>,
}

impl RefineAutoScreen {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        listen(cx, |this: &mut Self, event, cx| {
            if let Event::Changed(Domain::Refine | Domain::Skills | Domain::Agents) = event {
                this.load(cx);
            }
        });
        ask(Connections::default(), cx, |this: &mut Self, connections, cx| {
            this.connections = connections;
            cx.notify();
        });
        let scheduler = cx.new(|cx| {
            let save = |schedule, cx: &mut App| {
                tell(SetRefineAuto { schedule: Some(schedule), ..Default::default() }, cx)
            };
            Scheduler::new(save, window, cx)
        });
        let mut this = Self {
            config: None,
            candidates: Vec::new(),
            skills: Vec::new(),
            agents: Vec::new(),
            connections: Vec::new(),
            scheduler,
        };
        this.load(cx);
        this
    }

    fn load(&mut self, cx: &mut Context<Self>) {
        ask(RefineAutoStatus, cx, |this: &mut Self, config, cx| {
            this.scheduler.update(cx, |s, cx| s.show(config.schedule.clone(), cx));
            this.config = Some(config);
            cx.notify();
        });
        ask(RefineCandidates, cx, |this: &mut Self, candidates, cx| {
            this.candidates = candidates;
            cx.notify();
        });
        ask(Skills, cx, |this: &mut Self, overview, cx| {
            let waiting = overview.skills.into_iter().filter(|s| s.proposal.is_some());
            this.skills = waiting.map(|s| (Target::skill(&s.name), format!("/{}", s.name))).collect();
            cx.notify();
        });
        ask(Agents, cx, |this: &mut Self, agents, cx| {
            let waiting = agents.into_iter().filter(|a| a.proposal.is_some());
            this.agents = waiting.map(|a| (Target::agent(a.id), a.name)).collect();
            cx.notify();
        });
    }

    fn now(&self, config: &RefineAuto, cx: &App) -> Div {
        let ink = cx.ink();
        let running = config.runs.first().is_some_and(|r| r.status == RunStatus::Running);
        let title = match (running, self.candidates.len()) {
            (true, _) => "Revisando…".to_owned(),
            (false, 0) => "Nada com sinal de problema".into(),
            (false, n) => plural(n, "com sinal de problema", "com sinais de problema"),
        };
        let next = match config.next_run_at.filter(|_| config.enabled) {
            Some(at) => format!("Próxima revisão: {}.", moment(at)),
            None if config.enabled => "Só revisa quando você mandar.".into(),
            None => "Desligado: só revisa quando você mandar.".into(),
        };
        let run = if running || self.candidates.is_empty() {
            button_off("Revisar agora", cx).into_any_element()
        } else {
            button("run-refine", "Revisar agora", true, cx)
                // A resposta é o id da revisão; o andamento chega por evento.
                .on_click(|_, _, cx| tell(RunRefineAuto, cx))
                .into_any_element()
        };
        let switch = Switch::new("refine-enabled")
            .checked(config.enabled)
            .accessibility_label("Ligar o refino automático")
            .on_click(|on, _, cx| tell(SetRefineAuto { enabled: Some(*on), ..Default::default() }, cx));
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
                    .child(div().w_full().text_color(ink.muted).child(next)),
            )
            .child(switch)
            .child(run)
    }

    fn who(&self, config: &RefineAuto, cx: &App) -> Div {
        let mut ais = installed_ais(&self.connections);
        // A escolha salva continua à vista mesmo que a IA tenha saído do computador.
        if !ais.iter().any(|a| a.0 == config.provider) {
            ais.push((config.provider, config.provider.name().into()));
        }
        let ai = picker("refine-auto-ai", ais, &config.provider, cx, |provider, _, cx| {
            tell(SetRefineAuto { provider: Some(provider), ..Default::default() }, cx)
        });
        let models = models_of(&self.connections, config.provider);
        let model = picker("refine-auto-model", models, &config.model, cx, |model, _, cx| {
            tell(SetRefineAuto { model: Some(model), ..Default::default() }, cx)
        });
        let numbers: Vec<(u32, &str)> = PER_RUN.into_iter().zip(["1", "2", "3", "5"]).collect();
        let per_run = segmented("refine-per-run", &numbers, config.per_run, cx, |n, _, cx| {
            tell(SetRefineAuto { per_run: Some(n), ..Default::default() }, cx)
        });
        panel(cx)
            .flex()
            .flex_col()
            .gap_3()
            .p_4()
            .child(section("Quem revisa", cx))
            .child(
                div().flex().flex_wrap().gap_4().child(field("IA", ai, cx)).child(field("Modelo", model, cx)),
            )
            .child(field("Por vez, as mais urgentes primeiro", div().flex().child(per_run), cx))
    }
}

fn run_row(run: &AutoRun, cx: &App) -> Div {
    let ink = cx.ink();
    let (mark, text) = match run.status {
        RunStatus::Running => (IconName::LoaderCircle, "Trabalhando…".to_owned()),
        RunStatus::Error => (IconName::TriangleAlert, run.error.clone()),
        RunStatus::Ok => {
            let names: Vec<&str> = run.items.iter().filter(|i| i.proposed).map(|i| i.name.as_str()).collect();
            let mut text = format!(
                "{}, {}",
                plural(run.reviewed as usize, "revisada", "revisadas"),
                plural(run.proposed as usize, "proposta", "propostas"),
            );
            if !names.is_empty() {
                text = format!("{text}: {}", names.join(", "));
            }
            (IconName::Check, text)
        }
    };
    let how = if run.trigger == "schedule" { "agendada" } else { "à mão" };
    div()
        .flex()
        .gap_3()
        .py_2()
        .border_t_1()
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
                        .w_full()
                        .text_sm()
                        .when(run.status == RunStatus::Error, |d| d.font_weight(FontWeight::BOLD))
                        .child(text),
                ),
        )
}

impl Render for RefineAutoScreen {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ink = cx.ink();
        let leave = button("refine-auto-leave", "Ir para Skills", false, cx)
            .on_click(|_, _, cx| nav::go(Route::Skills, cx));
        let header = div()
            .relative()
            .child(heading(
                6,
                "Refino automático",
                "Melhora, se você deixar.",
                "O VeSTA conta usos, correções e erros. A IA propõe; nada muda sem o seu sim.",
                cx,
            ))
            .child(div().absolute().top_0().right_0().child(leave));
        let Some(config) = &self.config else { return page("refine-auto", header) };
        let waiting: Vec<Waiting> = self.skills.iter().chain(&self.agents).cloned().collect();
        let runs = if config.runs.is_empty() {
            empty("Ainda não revisou", "As últimas revisões aparecem aqui.", cx)
        } else {
            panel(cx)
                .flex()
                .flex_col()
                .gap_2()
                .p_4()
                .child(section("Últimas revisões", cx))
                .child(div().children(config.runs.iter().map(|r| run_row(r, cx))))
        };
        let body = div()
            .flex()
            .flex_col()
            .gap_4()
            .child(header.mb(px(-16.)))
            .child(self.now(config, cx))
            .when(!waiting.is_empty(), |d| d.child(queue::waiting(&waiting, cx)))
            .when(!self.candidates.is_empty(), |d| d.child(queue::candidates(&self.candidates, cx)))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_stretch()
                    .gap_4()
                    .child(self.who(config, cx).w(px(330.)))
                    .child(div().flex_1().min_w(px(380.)).child(self.scheduler.clone())),
            )
            .child(runs)
            .child(div().w_full().text_sm().text_color(ink.muted).child(
                "Só o que tem sinal de problema vai para a IA escolhida, que lê a evidência usando a sua \
                 assinatura e, com motivo claro, deixa uma proposta.",
            ));
        page("refine-auto", body)
    }
}
