//! O tamanho do texto das conversas: Ctrl + e Ctrl −, Ctrl com a roda do mouse, ou os botões. O resto do app não muda.

use std::time::{Duration, Instant};

use gpui_kit::{assets::IconName, *};
use vesta_contract::settings::{GetSettings, SaveSettings, Settings};

use crate::{
    bridge::{request, tell},
    kit::{hud, icon_button, pressable},
    theme::ActiveInk,
};

const STEP: f32 = 0.1;
/// Espera a pessoa parar de mexer antes de gravar.
const PAUSE: Duration = Duration::from_millis(400);
/// Um giro da roda manda muitos eventos: um passo a cada tanto.
const WHEEL: Duration = Duration::from_millis(80);

gpui_kit::actions!(zoom, [Bigger, Smaller, Normal]);

pub struct Zoom {
    scale: f32,
    /// Uma mudança que ainda não foi gravada.
    saving: Option<Task<()>>,
    wheel: Option<Instant>,
}
impl Global for Zoom {}

impl Default for Zoom {
    fn default() -> Self {
        Self { scale: 1., saving: None, wheel: None }
    }
}

pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("ctrl-=", Bigger, None),
        KeyBinding::new("ctrl-+", Bigger, None),
        KeyBinding::new("ctrl-shift-=", Bigger, None),
        KeyBinding::new("ctrl-shift-+", Bigger, None),
        KeyBinding::new("ctrl--", Smaller, None),
        KeyBinding::new("ctrl-0", Normal, None),
    ]);
    cx.on_action(|_: &Bigger, cx| step(1., cx));
    cx.on_action(|_: &Smaller, cx| step(-1., cx));
    cx.on_action(|_: &Normal, cx| change(1., cx));
}

/// O tamanho gravado, que chega com as preferências.
pub fn apply(settings: &Settings, cx: &mut App) {
    let zoom = cx.default_global::<Zoom>();
    if zoom.saving.is_none() && zoom.scale != settings.chat_scale {
        cx.global_mut::<Zoom>().scale = settings.chat_scale;
    }
}

fn scale(cx: &App) -> f32 {
    cx.try_global::<Zoom>().map_or(1., |zoom| zoom.scale)
}

fn step(by: f32, cx: &mut App) {
    change(scale(cx) + by * STEP, cx);
}

fn change(to: f32, cx: &mut App) {
    let to = Settings::tidy_chat_scale(to);
    if to == scale(cx) {
        return;
    }
    let saving = cx.spawn(async move |cx| {
        cx.background_executor().timer(PAUSE).await;
        let settings = cx.update(|cx| request(GetSettings, cx)).await;
        cx.update(|cx| {
            if let Ok(settings) = settings {
                tell(SaveSettings(Settings { chat_scale: to, ..settings }), cx);
            }
            cx.global_mut::<Zoom>().saving = None;
        });
    });
    let zoom = cx.global_mut::<Zoom>();
    (zoom.scale, zoom.saving) = (to, Some(saving));
}

/// Diminuir, o tamanho atual (clicar volta a 100%) e aumentar.
pub fn control(cx: &App) -> Div {
    div()
        .flex()
        .items_center()
        .child(
            icon_button("zoom-out", IconName::AArrowDown, "Diminuir o texto (Ctrl −)", cx)
                .on_click(|_, _, cx| step(-1., cx)),
        )
        .child(
            pressable("zoom-reset", "Voltar o texto a 100%")
                .w(px(38.))
                .text_center()
                .text_color(cx.ink().muted)
                .child(hud(format!("{:.0}%", scale(cx) * 100.)))
                .on_click(|_, _, cx| change(1., cx)),
        )
        .child(
            icon_button("zoom-in", IconName::AArrowUp, "Aumentar o texto (Ctrl +)", cx)
                .on_click(|_, _, cx| step(1., cx)),
        )
}

/// Ctrl com a roda, em cima do elemento `relative` que recebe isto. Vem antes da rolagem da conversa.
pub fn wheel() -> impl IntoElement {
    canvas(
        |_, _, _| (),
        |bounds, _, window, _| {
            window.on_mouse_event(move |event: &ScrollEvent, phase, _, cx| {
                if phase != DispatchPhase::Capture
                    || !event.modifiers.control
                    || !bounds.contains(&event.position)
                {
                    return;
                }
                cx.stop_propagation();
                let zoom = cx.default_global::<Zoom>();
                let by = f32::from(event.delta.pixel_delta(px(16.)).y);
                if by != 0. && zoom.wheel.is_none_or(|last| last.elapsed() > WHEEL) {
                    zoom.wheel = Some(Instant::now());
                    step(by.signum(), cx);
                }
            })
        },
    )
    .absolute()
    .inset_0()
}

/// Um trecho da conversa no tamanho escolhido. Dentro dele, tudo que é medido em `rem` acompanha.
pub fn zoomed(child: impl IntoElement, cx: &App) -> Zoomed {
    Zoomed { scale: scale(cx), child: div().w_full().text_size(rems(1.)).child(child).into_any_element() }
}

pub struct Zoomed {
    scale: f32,
    child: AnyElement,
}

impl Zoomed {
    fn within<R>(&mut self, window: &mut Window, run: impl FnOnce(&mut AnyElement, &mut Window) -> R) -> R {
        let rem = window.rem_size() * self.scale;
        window.with_rem_size(Some(rem), |window| run(&mut self.child, window))
    }
}

impl Element for Zoomed {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }
    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }
    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        (self.within(window, |child, window| child.request_layout(window, cx)), ())
    }
    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.within(window, |child, window| child.prepaint(window, cx));
    }
    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.within(window, |child, window| child.paint(window, cx));
    }
}
