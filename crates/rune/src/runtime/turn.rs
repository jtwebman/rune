//! Composed `El::rotate` and `El::transform_3d` layer transforms (`Turn`), turned layer openings
//! and clip bounds.
use super::*;
use crate::render::{LayerTurn, Proj};

/// The composed turns above a node. `mat` is the 2×3 affine of the `El::rotate` turns alone,
/// `[a, b, c, d, tx, ty]`: `(x, y)` lands at `(a·x + b·y + tx, c·x + d·y + ty)`. `proj` is the
/// whole map from the node's upright device pixels to the window, projections included.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Turn {
    pub(super) mat: [f32; 6],
    pub(super) proj: Proj,
    pub(super) rect: [f32; 4],
    pub(super) own: LayerTurn,
    pub(super) outer_clip: [f32; 4],
}

/// What a node does to its own subtree: turn it in the plane, or project it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum OwnTurn {
    Angle(f32),
    Proj(Proj),
}

/// The composed turn for a node under `Inh::turn` index `inherited` turning by `own` about
/// `pivot`: pushed onto `turns` when it turns itself. Off the paint loop's common path.
#[cold]
#[inline(never)]
pub(super) fn compose_turn(
    turns: &mut Vec<Turn>,
    inherited: u32,
    own: Option<OwnTurn>,
    (rect, pivot, outer_clip): ([f32; 4], [f32; 2], [f32; 4]),
) -> (Option<Turn>, u32) {
    let above = inherited.checked_sub(1).map(|k| turns[k as usize]);
    match own {
        None => (above, inherited),
        Some(own) => {
            let own = Turn::new(LayerTurn::of(own, pivot), rect, outer_clip);
            let t = above.map_or(own, |t| t.after(own));
            turns.push(t);
            (Some(t), turns.len() as u32)
        }
    }
}

impl LayerTurn {
    pub(super) fn of(own: OwnTurn, pivot: [f32; 2]) -> LayerTurn {
        match own {
            OwnTurn::Angle(a) => LayerTurn::Angle(a, pivot),
            OwnTurn::Proj(m) => LayerTurn::Proj(m),
        }
    }
}

/// What node `n` does to its own subtree: `angle` (`El::rotate`) first, then its
/// `El::transform_3d` about `pivot`, at `scale` device pixels per point.
pub(super) fn own_turn_of(angle: Option<f32>, n: &Node, pivot: [f32; 2], scale: f32) -> Option<OwnTurn> {
    let t = n.vis.cold.get().and_then(|c| c.transform_3d);
    match (angle, t) {
        (a, None) => a.map(OwnTurn::Angle),
        (a, Some(t)) => {
            let m = Proj::from_mat4(&t.to_cols_array(), pivot, scale);
            Some(OwnTurn::Proj(a.map_or(m, |a| m.mul(Proj::turn(a, pivot)))))
        }
    }
}

/// Whether node `n` under `Inh::turn` index `inherited` draws mirrored: the turns above it and
/// its own `El::transform_3d` show its back.
pub(super) fn shows_back(turns: &[Turn], inherited: u32, n: &Node) -> bool {
    let above = inherited.checked_sub(1).and_then(|k| turns.get(k as usize)).is_some_and(|t| t.mirrored());
    let own = n.vis.cold.get().and_then(|c| c.transform_3d)
        .is_some_and(|t| Proj::from_mat4(&t.to_cols_array(), [0.0; 2], 1.0).mirrored());
    above != own
}

