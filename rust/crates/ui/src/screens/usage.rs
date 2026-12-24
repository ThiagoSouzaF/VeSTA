use gpui_kit::*;
use vesta_contract::{
    Event,
    ai::Provider,
    event::Domain,
    usage::{DayTotals, GetUsage, RefreshLimits, Usage, Window as Limit},
};

use crate::{
    bridge::{ask, listen, request},
    format::{count, until},
    kit::{heading, hud, page, panel},
    theme::{ActiveInk, MONO},
};

const DAYS: usize = 7;

pub struct UsageScreen {
    usage: Option<Usage>,
}

impl UsageScreen {
    pub fn new(cx: &mut Context<Self>) -> Self {
        listen(cx, |this, event, cx| {
            if matches!(event, Event::Changed(Domain::Usage)) {
                this.load(cx);
            }
        });
        let mut this = Self { usage: None };
        this.load(cx);
        // Sem resposta do Codex, vale a última leitura, já na tela.
        cx.background_spawn(request(RefreshLimits, cx)).detach();
        this
    }

    fn load(&mut self, cx: &mut Context<Self>) {
        ask(GetUsage, cx, |this, usage, cx| {
            this.usage = Some(usage);
            cx.notify();
        });
    }
}

fn section(title: &str, cx: &App) -> Div {
    hud(format!("// {title}")).mt_6().mb_3().text_color(cx.ink().muted).font_weight(FontWeight::BOLD)
}

/// Uma janela do plano: quanto já foi, em tinta.
fn limit(provider: Provider, window: &Limit, cx: &App) -> Div {
    let ink = cx.ink();
    let used = window.utilization.unwrap_or(0.).clamp(0., 1.) as f32;
    let reset = window.resets_at.map(|at| format!("renova em {}", until(at))).unwrap_or_default();
    panel(cx)
        .w(px(320.))
        .p_4()
        .child(
            div()
                .flex()
                .justify_between()
                .child(div().font_weight(FontWeight::BOLD).text_color(ink.ink).child(provider.name()))
                .child(div().font_family(MONO).child(format!("{:.0}%", used * 100.))),
        )
        .child(div().text_sm().text_color(ink.muted).child(window.label.clone()))
        .child(
            div()
                .my_2()
                .h(px(10.))
                .border_1()
                .border_color(ink.line)
                .child(div().h_full().w(relative(used)).bg(ink.ink)),
        )
        .child(hud(reset).text_color(ink.faint))
}

fn day(date: &str, provider: Provider, totals: &DayTotals, cx: &App) -> Div {
    let ink = cx.ink();
    let cell = |text: String| div().w(px(110.)).text_right().font_family(MONO).text_sm().child(text);
    let tokens = &totals.tokens;
    let cost = if tokens.cost_usd > 0. { format!("US$ {:.2}", tokens.cost_usd) } else { "—".into() };
    div()
        .flex()
        .px_4()
        .py_2()
        .border_b_1()
        .border_color(ink.border)
        .child(div().w(px(110.)).font_family(MONO).text_sm().text_color(ink.muted).child(date.to_owned()))
        .child(div().flex_1().text_color(ink.ink).child(provider.name()))
        .child(cell(totals.turns.to_string()))
        .child(cell(count(tokens.input_tokens)))
        .child(cell(count(tokens.cache_tokens)))
        .child(cell(count(tokens.output_tokens)))
        .child(cell(cost))
}

fn table_head(cx: &App) -> Div {
    let ink = cx.ink();
    let cell = |text| hud(text).w(px(110.)).text_right();
    div()
        .flex()
        .px_4()
        .py_2()
        .bg(ink.surface)
        .text_color(ink.muted)
        .child(hud("Dia").w(px(110.)))
        .child(hud("IA").flex_1())
        .children(["Respostas", "Entrada", "Cache", "Saída", "Custo"].map(cell))
}

impl Render for UsageScreen {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ink = cx.ink();
        let Some(usage) = &self.usage else { return div().into_any_element() };
        let limits: Vec<_> = usage
            .rate_limit
            .iter()
            .flat_map(|(provider, limits)| limits.windows.iter().map(|w| limit(*provider, w, cx)))
            .collect();
        let days: Vec<_> = usage
            .daily
            .iter()
            .rev()
            .take(DAYS)
            .flat_map(|(date, providers)| providers.iter().map(|(p, t)| day(date, *p, t, cx)))
            .collect();
        let empty = |text: &'static str| div().text_color(ink.muted).child(text);
        page(
            "usage",
            div()
                .child(heading(
                    3,
                    "Uso",
                    "Quanto cada IA gastou.",
                    "Só o que passou pelo VeSTA neste computador.",
                    cx,
                ))
                .child(section("Limites do plano", cx).mt_0())
                .child(if limits.is_empty() {
                    empty("As IAs informam os limites depois da primeira resposta.")
                } else {
                    div().flex().flex_wrap().gap_4().children(limits)
                })
                .child(section("Últimos dias", cx))
                .child(if days.is_empty() {
                    empty("Nada por aqui ainda.")
                } else {
                    panel(cx).child(table_head(cx)).children(days)
                }),
        )
        .into_any_element()
    }
}
