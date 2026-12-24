//! As peças pequenas que as telas repetem.

use gpui_kit::{
    TestSupportExt,
    assets::IconName,
    component::{
        Icon,
        button::{Button, ButtonVariants},
        menu::{DropdownMenu, PopupMenuItem},
    },
    prelude::FluentBuilder,
    *,
};
use vesta_contract::ai::{Connection, Provider};

use crate::{
    paint,
    theme::{ActiveInk, BODY, MONO},
};

/// Um elemento clicável com nome acessível: o mesmo que o teste encontra pela tela.
pub type Pressable = base::ObservedElement<Stateful<Div>>;

/// Etiqueta de painel: monoespaçada e em maiúsculas.
pub fn hud(text: impl AsRef<str>) -> Div {
    div().font_family(MONO).text_size(rems(0.72)).child(text.as_ref().to_uppercase())
}

pub fn icon(name: IconName) -> Icon {
    Icon::new(name).size(px(16.))
}

/// "CH_02 // USO": o cabeçalho de capítulo de uma tela.
pub fn chapter(number: u8, title: &str, cx: &App) -> Div {
    let ink = cx.ink();
    div().flex().child(
        div()
            .relative()
            .px_2()
            .py(px(2.))
            .text_color(ink.paper)
            .child(paint::cut(ink.ink, None))
            .child(hud(format!("CH_{number:02} // {title}")).font_weight(FontWeight::BOLD)),
    )
}

/// O topo de uma tela: capítulo, título grande e uma frase.
pub fn heading(number: u8, name: &str, title: &'static str, text: &'static str, cx: &App) -> Div {
    let ink = cx.ink();
    div()
        .flex()
        .flex_col()
        .gap_2()
        .pb_4()
        .mb_5()
        .border_b_1()
        .border_color(ink.border)
        .child(chapter(number, name, cx))
        .child(
            div()
                .text_size(rems(2.4))
                .line_height(relative(1.1))
                .font_weight(FontWeight::BOLD)
                .text_color(ink.ink)
                .child(title),
        )
        .child(div().text_color(ink.muted).child(text))
}

/// Uma tela que rola, com o conteúdo numa coluna legível.
pub fn page(id: &'static str, content: impl IntoElement) -> impl IntoElement {
    div()
        .id(id)
        .size_full()
        .overflow_y_scroll()
        .child(div().w_full().max_w(px(1080.)).mx_auto().px_8().py_8().child(content))
}

/// A sombra dura do mangá: um bloco deslocado, sem desfoque.
pub fn hard_shadow(color: Hsla, by: f32) -> Vec<BoxShadow> {
    vec![BoxShadow {
        color,
        offset: point(px(by), px(by)),
        blur_radius: px(0.),
        spread_radius: px(0.),
        inset: false,
    }]
}

pub fn panel(cx: &App) -> Div {
    let ink = cx.ink();
    div().relative().bg(ink.panel).border_1().border_color(ink.border)
}

