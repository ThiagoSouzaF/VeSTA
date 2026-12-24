//! A chuva de caracteres atrás das telas: colunas de tinta caindo devagar, mais fortes nas bordas do que onde se lê.

use std::{
    sync::OnceLock,
    time::{Duration, Instant},
};

use gpui_kit::{component::ActiveTheme, *};

use crate::theme::{ActiveInk, MONO};

const GLYPHS: &str = "アイウエオカキクケコサシスセソタチツテトナニヌネノハヒフヘホマミムメモヤユヨラリルレロワン\
    火炉家心灯墨紙夜星風雨水木金土月日山川道人言記憶夢炎守中文0123456789{}<>=/+:;";
const GLYPH: f32 = 14.;
const COLUMN: f32 = GLYPH * 1.45;
const TRAIL: usize = 16;
/// Os caracteres de uma coluna se repetem a cada tantas linhas.
const CYCLE: usize = 48;
/// Linhas por segundo.
const SPEED: (f32, f32) = (3.2, 7.2);
/// As gotas andam de linha em linha: mais quadros por segundo gastariam o PC sem mudar o que se vê.
const FRAME: Duration = Duration::from_millis(100);
/// Um quadro atrasado não faz as gotas pularem.
const LATE: Duration = Duration::from_millis(300);

fn glyphs() -> &'static [SharedString] {
    static ALL: OnceLock<Vec<SharedString>> = OnceLock::new();
    ALL.get_or_init(|| GLYPHS.chars().map(|c| c.to_string().into()).collect())
}

/// Sorteio simples (xorshift): aqui basta não parecer repetido.
struct Dice(u32);

impl Dice {
    /// De 0 até antes de 1.
    fn roll(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        (self.0 >> 8) as f32 / (1 << 24) as f32
    }
    fn between(&mut self, (from, to): (f32, f32)) -> f32 {
        from + self.roll() * (to - from)
    }
    fn pick(&mut self, count: usize) -> usize {
        (self.roll() * count as f32) as usize
    }
}

struct Drop {
    row: f32,
    speed: f32,
    on: bool,
    /// No meio, onde a pessoa lê, chove menos e mais claro.
    calm: bool,
    chars: [usize; CYCLE],
}

struct Field {
    size: Size<Pixels>,
    rows: f32,
    drops: Vec<Drop>,
    dice: Dice,
}

impl Field {
    fn new(size: Size<Pixels>, seed: u32) -> Self {
        let mut dice = Dice(seed | 1);
        let rows = (size.height / px(GLYPH)).ceil();
        let columns = (size.width / px(COLUMN)).ceil() as usize;
        let drops = (0..columns)
            .map(|i| {
                let calm = ((i as f32 + 0.5) / columns as f32 - 0.5).abs() < 0.32;
                Drop {
                    row: dice.between((0., rows + TRAIL as f32)),
                    speed: dice.between(SPEED),
                    on: dice.roll() < chance(calm),
                    calm,
                    chars: std::array::from_fn(|_| dice.pick(glyphs().len())),
                }
            })
            .collect();
        Self { size, rows, drops, dice }
    }

    fn fall(&mut self, time: Duration) {
        let time = time.min(LATE).as_secs_f32();
        let dice = &mut self.dice;
        for drop in &mut self.drops {
            drop.row += drop.speed * time;
            if dice.roll() < 0.15 {
                drop.chars[dice.pick(CYCLE)] = dice.pick(glyphs().len());
            }
            if drop.row - TRAIL as f32 > self.rows && dice.roll() < 0.12 {
                drop.row = dice.between((-14., 0.));
                drop.speed = dice.between(SPEED);
                drop.on = dice.roll() < chance(drop.calm);
            }
        }
    }

    /// Cada caractere à vista: onde, qual, o tom (0 é a ponta da gota) e a força.
    fn visible(&self) -> impl Iterator<Item = (Point<Pixels>, usize, usize, f32)> {
        self.drops.iter().enumerate().filter(|(_, drop)| drop.on).flat_map(move |(i, drop)| {
            let head = drop.row.floor() as i32;
            (0..TRAIL).filter_map(move |k| {
                let row = head - k as i32;
                if row < 0 || row as f32 > self.rows {
                    return None;
                }
                let at = point(px(i as f32 * COLUMN), px(row as f32 * GLYPH));
                let force = self.light(at) * if drop.calm { 0.6 } else { 1. };
                Some((at, drop.chars[row as usize % CYCLE], tone(k), force))
            })
        })
    }

    /// Fraca no centro da tela, inteira nas bordas.
    fn light(&self, at: Point<Pixels>) -> f32 {
        let (x, y) = (at.x / self.size.width - 0.5, at.y / self.size.height - 0.5);
        let away = (x / 0.58).hypot(y / 0.56);
        0.22 + 0.78 * (away / 0.88).min(1.)
    }
}

