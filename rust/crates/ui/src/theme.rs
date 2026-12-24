//! Tinta Mangá: papel e tinta, sem nenhuma cor. O estado aparece por ícone, inversão e espessura do traço.

use gpui_kit::{
    component::{Theme as KitTheme, ThemeMode},
    *,
};
use vesta_contract::settings::{Settings, Theme};

pub const BODY: &str = "Space Grotesk";
pub const MONO: &str = "Space Mono";

#[derive(Clone, Copy)]
pub struct Ink {
    /// O traço: branco no papel preto, preto no papel claro.
    pub ink: Hsla,
    pub paper: Hsla,
    pub bg: Hsla,
    pub panel: Hsla,
    pub surface: Hsla,
    pub hover: Hsla,
    pub border: Hsla,
    pub line: Hsla,
    pub text: Hsla,
    pub muted: Hsla,
    pub faint: Hsla,
}
impl Global for Ink {}

pub trait ActiveInk {
    fn ink(&self) -> Ink;
}
impl ActiveInk for App {
    fn ink(&self) -> Ink {
        *self.global::<Ink>()
    }
}

impl Ink {
    fn dark() -> Self {
        let hex = |n| Hsla::from(rgb(n));
        Self {
            ink: hex(0xffffff),
            paper: hex(0x000000),
            bg: hex(0x000000),
            panel: hex(0x0a0a0c),
            surface: hex(0x121214),
            hover: hex(0x18181b),
            border: hex(0x27272a),
            line: hex(0x52525b),
            text: hex(0xe4e4e7),
            muted: hex(0xa1a1aa),
            faint: hex(0x8b8b94),
        }
    }
    fn light() -> Self {
        let hex = |n| Hsla::from(rgb(n));
        Self {
            ink: hex(0x111111),
            paper: hex(0xfbfaf6),
            bg: hex(0xf3f0e8),
            panel: hex(0xebe7dc),
            surface: hex(0xfbfaf6),
            hover: hex(0xe4dfd2),
            border: hex(0xcfc9ba),
            line: hex(0x8a8475),
            text: hex(0x17150f),
            muted: hex(0x57524a),
            faint: hex(0x6b665b),
        }
    }
}

pub fn apply(settings: &Settings, cx: &mut App) {
    let light = settings.theme == Theme::Paper;
    let ink = if light { Ink::light() } else { Ink::dark() };
    cx.set_global(ink);
    KitTheme::change(if light { ThemeMode::Light } else { ThemeMode::Dark }, None, cx);
    let scale = settings.font_scale;
    KitTheme::update(cx, |theme| {
        theme.font_family = BODY.into();
        theme.mono_font_family = MONO.into();
        theme.font_size = px(14. * scale);
        theme.mono_font_size = px(12.5 * scale);
        theme.radius = px(0.);
        theme.radius_lg = px(0.);
        theme.shadow = false;
        paint(&mut theme.colors, &ink);
    });
}

fn paint(c: &mut component::ThemeColor, i: &Ink) {
    let clear = i.ink.opacity(0.);
    (c.background, c.foreground, c.border, c.caret) = (i.bg, i.text, i.border, i.ink);
    (c.input, c.ring, c.selection) = (i.line, i.ink, i.ink.opacity(0.28));
    (c.muted, c.muted_foreground) = (i.surface, i.muted);
    (c.accent, c.accent_foreground) = (i.hover, i.ink);
    (c.popover, c.popover_foreground) = (i.panel, i.text);
    (c.primary, c.primary_hover, c.primary_active, c.primary_foreground) = (i.ink, i.text, i.muted, i.paper);
    (c.secondary, c.secondary_hover, c.secondary_active) = (i.surface, i.hover, i.border);
    c.secondary_foreground = i.text;
    (c.button, c.button_hover, c.button_active, c.button_foreground) = (i.surface, i.hover, i.border, i.text);
    (c.button_primary, c.button_primary_hover, c.button_primary_active) = (i.ink, i.text, i.muted);
    c.button_primary_foreground = i.paper;
    (c.link, c.link_hover, c.link_active) = (i.ink, i.ink, i.muted);
    (c.danger, c.danger_hover, c.danger_active, c.danger_foreground) = (i.ink, i.text, i.muted, i.paper);
    (c.title_bar, c.title_bar_border) = (i.bg, i.border);
    (c.scrollbar, c.scrollbar_thumb, c.scrollbar_thumb_hover) = (clear, i.line, i.ink);
    (c.switch, c.switch_thumb) = (i.line, i.paper);
    (c.table_head, c.table_head_foreground, c.table_row_border) = (i.surface, i.ink, i.border);
    c.window_border = i.border;
}
