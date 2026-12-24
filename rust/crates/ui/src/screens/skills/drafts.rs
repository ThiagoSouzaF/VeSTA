//! Os rascunhos: o que foi trazido e ainda espera a pessoa. A lista à esquerda, a revisão à direita.

use gpui_kit::{
    TestSupportExt,
    assets::IconName,
    component::input::{InputEvent, InputState, TextareaState},
    prelude::FluentBuilder,
    *,
};
use vesta_contract::{
    Event,
    ai::{Connection, Connections, Provider},
    event::Domain,
    skills::{Draft, DraftDetail, DraftStatus, ReadDraft, Skills, UpdateDraft},
};

use super::Goto;
use crate::{
    bridge::{ask, listen},
    kit::{button, empty, hud, icon, panel},
    theme::{ActiveInk, MONO},
};

pub struct Drafts {
    pub drafts: Option<Vec<Draft>>,
    selected: Option<String>,
    pub detail: Option<DraftDetail>,
    /// O texto sendo mudado à mão.
    pub editor: Option<Entity<TextareaState>>,
    pub rename: Entity<InputState>,
    /// O campo de nome é reescrito no próximo desenho, onde há janela.
    stale: bool,
    pub connections: Vec<Connection>,
    pub redo: Provider,
    _watch: Subscription,
}

impl EventEmitter<Goto> for Drafts {}

impl Drafts {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let rename = cx.new(|cx| InputState::new(window, cx));
        let watch = cx.subscribe(&rename, |this: &mut Self, input, event: &InputEvent, cx| {
            if !matches!(event, InputEvent::PressEnter { .. } | InputEvent::Blur) {
                return;
            }
            let name = input.read(cx).value().trim().to_owned();
            if let Some(draft) = this.current()
                && draft.name != name
                && !name.is_empty()
            {
                let change = UpdateDraft { id: draft.id.clone(), name: Some(name), ..Default::default() };
                ask(change, cx, |this, _, cx| this.load(cx));
            }
        });
        listen(cx, |this: &mut Self, event, cx| {
            if matches!(event, Event::Changed(Domain::Skills)) {
                this.load(cx);
            }
        });
        ask(Connections::default(), cx, |this: &mut Self, connections, cx| {
            if let Some(first) = connections.iter().find(|c| c.exe.is_some()) {
                this.redo = first.provider;
            }
            this.connections = connections;
            cx.notify();
        });
        let mut this = Self {
            drafts: None,
            selected: None,
            detail: None,
            editor: None,
            rename,
            stale: false,
            connections: Vec::new(),
            redo: Provider::default(),
            _watch: watch,
        };
        this.load(cx);
        this
    }

    pub fn current(&self) -> Option<&Draft> {
        let drafts = self.drafts.as_ref()?;
        drafts.iter().find(|d| Some(&d.id) == self.selected.as_ref()).or_else(|| drafts.first())
    }

    pub fn load(&mut self, cx: &mut Context<Self>) {
        ask(Skills, cx, |this: &mut Self, overview, cx| {
            this.drafts = Some(overview.drafts);
            this.selected = this.current().map(|d| d.id.clone());
            this.read(cx);
            cx.notify();
        });
    }

    fn read(&mut self, cx: &mut Context<Self>) {
        let Some(draft) = self.current().filter(|d| d.status == DraftStatus::Ready) else {
            (self.detail, self.editor) = (None, None);
            return;
        };
        ask(ReadDraft(draft.id.clone()), cx, |this: &mut Self, detail, cx| {
            if this.selected.as_ref() == Some(&detail.draft.id) {
                this.stale |= this
                    .detail
                    .as_ref()
                    .is_none_or(|old| old.draft.name != detail.draft.name || old.draft.id != detail.draft.id);
                this.detail = Some(detail);
                cx.notify();
            }
        });
    }

    fn select(&mut self, id: String, cx: &mut Context<Self>) {
        (self.selected, self.detail, self.editor) = (Some(id), None, None);
        self.read(cx);
        cx.notify();
    }

    fn row(&self, draft: &Draft, cx: &Context<Self>) -> impl IntoElement {
        let ink = cx.ink();
        let active = self.current().is_some_and(|c| c.id == draft.id);
        let (mark, status) = match draft.status {
            DraftStatus::Waiting => (IconName::LoaderCircle, "na fila"),
            DraftStatus::Running => (IconName::LoaderCircle, "adaptando"),
            DraftStatus::Ready => (IconName::Check, "pronta"),
            DraftStatus::Error => (IconName::TriangleAlert, "falhou"),
        };
        let id = draft.id.clone();
        div()
            .id(SharedString::from(format!("draft-{}", draft.id)))
            .role(Role::Button)
            .aria_label(format!("Rascunho {}", draft.name))
            .test_support()
            .flex()
            .items_center()
            .gap_2()
            .h(px(52.))
            .w_full()
            .px_3()
            .cursor_pointer()
            .border_b_1()
            .border_l_4()
            .border_color(ink.border)
            .when(active, |d| d.bg(ink.hover).border_color(ink.ink))
            .hover(|s| s.bg(ink.hover))
            .child(icon(mark).text_color(ink.ink))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .truncate()
                            .font_family(MONO)
                            .font_weight(FontWeight::BOLD)
                            .text_color(ink.ink)
                            .child(draft.name.clone()),
                    )
                    .child(hud(status).text_color(ink.faint)),
            )
            .on_click(cx.listener(move |this, _, _, cx| this.select(id.clone(), cx)))
    }
}

impl Render for Drafts {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if std::mem::take(&mut self.stale) {
            let name = self.detail.as_ref().map(|d| d.draft.name.clone()).unwrap_or_default();
            self.rename.update(cx, |input, cx| input.set_value(name, window, cx));
        }
        let Some(drafts) = &self.drafts else { return hud("Abrindo os rascunhos…").into_any_element() };
        if drafts.is_empty() {
            return empty(
                "Nada esperando revisão",
                "O que você trouxer fica aqui até salvar. Os rascunhos somem se o VeSTA fechar.",
                cx,
            )
            .size_full()
            .child(
                button("add-from-drafts", "Adicionar uma skill", true, cx)
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(Goto::Add))),
            )
            .into_any_element();
        }
        let count = drafts.len();
        let list = uniform_list(
            "drafts",
            count,
            cx.processor(|this, range: std::ops::Range<usize>, _, cx| {
                let drafts = this.drafts.as_deref().unwrap_or_default();
                drafts[range].iter().map(|d| this.row(d, cx).into_any_element()).collect::<Vec<_>>()
            }),
        );
        div()
            .size_full()
            .flex()
            .gap_3()
            .child(panel(cx).w(px(230.)).flex_none().h_full().child(list.size_full()))
            .child(div().flex_1().min_w_0().h_full().child(self.review(cx)))
            .into_any_element()
    }
}
