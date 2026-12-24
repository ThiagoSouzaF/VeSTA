//! Aparência, processos em segundo plano, memória e onde ficam os dados.

use gpui_kit::{component::switch::Switch, *};
use serde_json::Value;
use vesta_contract::{
    Event,
    event::Domain,
    settings::{GetSettings, SaveSettings, Settings, Theme},
};

use super::{row, section};
use crate::{
    bridge::{ask, listen, tell},
    kit::{button, segmented},
    update,
    zoom::{self, Zoom},
};

const SCALES: [(i32, &str); 6] =
    [(8, "80%"), (9, "90%"), (10, "100%"), (12, "120%"), (14, "140%"), (16, "160%")];
const MINUTES: [(u32, &str); 5] = [(30, "30 min"), (60, "1 h"), (120, "2 h"), (240, "4 h"), (720, "12 h")];
const CHATS: [(u32, &str); 5] = [(1, "1"), (2, "2"), (3, "3"), (5, "5"), (10, "10")];

/// Preferências de outros serviços, guardadas pelo nome: (chave, valor sem escolha, título, texto).
const FLAGS: [(&str, bool, &str, &str); 3] = [
    (
        "capture",
        true,
        "Aprender com as conversas",
        "Seus pedidos e um trecho das respostas ficam guardados até a consolidação, que você controla na tela Memória.",
    ),
    (
        "memoryTools",
        true,
        "As IAs podem consultar e gravar na memória",
        "Só nas conversas abertas pelo VeSTA. Nada muda na configuração de cada IA.",
    ),
    (
        "chatSettings",
        true,
        "As conversas podem mudar as preferências",
        "Peça “mude o tema para Papel” e a IA ajusta. Google Drive, restauração e celular continuam só aqui.",
    ),
];

pub struct General {
    settings: Option<Settings>,
}

impl General {
    pub fn new(cx: &mut Context<Self>) -> Self {
        listen(cx, |this, event, cx| {
            if matches!(event, Event::Changed(Domain::Settings)) {
                this.load(cx);
            }
        });
        cx.observe_global::<Zoom>(|_, cx| cx.notify()).detach();
        let mut this = Self { settings: None };
        this.load(cx);
        this
    }

    fn load(&mut self, cx: &mut Context<Self>) {
        ask(GetSettings, cx, |this, settings, cx| {
            this.settings = Some(settings);
            cx.notify();
        });
    }
}

/// Um controle que grava as preferências com uma mudança.
fn saves<T>(
    settings: &Settings,
    change: impl Fn(&mut Settings, T) + Clone + 'static,
) -> impl Fn(T, &mut Window, &mut App) + Clone + 'static {
    let settings = settings.clone();
    move |value, _, cx| {
        let mut settings = settings.clone();
        change(&mut settings, value);
        tell(SaveSettings(settings), cx);
    }
}

fn toggle(id: &'static str, on: bool, save: impl Fn(bool, &mut Window, &mut App) + 'static) -> Switch {
    Switch::new(id).checked(on).on_click(move |on, window, cx| save(*on, window, cx))
}

impl Render for General {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(s) = &self.settings else { return div() };
        let scale = (s.font_scale * 10.).round() as i32;
        let themes = [(Theme::Ink, "Tinta"), (Theme::Paper, "Papel")];
        let (look, looks) = section("Aparência", cx);
        let looks = looks
            .child(row(
                "Tema",
                "Tinta branca no papel preto, ou o contrário.",
                segmented("theme", &themes, s.theme, cx, saves(s, |s, theme| s.theme = theme)),
                cx,
            ))
            .child(row(
                "Tamanho do texto",
                "Vale para o app inteiro, junto com o das conversas.",
                segmented("scale", &SCALES, scale, cx, saves(s, |s, n| s.font_scale = n as f32 / 10.)),
                cx,
            ))
            .child(row(
                "Texto das conversas",
                "Também com Ctrl + e Ctrl −, ou Ctrl com a roda do mouse.",
                zoom::control(cx),
                cx,
            ))
            .child(row(
                "Chuva de caracteres",
                "Caracteres descem devagar atrás das telas.",
                toggle("rain", s.rains(), saves(s, |s, on| s.set_rain(on))),
                cx,
            ))
            .child(row(
                "Vesta",
                "A mascote acompanha o trabalho das IAs.",
                toggle("mascot", s.mascot, saves(s, |s, on| s.mascot = on)),
                cx,
            ));
        let (follow, follows) = section("Processos em segundo plano", cx);
        let follows = follows
            .child(row(
                "Acompanhar por até",
                "Quando o Claude deixa um comando rodando, o VeSTA espera e mostra o retorno dele.",
                segmented("minutes", &MINUTES, s.follow_minutes, cx, saves(s, |s, n| s.follow_minutes = n)),
                cx,
            ))
            .child(row(
                "Conversas acompanhadas ao mesmo tempo",
                "Cada uma mantém um processo do Claude aberto.",
                segmented("max-chats", &CHATS, s.follow_max, cx, saves(s, |s, n| s.follow_max = n)),
                cx,
            ));
        let (memory, memories) = section("Memória", cx);
        let memories = memories
            .child(row(
                "Usar memória compartilhada",
                "Consulta a memória e as suas preferências antes de cada resposta.",
                toggle("memory", s.memory_enabled, saves(s, |s, on| s.memory_enabled = on)),
                cx,
            ))
            .children(FLAGS.map(|(key, default, title, text)| {
                let on = s.extra.get(key).and_then(Value::as_bool).unwrap_or(default);
                let save = saves(s, move |s, on: bool| {
                    s.extra.insert(key.into(), on.into());
                });
                row(title, text, toggle(key, on, save), cx)
            }));
        let (about, abouts) = section("VeSTA", cx);
        let auto = s.extra.get(update::FLAG) != Some(&Value::Bool(false));
        let auto = toggle(
            update::FLAG,
            auto,
            saves(s, |s, on: bool| {
                s.extra.insert(update::FLAG.into(), on.into());
            }),
        );
        let check = button("check-update", "Procurar agora", false, cx)
            .on_click(|_, window, cx| update::check(false, window, cx));
        let abouts = abouts
            .child(row(
                "Procurar versões novas ao abrir",
                "O VeSTA avisa e só baixa se você quiser.",
                auto,
                cx,
            ))
            .child(row("Atualizações", "Lidas do GitHub com a sua conta.", check, cx));
        div()
            .child(look)
            .child(looks)
            .child(follow)
            .child(follows)
            .child(memory)
            .child(memories)
            .child(about)
            .child(abouts)
    }
}
