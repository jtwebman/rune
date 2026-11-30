//! Outlined text: a glyph's outline stroked as Skia strokes a path with a stroke paint (the width
//! centered on the outline, mitered joins up to 4 widths, butt caps), then covered by Skia's
//! analytic scan converter (`icon::aaa`), so the outline's edges are a stroke paint's. Only the
//! stroke is covered; the fill draws as it always does, above or below it.

use swash::FontRef;
use swash::scale::ScaleContext;
use swash::zeno::{Command, PathData, Placement};
use tiny_skia_path::{LineCap, LineJoin, PathBuilder, Stroke, Transform};

use crate::icon::aaa::{self, Rule};

/// Skia's default miter limit, which a stroke paint keeps unless it sets one.
pub(crate) const MITER_LIMIT: f32 = 4.0;

/// `glyph`'s stroke, `width` device px wide, at `ppem`, its pen `phase_x` right and `shift_y`
/// down of the whole pixel, leaning `skew` degrees; swash's placement (`top` is rows above the
/// baseline). `None` when the glyph has no outline or the stroke covers nothing.
#[allow(clippy::too_many_arguments)]
pub(crate) fn mask(cx: &mut ScaleContext, font: FontRef<'_>, coords: &[i16], glyph: u16, ppem: f32, width: f32, phase_x: f32, shift_y: f32, skew: u8) -> Option<(Vec<u8>, Placement)> {
    let mut scaler = cx.builder(font).size(ppem).hint(false).normalized_coords(coords.iter().copied()).build();
    let outline = scaler.scale_outline(glyph)?;
    let lean = if skew == 0 { 0.0 } else { (skew as f32).to_radians().tan() };
    stroke_cover(outline.path().commands(), width, |v| (v.x + v.y * lean + phase_x, shift_y - v.y))
}

/// Covers the stroke of `commands` (font space, y up), each point mapped to device px by `to`.
pub(crate) fn stroke_cover(commands: impl Iterator<Item = Command>, width: f32, to: impl Fn(swash::zeno::Point) -> (f32, f32)) -> Option<(Vec<u8>, Placement)> {
    if !(width > 0.0 && width.is_finite()) {
        return None;
    }
    let mut pb = PathBuilder::new();
    for c in commands {
        match c {
            Command::MoveTo(a) => { let (x, y) = to(a); pb.move_to(x, y) }
            Command::LineTo(a) => { let (x, y) = to(a); pb.line_to(x, y) }
            Command::QuadTo(a, b) => { let ((x1, y1), (x, y)) = (to(a), to(b)); pb.quad_to(x1, y1, x, y) }
            Command::CurveTo(a, b, c) => { let ((x1, y1), (x2, y2), (x, y)) = (to(a), to(b), to(c)); pb.cubic_to(x1, y1, x2, y2, x, y) }
            Command::Close => pb.close(),
        }
    }
    let stroke = Stroke { width, miter_limit: MITER_LIMIT, line_cap: LineCap::Butt, line_join: LineJoin::Miter, dash: None };
    let path = pb.finish()?.stroke(&stroke, 1.0)?;
    let b = path.bounds();
    let (left, top) = (b.left().floor() as i32, b.top().floor() as i32);
    let (w, h) = ((b.right().ceil() as i32 - left).max(0) as usize, (b.bottom().ceil() as i32 - top).max(0) as usize);
    if w == 0 || h == 0 || w > 2048 || h > 2048 {
        return None;
    }
    let path = path.transform(Transform::from_translate(-left as f32, -top as f32))?;
    let mut out = vec![0u8; w * h];
    aaa::fill(&path, Rule::NonZero, w, h, &mut out);
    out.iter().any(|&a| a != 0).then_some((out, Placement { left, top: -top, width: w as u32, height: h as u32 }))
}

#[cfg(test)]
#[path = "stroke_tests.rs"]
mod tests;