/// Open the layer a turned node draws into, upright, at `rect` (x, y, w, h in device pixels).
/// The layer takes the clips from above, so the node's own clips start fresh inside it; a
/// rectangular cut through the inherited rounded mask gets an outer scope of its own.
#[cold]
#[inline(never)]
#[allow(clippy::type_complexity)]
pub(super) fn open_turned_layer(instances: &mut Vec<Instance>, layers: &mut Vec<(usize, usize, usize)>, (i, surfaces): (usize, usize),
    rect: [f32; 4], own: LayerTurn,
    (clip, fade, fade_origin, rounded): (&mut [f32; 4], &mut [f32; 4], &mut [f32; 4], &mut Option<([f32; 4], [f32; 4])>))
{
    if let Some((mask, _)) = *rounded && intersect(*clip, mask) != mask {
        let mut marker = Instance::begin_layer(rect, *clip, Default::default());
        marker.fade = crate::render::pack_fade(*fade, *fade_origin, *clip);
        layers.push((i, instances.len(), surfaces));
        instances.push(marker);
        (*clip, *fade, *fade_origin) = (NO_CLIP, [0.0; 4], NO_CLIP);
    }
    if let Some((mask, _)) = *rounded { *clip = intersect(*clip, mask); }
    let mut marker = Instance::begin_layer(rect, *clip, Default::default()).with_turn(own);
    marker.fade = crate::render::pack_fade(*fade, *fade_origin, *clip);
    if let Some((_, radii)) = *rounded { marker.round_clip_corners(radii); }
    layers.push((i, instances.len(), surfaces));
    instances.push(marker);
    (*clip, *fade, *fade_origin, *rounded) = (NO_CLIP, [0.0; 4], NO_CLIP, None);
}

/// The overlap of two `[x0, y0, x1, y1]` rects (inverted when they don't meet).
pub(crate) fn intersect(a: [f32; 4], b: [f32; 4]) -> [f32; 4] {
    [a[0].max(b[0]), a[1].max(b[1]), a[2].min(b[2]), a[3].min(b[3])]
}

pub(super) fn screen_clip_of(parent: Option<usize>, inh: &[Inh], turns: &[Turn]) -> [f32; 4] {
    let Some(pi) = parent else { return NO_CLIP };
    let Some(h) = inh.get(pi) else { return NO_CLIP };
    if let Some(&t) = h.turn.checked_sub(1).and_then(|k| turns.get(k as usize)) {
        let ic = if h.clip == NO_CLIP { NO_CLIP } else { t.bbox(h.clip) };
        let oc = t.outer_clip;
        intersect(oc, ic)
    } else {
        h.clip
    }
}

impl Turn {
    /// `own` alone, for a layer at `rect` under `outer_clip`.
    pub(super) fn new(own: LayerTurn, rect: [f32; 4], outer_clip: [f32; 4]) -> Turn {
        let mat = match own {
            LayerTurn::Angle(angle, p) => {
                let (sn, c) = angle.sin_cos();
                [c, -sn, sn, c, p[0] - c * p[0] + sn * p[1], p[1] - sn * p[0] - c * p[1]]
            }
            LayerTurn::Proj(_) => [1.0, 0.0, 0.0, 1.0, 0.0, 0.0],
        };
        Turn { mat, proj: own.proj(), rect, own, outer_clip }
    }

    /// `angle` radians clockwise about `p`.
    pub(super) fn about(angle: f32, p: [f32; 2], rect: [f32; 4], outer_clip: [f32; 4]) -> Turn {
        Turn::new(LayerTurn::Angle(angle, p), rect, outer_clip)
    }

    /// `inner`, then `self`.
    pub(super) fn after(self, inner: Turn) -> Turn {
        let [a, b, c, d, x, y] = self.mat;
        let [e, f, g, h, u, v] = inner.mat;
        let ic = if inner.outer_clip == NO_CLIP { NO_CLIP } else { self.bbox(inner.outer_clip) };
        let oc = self.outer_clip;
        Turn {
            mat: [a * e + b * g, a * f + b * h, c * e + d * g, c * f + d * h, a * u + b * v + x, c * u + d * v + y],
            proj: self.proj.mul(inner.proj),
            outer_clip: intersect(oc, ic),
            ..inner
        }
    }

    /// The upright bounding box of edges `r` once turned. Edges reaching behind the eye of a
    /// projection give an open box.
    pub(super) fn bbox(self, r: [f32; 4]) -> [f32; 4] {
        self.proj.bounds(r).unwrap_or(NO_CLIP)
    }

    /// Unturns a screen-space point `q` back into the layer's upright device pixels. A point no
    /// upright pixel lands on comes back far outside every box.
    pub(super) fn unturn(self, q: [f32; 2]) -> [f32; 2] {
        self.proj.inverse().and_then(|inv| inv.apply(q)).unwrap_or([f32::MAX, f32::MAX])
    }

    /// Whether everything under this turn draws mirrored, showing its back.
    pub(super) fn mirrored(self) -> bool {
        self.proj.mirrored()
    }
}