/// A chance de uma coluna chover.
fn chance(calm: bool) -> f32 {
    if calm { 0.3 } else { 0.6 }
}

/// Space Mono não tem ideogramas: as fontes japonesa e chinesa do Windows completam.
fn face() -> &'static Font {
    static FACE: OnceLock<Font> = OnceLock::new();
    FACE.get_or_init(|| {
        let others = ["Yu Gothic", "MS Gothic", "Microsoft YaHei"].map(str::to_owned).to_vec();
        Font { fallbacks: Some(FontFallbacks::from_fonts(others)), ..font(MONO) }
    })
}

/// O rastro clareia em degraus, como tons impressos.
fn tone(k: usize) -> usize {
    if k == 0 { 0 } else { (1 + (k - 1) * 3 / (TRAIL - 1)).min(3) }
}

pub struct Rain {
    field: Option<Field>,
    on: bool,
    shown: bool,
    falling: Option<Task<()>>,
    _watch: Subscription,
}

impl Rain {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let watch = cx.observe_window_visibility(window, |this, visibility, _, cx| {
            this.shown = visibility.is_visible();
            this.start_or_stop(cx);
        });
        Self { field: None, on: false, shown: window.visibility().is_visible(), falling: None, _watch: watch }
    }

    pub fn turn(&mut self, on: bool, cx: &mut Context<Self>) {
        self.on = on;
        self.start_or_stop(cx);
        cx.notify();
    }

    /// Com a janela minimizada, ou se a pessoa pediu menos movimento, nada se mexe.
    fn start_or_stop(&mut self, cx: &mut Context<Self>) {
        if !(self.on && self.shown) || cx.reduce_motion() {
            self.falling = None;
        } else if self.falling.is_none() {
            self.falling = Some(cx.spawn(async move |this, cx| {
                let mut last = Instant::now();
                loop {
                    cx.background_executor().timer(FRAME).await;
                    let time = last.elapsed();
                    last = Instant::now();
                    let fell = this.update(cx, |this, cx| {
                        if let Some(field) = &mut this.field {
                            field.fall(time);
                        }
                        cx.notify();
                    });
                    if fell.is_err() {
                        break;
                    }
                }
            }));
        }
    }

    fn paint(&mut self, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
        if self.field.as_ref().is_none_or(|f| f.size != bounds.size) {
            let seed = std::time::UNIX_EPOCH.elapsed().map_or(1, |t| t.subsec_nanos());
            self.field = Some(Field::new(bounds.size, seed));
        }
        let Some(field) = &self.field else { return };
        let ink = cx.ink();
        let strength = if cx.theme().is_dark() { 0.62 } else { 0.45 };
        let tones = [(ink.text, 0.95), (ink.text, 0.5), (ink.muted, 0.42), (ink.faint, 0.34)];
        for (at, glyph, tone, force) in field.visible() {
            let text = glyphs()[glyph].clone();
            let (color, alpha) = tones[tone];
            let run = TextRun {
                len: text.len(),
                font: face().clone(),
                color: color.opacity(alpha * force * strength),
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            let line = window.text_system().shape_line(text, px(GLYPH), &[run], None);
            let _ = line.paint(bounds.origin + at, px(GLYPH), TextAlign::Left, None, window, cx);
        }
    }
}

impl Render for Rain {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.on {
            return div();
        }
        let this = cx.entity();
        div().size_full().child(
            canvas(
                |_, _, _| (),
                move |bounds, _, window, cx| this.update(cx, |this, cx| this.paint(bounds, window, cx)),
            )
            .size_full(),
        )
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use gpui_kit::{point, px, size};

    use super::{Field, LATE, SPEED, tone};

    #[test]
    fn it_falls_by_time_and_a_late_frame_does_not_jump() {
        let mut field = Field::new(size(px(1200.), px(800.)), 7);
        let before: Vec<f32> = field.drops.iter().map(|d| d.row).collect();
        field.fall(Duration::from_secs(60));
        for (drop, before) in field.drops.iter().zip(before) {
            assert!(drop.row < before + SPEED.1 * LATE.as_secs_f32() + 0.01);
        }
    }

    #[test]
    fn the_middle_is_lighter_than_the_edges_and_the_trail_fades() {
        let field = Field::new(size(px(1200.), px(800.)), 7);
        assert!(field.light(point(px(600.), px(400.))) < 0.3);
        assert!(field.light(point(px(0.), px(400.))) > 0.95);
        assert_eq!([0, 1, 6, 15].map(tone), [0, 1, 2, 3]);
    }
}
