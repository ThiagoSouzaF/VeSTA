//! O refino de uma skill ou de um agent: os sinais, a proposta esperando o sim, o pedido à IA e as versões. A lista do
//! que pede refino e a revisão automática ficam em [`RefineAutoScreen`].

mod auto;
mod diff;
mod proposal;
mod queue;
mod signals;
mod start;
mod trial;
mod versions;

pub use auto::RefineAutoScreen;

use gpui_kit::{
    component::input::{InputEvent, InputState},
    prelude::FluentBuilder,
    *,
};
use vesta_contract::{
    Event,
    agents::Agents,
    ai::{Connection, Connections, Provider},
    chat::{ChatHead, Chats},
    event::Domain,
    refine::*,
    skills::ReadSkill,
};

use crate::{
    bridge::{ask, listen, request},
    kit::{button, chapter, empty, hud, page},
    nav::{self, Route},
    theme::{ActiveInk, MONO},
};

/// Quem está sendo refinado, como a tela mostra.
struct Subject {
    label: String,
    /// A IA que o agent usa; uma skill começa pela primeira.
    provider: Option<Provider>,
    model: String,
}

pub struct RefineScreen {
    target: Target,
    subject: Option<Subject>,
    /// Foi excluído enquanto a tela existia (ou antes dela abrir).
    gone: bool,
    proposal: Option<proposal::Shown>,
    signals: Option<Signals>,
    versions: Vec<Version>,
    /// A versão aberta para leitura: número e texto.
    reading: Option<(u64, String)>,
    /// O chat de refino que já existe para este alvo.
    chat: Option<String>,
    connections: Vec<Connection>,
    /// A IA e o modelo que a pessoa escolheu.
    chosen: Option<(Provider, String)>,
    goal: Entity<InputState>,
    /// Um pedido que muda algo está no ar.
    busy: bool,
    _watch: Subscription,
}

fn refines(chat: &ChatHead, target: &Target) -> bool {
    let run = chat.extra.get("refineRun").is_some_and(|v| v == true);
    let of = chat.extra.get("refine").and_then(|v| serde_json::from_value::<Target>(v.clone()).ok());
    !run && of.as_ref() == Some(target)
}

impl RefineScreen {
    pub fn new(target: Target, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let goal =
            cx.new(|cx| InputState::new(window, cx).placeholder("O que você quer melhorar? (opcional)"));
        let watch = cx.subscribe(&goal, |this: &mut Self, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                this.start(cx);
            }
        });
        listen(cx, |this: &mut Self, event, cx| match event {
            Event::Changed(Domain::Refine | Domain::Skills | Domain::Agents) => this.load(cx),
            Event::Changed(Domain::Connections) => this.load_ais(cx),
            _ => {}
        });
        let mut this = Self {
            target,
            subject: None,
            gone: false,
            proposal: None,
            signals: None,
            versions: Vec::new(),
            reading: None,
            chat: None,
            connections: Vec::new(),
            chosen: None,
            goal,
            busy: false,
            _watch: watch,
        };
        this.load_ais(cx);
        this.load(cx);
        this
    }

    fn load_ais(&mut self, cx: &mut Context<Self>) {
        ask(Connections::default(), cx, |this: &mut Self, connections, cx| {
            this.connections = connections;
            cx.notify();
        });
    }

    /// Primeiro confere se o alvo existe: os outros pedidos só dariam erro se ele tiver sido excluído.
    fn load(&mut self, cx: &mut Context<Self>) {
        match self.target.clone() {
            Target::Skill { name } => {
                let reply = request(ReadSkill(name.clone()), cx);
                cx.spawn(async move |this, cx| {
                    let found = reply.await.is_ok();
                    let label = format!("/{name}");
                    let subject = found.then(|| Subject { label, provider: None, model: String::new() });
                    let _ = this.update(cx, |this, cx| this.found(subject, cx));
                })
                .detach();
            }
            Target::Agent { id } => ask(Agents, cx, move |this: &mut Self, agents, cx| {
                let subject = agents.into_iter().find(|a| a.id == id).map(|a| Subject {
                    label: a.name,
                    provider: Some(a.provider),
                    model: a.model,
                });
                this.found(subject, cx);
            }),
        }
    }

    fn found(&mut self, subject: Option<Subject>, cx: &mut Context<Self>) {
        self.gone = subject.is_none();
        self.subject = subject;
        cx.notify();
        if self.gone {
            return;
        }
        let target = self.target.clone();
        ask(GetProposal(target.clone()), cx, |this: &mut Self, proposal, cx| {
            this.show_proposal(proposal);
            cx.notify();
        });
        ask(RefineVersions(target.clone()), cx, |this: &mut Self, versions, cx| {
            this.versions = versions;
            cx.notify();
        });
        ask(RefineSignals(target.clone()), cx, |this: &mut Self, signals, cx| {
            this.signals = Some(signals);
            cx.notify();
        });
        ask(Chats, cx, move |this: &mut Self, chats, cx| {
            this.chat = chats.into_iter().find(|c| refines(c, &target)).map(|c| c.id);
            cx.notify();
        });
    }

    /// Faz um pedido que muda algo, um por vez; `then` só roda se deu certo.
    fn change<R: vesta_contract::Request>(
        &mut self,
        change: R,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Self, R::Reply, &mut Context<Self>) + 'static,
    ) {
        if std::mem::replace(&mut self.busy, true) {
            return;
        }
        cx.notify();
        let reply = request(change, cx);
        cx.spawn(async move |this, cx| {
            let reply = reply.await;
            let _ = this.update(cx, |this, cx| {
                this.busy = false;
                match reply {
                    Ok(reply) => then(this, reply, cx),
                    Err(error) => crate::bridge::notify(error.to_string(), cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn header(&self, label: &str, cx: &App) -> Div {
        let ink = cx.ink();
        let (name, back, route) = match self.target {
            Target::Skill { .. } => ("Refinar skill", "Ir para Skills", Route::Skills),
            Target::Agent { .. } => ("Refinar agent", "Ir para Agents", Route::Agents),
        };
        div()
            .flex()
            .flex_col()
            .gap_2()
            .pb_4()
            .border_b_1()
            .border_color(ink.border)
            .child(div().flex().items_center().justify_between().gap_3().child(chapter(6, name, cx)).child(
                button("refine-leave", back, false, cx).on_click(move |_, _, cx| nav::go(route.clone(), cx)),
            ))
            .child(
                div()
                    .w_full()
                    .text_size(rems(2.))
                    .font_family(MONO)
                    .font_weight(FontWeight::BOLD)
                    .text_color(ink.ink)
                    .child(label.to_owned()),
            )
            .child(
                div()
                    .w_full()
                    .text_color(ink.muted)
                    .child("Uma IA propõe uma versão melhor. Nada muda sem o seu sim."),
            )
    }
}

impl Render for RefineScreen {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let body = div().flex().flex_col().gap_4();
        let body = if self.gone {
            body.child(
                empty("Não existe mais", "O que você queria refinar foi excluído.", cx).child(
                    button("refine-gone", "Ir para o início", false, cx)
                        .on_click(|_, _, cx| nav::go(Route::Home, cx)),
                ),
            )
        } else if let Some(subject) = &self.subject {
            body.child(self.header(&subject.label, cx))
                .child(self.signals(cx))
                .when_some(self.proposal.as_ref(), |d, shown| d.child(self.proposal_panel(shown, cx)))
                .child(self.start_panel(subject, cx))
                .when(!self.versions.is_empty(), |d| d.child(self.versions_panel(cx)))
        } else {
            body.child(hud("Abrindo…"))
        };
        page("refine", body)
    }
}
