//! O que o mangá tem e um retângulo não: retícula, hachura, cantos cortados e marcas de registro.

use std::sync::{Arc, OnceLock};

use gpui_kit::*;
use image::{Frame, RgbaImage};

const CUT: f32 = 8.;
const TILE: u32 = 256;

/// Um fundo com dois cantos cortados, para pôr atrás do conteúdo de um elemento `relative`.
pub fn cut(fill: Hsla, stroke: Option<Hsla>) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            if let Some(path) = outline(bounds, PathBuilder::fill()) {
                window.paint_path(path, fill);
            }
            if let Some(stroke) = stroke
                && let Some(path) = outline(bounds, PathBuilder::stroke(px(1.)))
            {
                window.paint_path(path, stroke);
            }
        },
    )
    .absolute()
    .inset_0()
}

fn outline(b: Bounds<Pixels>, mut path: PathBuilder) -> Option<Path> {
    let c = px(CUT).min(b.size.height / 2.);
    let (l, t, r, d) = (b.left(), b.top(), b.right(), b.bottom());
    let corners =
        [point(l, t), point(r - c, t), point(r, t + c), point(r, d), point(l + c, d), point(l, d - c)];
    path.add_polygon(&corners, true);
    path.build().ok()
}

/// Hachura a 45 graus: erros e o que pede atenção.
pub fn hatch(color: Hsla) -> Div {
    div().bg(pattern_slash(color, 1.5, 4.))
}

/// As marcas de registro nos quatro cantos de um painel com dados vivos.
pub fn marks(color: Hsla) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |b, _, window, _| {
            let (arm, line) = (px(6.), px(1.));
            for (x, y, w, h) in [
                (b.left(), b.top(), arm, line),
                (b.left(), b.top(), line, arm),
                (b.right() - arm, b.top(), arm, line),
                (b.right() - line, b.top(), line, arm),
                (b.left(), b.bottom() - line, arm, line),
                (b.left(), b.bottom() - arm, line, arm),
                (b.right() - arm, b.bottom() - line, arm, line),
                (b.right() - line, b.bottom() - arm, line, arm),
            ] {
                window.paint_quad(fill(Bounds::new(point(x, y), size(w, h)), color));
            }
        },
    )
    .absolute()
    .inset_0()
}

/// A retícula do papel. Uma imagem pequena repetida: desenhar ponto a ponto custaria milhares de formas por quadro.
pub fn screentone(dark: bool) -> impl IntoElement {
    static TILES: [OnceLock<Arc<RenderImage>>; 2] = [OnceLock::new(), OnceLock::new()];
    let tile = TILES[usize::from(dark)].get_or_init(|| tone(dark)).clone();
    canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            let side = px(TILE as f32);
            let mut y = bounds.top();
            while y < bounds.bottom() {
                let mut x = bounds.left();
                while x < bounds.right() {
                    let at = Bounds::new(point(x, y), size(side, side));
                    let _ = window.paint_image(at, at, Corners::default(), tile.clone(), 0, false);
                    x += side;
                }
                y += side;
            }
        },
    )
    .absolute()
    .inset_0()
}

fn tone(dark: bool) -> Arc<RenderImage> {
    let (shade, alpha) = if dark { (255, 26) } else { (17, 30) };
    let image = RgbaImage::from_fn(TILE, TILE, |x, y| {
        let dot = x % 8 == 0 && y % 8 == 0;
        image::Rgba([shade, shade, shade, if dot { alpha } else { 0 }])
    });
    Arc::new(RenderImage::new(vec![Frame::new(image)]))
}
