//! Outlined text: a glyph's outline stroked as Skia strokes a path with a stroke paint (the width
//! centered on the outline, mitered joins up to 4 widths, butt caps), then covered by Skia's
//! analytic scan converter (`icon::aaa`), so the outline's edges are a stroke paint's. Only the
//! stroke is covered; the fill draws as it always does, above or below it.

use skrifa::instance::{LocationRef, NormalizedCoord, Size};
use skrifa::outline::{DrawSettings, OutlinePen};
use skrifa::{FontRef, GlyphId, MetadataProvider};
use zeno::{Command, Placement, Point};
use tiny_skia_path::{LineCap, LineJoin, PathBuilder, Stroke, Transform};

use crate::icon::aaa::{self, Rule};

/// Skia's default miter limit, which a stroke paint keeps unless it sets one.
pub(crate) const MITER_LIMIT: f32 = 4.0;

/// `glyph`'s stroke, `width` device px wide, at `ppem`, its pen `phase_x` right and `shift_y`
/// down of the whole pixel, leaning `skew` degrees; zeno's placement (`top` is rows above the
/// baseline). `None` when the glyph has no outline or the stroke covers nothing.
#[allow(clippy::too_many_arguments)]
pub(crate) fn mask(font: &FontRef<'_>, coords: &[i16], glyph: u16, ppem: f32, width: f32, phase_x: f32, shift_y: f32, skew: u8) -> Option<(Vec<u8>, Placement)> {
    let g = font.outline_glyphs().get(GlyphId::new(glyph as u32))?;
    let location: Vec<NormalizedCoord> = coords.iter().map(|&c| NormalizedCoord::from_bits(c)).collect();
    let mut pen = Pen(Vec::new());
    g.draw(DrawSettings::unhinted(Size::new(ppem), LocationRef::new(&location)), &mut pen).ok()?;
    let lean = if skew == 0 { 0.0 } else { (skew as f32).to_radians().tan() };
    stroke_cover(pen.0.into_iter(), width, |v| (v.x + v.y * lean + phase_x, shift_y - v.y))
}

struct Pen(Vec<Command>);

impl OutlinePen for Pen {
    fn move_to(&mut self, x: f32, y: f32) { self.0.push(Command::MoveTo(Point::new(x, y))); }
    fn line_to(&mut self, x: f32, y: f32) { self.0.push(Command::LineTo(Point::new(x, y))); }
    fn quad_to(&mut self, cx0: f32, cy0: f32, x: f32, y: f32) { self.0.push(Command::QuadTo(Point::new(cx0, cy0), Point::new(x, y))); }
    fn curve_to(&mut self, cx0: f32, cy0: f32, cx1: f32, cy1: f32, x: f32, y: f32) {
        self.0.push(Command::CurveTo(Point::new(cx0, cy0), Point::new(cx1, cy1), Point::new(x, y)));
    }
    fn close(&mut self) { self.0.push(Command::Close); }
}

/// Covers the stroke of `commands` (font space, y up), each point mapped to device px by `to`.
pub(crate) fn stroke_cover(commands: impl Iterator<Item = Command>, width: f32, to: impl Fn(Point) -> (f32, f32)) -> Option<(Vec<u8>, Placement)> {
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
