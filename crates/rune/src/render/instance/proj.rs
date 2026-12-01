//! Plane-to-screen projections for layers drawn under `El::transform_3d`.

use super::{Instance, turned_bounds};
use crate::render::shader_consts::LAYER_PROJECTED_PARAM;

/// A row-major 3×3 homography in device pixels: `(x, y)` lands at `(X / W, Y / W)` where
/// `[X, Y, W] = m · [x, y, 1]`. A flat layer under any 4×4 transform with perspective maps to the
/// screen by exactly one of these.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Proj(pub(crate) [f32; 9]);

/// Points whose `W` falls below this are at or behind the eye and have no screen position.
const MIN_W: f32 = 1e-4;

impl Proj {
    pub(crate) const IDENTITY: Proj = Proj([1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0]);

    pub(crate) fn translate(dx: f32, dy: f32) -> Proj {
        Proj([1.0, 0.0, dx, 0.0, 1.0, dy, 0.0, 0.0, 1.0])
    }

    /// `angle` radians clockwise about `p`, as `Instance::turned` composites.
    pub(crate) fn turn(angle: f32, p: [f32; 2]) -> Proj {
        let (s, c) = angle.sin_cos();
        Proj([c, -s, p[0] - c * p[0] + s * p[1], s, c, p[1] - s * p[0] - c * p[1], 0.0, 0.0, 1.0])
    }

    /// The plane `z = 0` of a column-major 4×4 `m` in points about `pivot` (device pixels), at
    /// `scale` device pixels per point.
    pub(crate) fn from_mat4(m: &[f32; 16], pivot: [f32; 2], scale: f32) -> Proj {
        let at = |row: usize, col: usize| m[col * 4 + row];
        let s = if scale > 0.0 { scale } else { 1.0 };
        let plane = Proj([
            at(0, 0), at(0, 1), at(0, 3) * s,
            at(1, 0), at(1, 1), at(1, 3) * s,
            at(3, 0) / s, at(3, 1) / s, at(3, 3),
        ]);
        Proj::translate(pivot[0], pivot[1]).mul(plane).mul(Proj::translate(-pivot[0], -pivot[1]))
    }

    /// `rhs` first, then `self`.
    pub(crate) fn mul(self, rhs: Proj) -> Proj {
        let (a, b) = (self.0, rhs.0);
        Proj(std::array::from_fn(|k| {
            let (r, c) = (k / 3, k % 3);
            a[r * 3] * b[c] + a[r * 3 + 1] * b[3 + c] + a[r * 3 + 2] * b[6 + c]
        }))
    }

    pub(crate) fn det(self) -> f32 {
        let m = self.0;
        m[0] * (m[4] * m[8] - m[5] * m[7]) - m[1] * (m[3] * m[8] - m[5] * m[6]) + m[2] * (m[3] * m[7] - m[4] * m[6])
    }

    /// Whether the plane shows its back: it lands mirrored wherever it is in front of the eye.
    pub(crate) fn mirrored(self) -> bool {
        self.det() < 0.0
    }

    pub(crate) fn inverse(self) -> Option<Proj> {
        let m = self.0;
        let adj = [
            m[4] * m[8] - m[5] * m[7], m[2] * m[7] - m[1] * m[8], m[1] * m[5] - m[2] * m[4],
            m[5] * m[6] - m[3] * m[8], m[0] * m[8] - m[2] * m[6], m[2] * m[3] - m[0] * m[5],
            m[3] * m[7] - m[4] * m[6], m[1] * m[6] - m[0] * m[7], m[0] * m[4] - m[1] * m[3],
        ];
        let det = self.det();
        (det.is_finite() && det.abs() > f32::MIN_POSITIVE).then(|| Proj(adj.map(|v| v / det)))
    }

    pub(crate) fn apply(self, [x, y]: [f32; 2]) -> Option<[f32; 2]> {
        let m = self.0;
        let w = m[6] * x + m[7] * y + m[8];
        (w > MIN_W).then(|| [(m[0] * x + m[1] * y + m[2]) / w, (m[3] * x + m[4] * y + m[5]) / w])
    }