/// O começo de tudo que dá para clicar: papel de botão, nome para o leitor de tela e a mãozinha.
pub fn pressable(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Pressable {
    div().id(id).role(Role::Button).aria_label(label.into()).test_support().cursor_pointer()
}

/// Um botão de tinta. `solid`: a ação principal, invertida.
pub fn button(id: impl Into<ElementId>, label: impl Into<SharedString>, solid: bool, cx: &App) -> Pressable {
    let ink = cx.ink();
    let (fill, text, stroke) =
        if solid { (ink.ink, ink.paper, None) } else { (ink.panel, ink.text, Some(ink.line)) };
    let label = label.into();
    div()
        .id(id)
        .role(Role::Button)
        .aria_label(label.clone())
        .test_support()
        .relative()
        .flex()
        .items_center()
        .gap_2()
        .px_3()
        .h(px(32.))
        .cursor_pointer()
        .text_color(text)
        .font_weight(FontWeight::MEDIUM)
        .hover(|s| s.opacity(0.85))
        .child(paint::cut(fill, stroke))
        .child(div().relative().child(label))
}

/// Um botão só com ícone. O nome vai para o leitor de tela e para a dica.
pub fn icon_button(id: impl Into<ElementId>, name: IconName, label: &'static str, cx: &App) -> Pressable {
    let ink = cx.ink();
    div()
        .id(id)
        .role(Role::Button)
        .aria_label(label)
        .test_support()
        .flex()
        .items_center()
        .justify_center()
        .size(px(30.))
        .text_color(ink.muted)
        .cursor_pointer()
        .hover(|s| s.bg(ink.hover).text_color(ink.ink))
        .tooltip(move |window, cx| component::tooltip::Tooltip::new(label).build(window, cx))
        .child(icon(name))
}

/// Escolhas lado a lado; a atual aparece invertida.
pub fn segmented<T: Copy + PartialEq + 'static>(
    id: &'static str,
    options: &[(T, &'static str)],
    current: T,
    cx: &App,
    on: impl Fn(T, &mut Window, &mut App) + Clone + 'static,
) -> Div {
    let ink = cx.ink();
    let options = options.iter().enumerate().map(|(i, &(value, label))| {
        let on = on.clone();
        let active = value == current;
        div()
            .id((id, i))
            .role(Role::Button)
            .aria_label(label)
            .test_support()
            .relative()
            .px_3()
            .py(px(5.))
            .cursor_pointer()
            .text_color(if active { ink.paper } else { ink.muted })
            .when(active, |d| d.child(paint::cut(ink.ink, None)))
            .when(!active, |d| d.hover(|s| s.text_color(ink.ink)))
            .child(hud(label).relative())
            .on_click(move |_, window, cx| on(value, window, cx))
    });
    let options: Vec<_> = options.collect();
    div().flex().p(px(2.)).border_1().border_color(ink.line).bg(ink.panel).children(options)
}

/// Uma linha de aviso com a borda hachurada.
pub fn warning(text: impl Into<SharedString>, cx: &App) -> Div {
    let ink = cx.ink();
    div()
        .flex()
        .bg(ink.panel)
        .border_1()
        .border_color(ink.ink)
        .child(paint::hatch(ink.ink).w(px(8.)).flex_none())
        .child(
            div().flex_1().min_w_0().px_3().py_2().font_family(BODY).text_color(ink.text).child(text.into()),
        )
}

/// A Vesta num quadro com sombra dura.
pub fn portrait(state: &str, height: f32, cx: &App) -> Div {
    let ink = cx.ink();
    div()
        .flex_none()
        .h(px(height))
        .w(px(height * 0.888))
        .p(px(3.))
        .bg(ink.paper)
        .border_1()
        .border_color(ink.ink)
        .shadow(hard_shadow(ink.line, 5.))
        .child(
            img(SharedString::from(format!("mascot/state-{state}.webp")))
                .size_full()
                .object_fit(ObjectFit::Cover),
        )
}

/// Uma tela de altura fixa: o topo parado e o corpo com o que sobra, para listas que rolam sozinhas.
pub fn column(header: impl IntoElement, body: impl IntoElement) -> Div {
    div()
        .size_full()
        .flex()
        .flex_col()
        .max_w(px(1080.))
        .mx_auto()
        .px_8()
        .pt_8()
        .pb_5()
        .child(header)
        .child(div().flex_1().min_h_0().child(body))
}

/// "// ÚLTIMOS DIAS": o título de um bloco dentro da tela.
pub fn section(title: &str, cx: &App) -> Div {
    hud(format!("// {title}")).text_color(cx.ink().muted).font_weight(FontWeight::BOLD)
}

/// Uma marca pequena. `solid`: o que pede atenção, em tinta cheia.
pub fn tag(text: impl AsRef<str>, solid: bool, cx: &App) -> Div {
    let ink = cx.ink();
    hud(text)
        .flex_none()
        .px_1()
        .border_1()
        .border_color(if solid { ink.ink } else { ink.line })
        .when(solid, |d| d.bg(ink.ink).text_color(ink.paper))
        .when(!solid, |d| d.text_color(ink.muted))
}

/// Um controle com o nome em cima.
pub fn field(label: &str, control: impl IntoElement, cx: &App) -> Div {
    div().flex().flex_col().gap_1().child(hud(label).text_color(cx.ink().muted)).child(control)
}

/// Quando não há o que mostrar: um quadro tracejado que diz o próximo passo.
pub fn empty(title: &'static str, text: &'static str, cx: &App) -> Div {
    let ink = cx.ink();
    div()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap_2()
        .p_6()
        .border_1()
        .border_dashed()
        .border_color(ink.line)
        .text_color(ink.muted)
        .child(div().font_weight(FontWeight::BOLD).text_color(ink.ink).child(title))
        .child(div().max_w(px(440.)).text_center().child(text))
}

/// Um botão que agora não faz nada.
pub fn button_off(label: impl Into<SharedString>, cx: &App) -> Div {
    let ink = cx.ink();
    div()
        .relative()
        .flex()
        .flex_none()
        .items_center()
        .px_3()
        .h(px(32.))
        .opacity(0.4)
        .child(paint::cut(ink.panel, Some(ink.line)))
        .child(div().relative().child(label.into()))
}

/// Uma escolha numa lista suspensa. O botão mostra a opção atual.
pub fn picker<T: Clone + PartialEq + 'static>(
    id: impl Into<ElementId>,
    options: Vec<(T, SharedString)>,
    current: &T,
    cx: &App,
    on: impl Fn(T, &mut Window, &mut App) + Clone + 'static,
) -> Div {
    let current = current.clone();
    let label = options.iter().find(|o| o.0 == current).map(|o| o.1.clone()).unwrap_or_default();
    let button = Button::new(id).ghost().label(label).dropdown_caret(true).compact();
    let ink = cx.ink();
    div().flex_none().border_1().border_color(ink.line).bg(ink.panel).child(button.dropdown_menu(
        move |menu, _, _| {
            options.iter().fold(menu.scrollable(true).max_h(px(360.)), |menu, (value, name)| {
                let (on, value, checked) = (on.clone(), value.clone(), *value == current);
                menu.item(
                    PopupMenuItem::new(name.clone())
                        .checked(checked)
                        .on_click(move |_, window, cx| on(value.clone(), window, cx)),
                )
            })
        },
    ))
}

/// Pergunta antes de apagar ou trocar algo. Só faz se a pessoa escolher `yes`.
pub fn confirm(
    title: &str,
    detail: &str,
    yes: &'static str,
    window: &mut Window,
    cx: &mut App,
    then: impl FnOnce(&mut App) + 'static,
) {
    let answer = window.prompt(PromptLevel::Warning, title, Some(detail), &[yes, "Cancelar"], cx);
    cx.spawn(async move |cx| {
        if answer.await == Ok(0) {
            cx.update(then);
        }
    })
    .detach();
}

/// As IAs instaladas, para escolher quem faz um trabalho.
pub fn installed_ais(connections: &[Connection]) -> Vec<(Provider, SharedString)> {
    connections.iter().filter(|c| c.exe.is_some()).map(|c| (c.provider, c.provider.name().into())).collect()
}

/// Os modelos de uma IA; o primeiro, vazio, é o padrão dela.
pub fn models_of(connections: &[Connection], provider: Provider) -> Vec<(String, SharedString)> {
    let models = connections.iter().filter(|c| c.provider == provider).flat_map(|c| c.models.clone());
    std::iter::once((String::new(), "Modelo padrão".into()))
        .chain(models.map(|m| (m.clone(), m.into())))
        .collect()
}
