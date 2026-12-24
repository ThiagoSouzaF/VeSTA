//! Um lugar: como ele está, o que há nele e os agents instalados lá.

use gpui_kit::{assets::IconName, prelude::FluentBuilder, *};
use vesta_contract::{agents::describe_schedule, places::*};

use super::{PlacesScreen, list::failed};
use crate::{
    bridge::{notify, request, tell},
    format::{until, when},
    kit::{button, button_off, confirm, empty, hud, icon_button, panel, section, tag, warning},
    nav::{self, Route},
    theme::{ActiveInk, MONO},
};

impl PlacesScreen {
    pub(super) fn place(&self, place: &PlaceView, cx: &Context<Self>) -> Div {
        let install = if place.online {
            let place = place.clone();
            button("install-here", "Instalar agents aqui", true, cx)
                .on_click(cx.listener(move |this, _, _, cx| this.install(&place, cx)))
                .into_any_element()
        } else {
            button_off("Instalar agents aqui", cx).into_any_element()
        };
        let none = if place.target.is_some() {
            "Instale um para ele rodar pelo agendador da VPS, com o VeSTA e o seu PC desligados."
        } else {
            "Instale um para ele rodar pelo agendador do Windows, com o VeSTA fechado."
        };
        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(self.head(place, cx))
            .children(notices(place, cx))
            .child(about(place, cx))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(section("Agents instalados aqui", cx))
                    .child(install),
            )
            .when(place.agents.is_empty(), |d| d.child(empty("Nenhum agent aqui ainda", none, cx)))
            .children(place.agents.iter().map(|agent| self.agent(place, agent, cx)))
    }

    fn head(&self, place: &PlaceView, cx: &Context<Self>) -> Div {
        let ink = cx.ink();
        let refresh = if self.reading {
            button_off("Lendo…", cx).into_any_element()
        } else {
            let id = place.id.clone();
            button("refresh-place", "Ler agora", false, cx)
                .on_click(cx.listener(move |this, _, _, cx| this.reread(id.clone(), cx)))
                .into_any_element()
        };
        let forget = place.target.as_ref().map(|_| {
            let (id, name) = (place.id.clone(), place.name.clone());
            button("forget-place", "Esquecer este lugar", false, cx).on_click(move |_, window, cx| {
                let title = format!("Esquecer {name}?");
                let detail =
                    "Os agents instalados lá saem do agendador da VPS. As execuções já importadas ficam.";
                let id = id.clone();
                confirm(&title, detail, "Esquecer", window, cx, move |cx| forget(id, cx));
            })
        });
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_3()
            .child(
                div().text_xl().font_weight(FontWeight::BOLD).text_color(ink.ink).child(place.name.clone()),
            )
            .child(tag(if place.online { "no ar" } else { "fora do ar" }, !place.online, cx))
            .children(place.target.as_ref().map(|t| hud(&t.host).text_color(ink.muted)))
            .child(div().flex_1())
            .child(refresh)
            .children(forget)
    }

    fn reread(&mut self, id: String, cx: &mut Context<Self>) {
        self.reading = true;
        cx.notify();
        let done = request(RefreshPlace(id), cx);
        cx.spawn(async move |this, cx| {
            let done = done.await;
            let _ = this.update(cx, |this, cx| {
                this.reading = false;
                if let Err(error) = done {
                    notify(error.to_string(), cx);
                }
                this.load(cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn agent(&self, place: &PlaceView, view: &PlaceAgentView, cx: &Context<Self>) -> Div {
        let ink = cx.ink();
        let agent = &view.listed;
        let status = match (&agent.running, &agent.last) {
            (Some(run), _) => format!("rodando desde {}", when(run.at)),
            (None, None) => "ainda não rodou".into(),
            (None, Some(last)) if failed(view) => format!("falhou, {}", when(last.at)),
            (None, Some(last)) => format!("ok, {}", when(last.at)),
        };
        let words =
            agent.last.as_ref().and_then(|l| if failed(view) { l.error.clone() } else { l.summary.clone() });
        let next = view.next.map(|at| format!(" · próxima em {}", until(at))).unwrap_or_default();
        let runs = self.runs.as_ref().filter(|r| Some(r.read(cx).agent()) == view.agent.as_deref());
        panel(cx)
            .p_4()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .child(div().font_weight(FontWeight::BOLD).text_color(ink.ink).child(agent.name.clone()))
                    .child(hud(agent.provider.name()).text_color(ink.muted))
                    .child(tag(status, agent.running.is_some() || failed(view), cx))
                    .when(view.outdated, |d| d.child(tag("tem versão nova", false, cx))),
            )
            .child(div().text_sm().text_color(ink.muted).child(describe_schedule(&agent.schedule) + &next))
            .children(words.map(|text| div().w_full().line_clamp(3).child(text)))
            .children(view.agent.as_ref().map(|id| self.actions(place, view, id, cx)))
            .when(view.agent.is_none(), |d| {
                d.child(hud("Este agent não existe mais no VeSTA").text_color(ink.faint))
            })
            .children(runs.cloned())
    }

    fn actions(&self, place: &PlaceView, view: &PlaceAgentView, id: &str, cx: &Context<Self>) -> Div {
        let key = |what: &str| SharedString::from(format!("{what}-{id}"));
        let (agent, at) = (id.to_owned(), Some(place.id.clone()));
        let open =
            button(key("open"), "Ver o agent", false, cx).on_click(|_, _, cx| nav::go(Route::Agents, cx));
        let row = div().flex().flex_wrap().gap_2().child(open);
        if !place.online {
            return row;
        }
        let name = view.listed.name.clone();
        let update = view.outdated.then(|| {
            let (agent, place) = (agent.clone(), at.clone());
            button(key("update"), "Atualizar", true, cx).on_click(move |_, _, cx| {
                tell(UpdateInstall { agent: agent.clone(), place: place.clone() }, cx)
            })
        });
        let history = {
            let agent = agent.clone();
            button(key("runs"), "Execuções", false, cx)
                .on_click(cx.listener(move |this, _, _, cx| this.toggle_runs(&agent, cx)))
        };
        let row = row.children(update).child(history);
        if view.listed.running.is_some() {
            return row;
        }
        let run = {
            let (agent, place) = (agent.clone(), at.clone());
            button(key("run"), "Rodar agora", false, cx)
                .on_click(move |_, _, cx| tell(RunAtPlace { agent: agent.clone(), place: place.clone() }, cx))
        };
        let remove = button(key("remove"), "Remover", false, cx).on_click(move |_, window, cx| {
            let request = RemoveInstall { agent: agent.clone(), place: at.clone() };
            let detail = "Ele sai do agendador deste lugar. O agent continua no VeSTA.";
            confirm(&format!("Remover {name} daqui?"), detail, "Remover", window, cx, |cx| tell(request, cx));
        });
        row.child(run).child(remove)
    }
}

fn forget(id: String, cx: &mut App) {
    let left = request(ForgetPlace(id), cx);
    cx.spawn(async move |cx| {
        let text = match left.await {
            Ok(0) => return,
            Ok(n) => format!("{n} agents continuam no agendador de lá: a VPS não respondeu para tirá-los."),
            Err(error) => error.to_string(),
        };
        cx.update(|cx| notify(text, cx));
    })
    .detach();
}

/// O que precisa da atenção da pessoa neste lugar.
fn notices(place: &PlaceView, cx: &App) -> Vec<Div> {
    let mut notices = Vec::new();
    if !place.online {
        let read = place.read_at.map(|at| format!(" ({})", when(at))).unwrap_or_default();
        let why = place.error.trim_end_matches('.');
        notices.push(warning(format!("{why}. O que aparece abaixo é a última leitura{read}."), cx));
    } else if let (Some(target), Some(false)) = (&place.target, place.linger) {
        let user = target.host.split_once('@').map_or("$USER", |(user, _)| user);
        let text = format!(
            "A VPS para os agents quando você sai dela. Rode lá uma vez: sudo loginctl enable-linger {user}"
        );
        notices.push(warning(text, cx));
    }
    notices
}

/// O executor, as IAs e a pasta.
fn about(place: &PlaceView, cx: &App) -> Div {
    let ink = cx.ink();
    let block = |title: &str| {
        panel(cx).flex_1().min_w(px(240.)).p_4().flex().flex_col().gap_2().child(section(title, cx))
    };
    let state = match &place.runner {
        None => "Entra na pasta com o primeiro agent.",
        Some(_) if place.runner_outdated => "Este VeSTA tem um executor mais novo.",
        Some(_) => "Em dia com este VeSTA.",
    };
    let version = place.runner.as_ref().map_or("—".into(), |r| r.version.clone());
    let update = (place.runner_outdated && place.online).then(|| {
        let id = place.id.clone();
        div().flex().child(
            button("update-runner", "Atualizar o executor", true, cx)
                .on_click(move |_, _, cx| tell(UpdateRunner(id.clone()), cx)),
        )
    });
    let runner = block("Executor")
        .child(div().text_lg().font_family(MONO).text_color(ink.ink).child(version))
        .child(div().w_full().text_sm().text_color(ink.muted).child(state))
        .children(update);
    let ais = block("IAs neste lugar").children(place.ais.iter().map(|ai| {
        let note = match (ai.note.as_str(), ai.installed) {
            ("", true) => "pronta",
            ("", false) => "não instalada",
            (note, _) => note,
        };
        div()
            .flex()
            .gap_2()
            .text_color(if ai.installed { ink.text } else { ink.faint })
            .child(div().w(px(84.)).flex_none().child(ai.provider.name()))
            .child(div().flex_1().min_w_0().text_sm().child(note.to_owned()))
    }));
    let commands = place.commands.iter().enumerate().map(|(i, command)| {
        let text = command.clone();
        div()
            .flex()
            .items_center()
            .gap_1()
            .child(div().flex_1().min_w_0().truncate().font_family(MONO).text_sm().child(command.clone()))
            .child(
                icon_button(("copy-command", i), IconName::Copy, "Copiar o comando", cx)
                    .on_click(move |_, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(text.clone()))),
            )
    });
    let folder = panel(cx)
        .w_full()
        .p_4()
        .flex()
        .flex_col()
        .child(section("Para mexer sem o VeSTA", cx))
        .child(div().mt_2().font_family(MONO).text_sm().text_color(ink.muted).child(place.home.clone()))
        .children(commands);
    div().flex().flex_wrap().gap_3().child(runner).child(ais).child(folder)
}