    /// The upright bounds of edges `r` (`[x0, y0, x1, y1]`) once projected, or `None` when part
    /// of `r` is at or behind the eye.
    pub(crate) fn bounds(self, r: [f32; 4]) -> Option<[f32; 4]> {
        let mut out = [f32::INFINITY, f32::INFINITY, f32::NEG_INFINITY, f32::NEG_INFINITY];
        for p in [[r[0], r[1]], [r[2], r[1]], [r[0], r[3]], [r[2], r[3]]] {
            let [x, y] = self.apply(p)?;
            out = [out[0].min(x), out[1].min(y), out[2].max(x), out[3].max(y)];
        }
        Some(out)
    }
}

/// How a layer composite leaves its upright contents: turned in the plane, or projected.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum LayerTurn {
    Angle(f32, [f32; 2]),
    Proj(Proj),
}

impl LayerTurn {
    pub(crate) fn proj(self) -> Proj {
        match self {
            LayerTurn::Angle(a, p) => Proj::turn(a, p),
            LayerTurn::Proj(m) => m,
        }
    }

    /// The upright bounds of `r` once turned. A projection that puts part of `r` behind the eye
    /// gives `fallback`.
    pub(crate) fn bounds(self, r: [f32; 4], fallback: [f32; 4]) -> [f32; 4] {
        match self {
            LayerTurn::Angle(a, p) => turned_bounds(r, a, p),
            LayerTurn::Proj(m) => m.bounds(r).unwrap_or(fallback),
        }
    }

    /// The upright bounds, in the layer's own pixels, of what shows through screen rect `r`.
    pub(crate) fn unturned_bounds(self, r: [f32; 4], fallback: [f32; 4]) -> [f32; 4] {
        match self {
            LayerTurn::Angle(a, p) => turned_bounds(r, -a, p),
            LayerTurn::Proj(m) => m.inverse().and_then(|inv| inv.bounds(r)).unwrap_or(fallback),
        }
    }
}

impl Instance {
    /// Project this scope's composite through `m` (device pixels, absolute). The contents draw
    /// upright; the layer's clip applies after the projection. Layer records keep `m` relative
    /// to `rect.xy`, so moving the record moves the projection with it, in `border` and `uv.xy`,
    /// with `uv.zw` the bottom row and `params.w` set to `LAYER_PROJECTED_PARAM`.
    pub(crate) fn projected(mut self, m: Proj) -> Self {
        let o = [self.rect[0], self.rect[1]];
        let Proj(h) = Proj::translate(-o[0], -o[1]).mul(m).mul(Proj::translate(o[0], o[1]));
        let k = if h[8].abs() > f32::MIN_POSITIVE { 1.0 / h[8] } else { 1.0 };
        self.border = [h[0] * k, h[1] * k, h[2] * k, h[3] * k];
        self.uv = [h[4] * k, h[5] * k, h[6] * k, h[7] * k];
        self.params[3] = LAYER_PROJECTED_PARAM;
        self
    }

    /// A layer record's projection (`Instance::projected`), absolute.
    pub(crate) fn layer_proj(&self) -> Option<Proj> {
        (self.params[3] == LAYER_PROJECTED_PARAM).then(|| {
            let [a, b, c, d] = self.border;
            let [e, f, g, h] = self.uv;
            let o = [self.rect[0], self.rect[1]];
            Proj::translate(o[0], o[1]).mul(Proj([a, b, c, d, e, f, g, h, 1.0])).mul(Proj::translate(-o[0], -o[1]))
        })
    }

    /// How a layer record's composite turns, if it does.
    pub(crate) fn layer_turn(&self) -> Option<LayerTurn> {
        if let Some(m) = self.layer_proj() {
            return Some(LayerTurn::Proj(m));
        }
        (self.border[1] != 0.0).then_some(LayerTurn::Angle(self.border[1], [self.border[2], self.border[3]]))
    }

    /// Composite this scope as `turn` says.
    pub(crate) fn with_turn(self, turn: LayerTurn) -> Self {
        match turn {
            LayerTurn::Angle(a, p) => self.turned(a, p),
            LayerTurn::Proj(m) => self.projected(m),
        }
    }
}
