//! Eligibility guards, stepped-origin delta helpers, and rigid-glide checks for `shift::plan`.

use crate::runtime::paint::PaintSlotExt;

use super::{
    HAS_ATLAS_GLYPH, HAS_CLIPPED_SHADOW, HAS_OUTLINE_GLYPH, HAS_SUB_HALF_PX, HAS_UNBOXED_SHAPE,
    Inh, InhCold, PaintKeep, RuntimeCore, ShiftPlan, ShiftRec, contain, f32_same, f64_same,
    grid, inh, is_pow2_scale, pixel_snap,
};

#[derive(Clone, Copy)]
pub(super) struct VisibleRigidPx {
    pub(super) new_r: [f32; 2],
    pub(super) old_r: [f32; 2],
    pub(super) new_eff: [f32; 2],
    pub(super) old_eff: [f32; 2],
    pub(super) dpx: [f32; 2],
    pub(super) shift: [f32; 2],
}

#[inline(always)]
pub(super) fn pinh_can_shift(pmod: &inh::InhMod, pinh: &Inh, pcold: &InhCold, still_in_layer: bool) -> bool {
    !((pmod.scale != 1.0 && !still_in_layer)
        || pcold.anchor != pcold.anchor_to
        || pmod.turn != 0
        || pinh.in_cache()
        || pinh.skip_paint()
        || pinh.anchor_hidden()
        || pcold.cover != [0.0; 2]
        || pcold.press_off_by != [0.0; 2]
        || !pcold.scroll_dy_err.is_finite()
        || !pcold.scroll_rigid_err.is_finite()
        || !pcold.snap_phase_err.is_finite()
        || pcold.snap_parent.is_some_and(|p| p.left_moving()))
}

#[cold]
#[inline(never)]
pub(super) fn touches_scroll_hold(rt: &RuntimeCore, _k: &PaintKeep, i: usize) -> bool {
    if !rt.tree.topo_is_synced() {
        return true;
    }
    rt.scroll.requests.keeps().any(|keep| {
        let Some(hold) = &keep.hold else { return false; };
        let Some(h_idx) = rt.tree.index_of_path(&hold.path) else { return true; };
        i == h_idx || rt.tree.contains_descendant(i, h_idx) || rt.tree.contains_descendant(h_idx, i)
    })
}

#[inline(always)]
pub(super) fn stepped_origin_delta(k: &PaintKeep, tree: &crate::runtime::types::TreeState, i: usize, old_cold: &InhCold, pcold: &InhCold, s: f32) -> Option<(f64, f32, i64)> {
    match k.stepped_origin_for(tree, i) {
        Some(delta) if delta.is_finite() => {
            let (rebase_y, delta_px) = (delta as f32, delta * f64::from(s));
            if f64::from(rebase_y) != delta
                || !pcold.in_scroll
                || pcold.snap_layer != 0
                || old_cold.snap_layer != 0
                || !delta_px.is_finite()
                || delta_px != delta_px.trunc()
            {
                return None;
            }
            let shift_int = delta_px as i64;
            if (shift_int as f32) as i64 != shift_int
                || pcold.snap_shift_int != old_cold.snap_shift_int.saturating_sub(shift_int)
            {
                return None;
            }
            Some((delta, rebase_y, shift_int))
        }
        Some(_) => None,
        None if pcold.snap_shift_int != old_cold.snap_shift_int => None,
        None => Some((0.0, 0.0, 0)),
    }
}

#[inline(always)]
pub(super) fn resolve_scroll_deltas(
    pinh: &Inh, sr_origin: [f32; 4], pcold: &InhCold, old_cold: &InhCold,
    (delta_origin, origin_rebase_y): (f64, f32), has_scroll_err: bool,
) -> Option<(f32, f32, f64)> {
    let ddx = pinh.dx - sr_origin[0];
    let ddy = if origin_rebase_y != 0.0 {
        (f64::from(pinh.dy) - (f64::from(sr_origin[1]) + delta_origin)) as f32
    } else {
        pinh.dy - sr_origin[1]
    };
    if !ddx.is_finite() || !ddy.is_finite() || (pinh.rigid[0] - sr_origin[2]) != ddx {
        return None;
    }
    let ddy64 = if has_scroll_err {
        let ddy64 = (f64::from(pinh.dy) + pcold.scroll_dy_err) - (f64::from(sr_origin[1]) + old_cold.scroll_dy_err + delta_origin);
        let dr64 = (f64::from(pinh.rigid[1]) + pcold.scroll_rigid_err) - (f64::from(sr_origin[3]) + old_cold.scroll_rigid_err + delta_origin);
        if !ddy64.is_finite() || !dr64.is_finite() || (ddy64 - dr64).abs() > 1e-11 || (ddy64 != 0.0) != (ddy != 0.0) {
            return None;
        }
        ddy64
    } else {
        if (pinh.rigid[1] - sr_origin[3]) != ddy { return None; }
        f64::from(ddy)
    };
    Some((ddx, ddy, ddy64))
}

#[inline(always)]
pub(super) fn check_grid_and_recompute_y(
    pinh: &Inh, sr_origin: [f32; 4], pcold: &InhCold, old_cold: &InhCold,
    (ddy, ddy64, origin_rebase_y): (f32, f64, f32), (s, stationary_fade, has_scroll_err): (f32, bool, bool),
) -> Option<bool> {
    if !stationary_fade && (grid(pinh.dx, s) != pinh.dx || grid(sr_origin[0], s) != sr_origin[0]) { return None; }
    let recompute_drawn_y = if has_scroll_err {
        let exact_pow2_delta = is_pow2_scale(s) && f64_same(pcold.scroll_dy_err, old_cold.scroll_dy_err)
            && f64::from(ddy) == ddy64 && grid(pinh.dy, s) == pinh.dy && grid(sr_origin[1], s) == sr_origin[1];
        (ddy != 0.0 || origin_rebase_y != 0.0) && !exact_pow2_delta
    } else {
        if !stationary_fade && (grid(pinh.dy, s) != pinh.dy || grid(sr_origin[1], s) != sr_origin[1]) { return None; }
        false
    };
    let max_mag_x = if is_pow2_scale(s) { 65536.0 } else { 8192.0 };
    let max_mag_y = if is_pow2_scale(s) || (has_scroll_err && pcold.in_scroll) { 65536.0 } else { 8192.0 };
    if !stationary_fade && (pinh.dx.abs() >= max_mag_x || pinh.dy.abs() >= max_mag_y
        || sr_origin[0].abs() >= max_mag_x || sr_origin[1].abs() >= max_mag_y
        || pinh.rigid[0].abs() >= max_mag_x || pinh.rigid[1].abs() >= max_mag_y
        || sr_origin[2].abs() >= max_mag_x || sr_origin[3].abs() >= max_mag_y)
    {
        return None;
    }
    Some(recompute_drawn_y)
}

#[inline(always)]
pub(super) fn visible_rigid_shift_ok(
    rt: &RuntimeCore, sr: ShiftRec, pcold: &InhCold, (old_cold, old_entering_cold): (&InhCold, &InhCold),
    px: &VisibleRigidPx, rigid_glide_changed: bool,
) -> bool {
    let is_int_shift = px.shift[0] == px.shift[0].trunc() && px.shift[1] == px.shift[1].trunc();
    let corr_on_grid = if rigid_glide_changed {
        px.new_r[0].abs() < 131_072.0 && px.new_r[1].abs() < 131_072.0
            && px.old_r[0].abs() < 131_072.0 && px.old_r[1].abs() < 131_072.0
            && ((px.old_eff[0] - px.old_eff[0].round()).abs() >= 1.0 / 256.0
                || (px.old_eff[1] - px.old_eff[1].round()).abs() >= 1.0 / 256.0)
    } else {
        rigid_corr_shift_safe(pcold, old_cold, old_entering_cold)
    };
    let no_frac_extra = (sr.extra_flags & (HAS_CLIPPED_SHADOW | HAS_SUB_HALF_PX)) != 0;
    if (rigid_glide_changed && (!corr_on_grid || (sr.flags & HAS_UNBOXED_SHAPE) != 0 || no_frac_extra))
        || (!is_int_shift && (!corr_on_grid || (sr.flags & (HAS_ATLAS_GLYPH | HAS_UNBOXED_SHAPE)) != 0 || no_frac_extra))
        || ((sr.extra_flags & HAS_SUB_HALF_PX) != 0 && (px.shift[0] != px.dpx[0] || px.shift[1] != px.dpx[1]))
    {
        return false;
    }
    let next_gliding = pcold.rigid_gliding[0] || pcold.rigid_gliding[1];
    let next_subpx = (px.new_eff[0] - px.new_eff[0].round()).abs() >= 1.0 / 256.0
        || (px.new_eff[1] - px.new_eff[1].round()).abs() >= 1.0 / 256.0;
    if (sr.flags & HAS_OUTLINE_GLYPH) != 0
        && (!rt.text.draws_outline_glides() || !next_gliding || !next_subpx || !corr_on_grid)
    {
        return false;
    }
    !((sr.flags & HAS_ATLAS_GLYPH) != 0 && next_gliding && next_subpx && rt.text.draws_outline_glides())
}

/// True when inherited `rigid_gliding` and `rigid_corr` did not change between the previous and
/// current frames and `rigid_corr` sits on the exact `1/64` px grid (including `[0.0; 2]` as well
/// as constant `hold_corr` / target-locked resting-grid corrections `round(raw) - raw`).
#[inline(always)]
#[doc(hidden)] pub fn rigid_corr_shift_safe(pcold: &InhCold, old_cold: &InhCold, old_entering_cold: &InhCold) -> bool {
    pcold.rigid_gliding == old_cold.rigid_gliding
        && pcold.rigid_gliding == old_entering_cold.rigid_gliding
        && f32_same(pcold.rigid_corr[0], old_cold.rigid_corr[0])
        && f32_same(pcold.rigid_corr[1], old_cold.rigid_corr[1])
        && f32_same(pcold.rigid_corr[0], old_entering_cold.rigid_corr[0])
        && f32_same(pcold.rigid_corr[1], old_entering_cold.rigid_corr[1])
        && pcold.rigid_corr[0].is_finite()
        && pcold.rigid_corr[1].is_finite()
        && pixel_snap::quantize_px(pcold.rigid_corr[0]) == pcold.rigid_corr[0]
        && pixel_snap::quantize_px(pcold.rigid_corr[1]) == pcold.rigid_corr[1]
}

#[inline(always)]
fn rigid_corr_quantized_pair(c: [f32; 2]) -> bool {
    c[0].is_finite() && c[1].is_finite() && c[0].abs() <= 1.0 && c[1].abs() <= 1.0
        && pixel_snap::quantize_px(c[0]) == c[0] && pixel_snap::quantize_px(c[1]) == c[1]
}

#[inline]
pub(super) fn plan_rigid_glide_changed(rt: &RuntimeCore, i: usize, plan: &ShiftPlan) -> bool {
    let xor = plan.growth_bottom_base_xor ^ plan.eff_opacity_base_xor;
    if !plan.growth_bottom_changed { return xor != 0; }
    let k = rt.paint.keep.or_init();
    let old_gb = rt.tree.node(i).parent()
        .and_then(|pr| k.old.get(pr).copied()).and_then(|po| k.inh.get(po as usize))
        .and_then(|ph| ph.cold.checked_sub(1)).and_then(|c| k.inh_cold.get(c as usize))
        .and_then(|ic| ic.growth_bottom);
    xor != (contain::mix_growth_bottom(old_gb) ^ contain::mix_growth_bottom(plan.outer_growth_bottom))
}

/// True when previous and current `rigid_corr` values are finite, bounded (`<= 1.0 px`), quantized
/// to `1/64` px, share the same `rigid_gliding` mask, and match the previous entering parent state.
#[inline(always)]
#[doc(hidden)] pub fn rigid_corr_transition_safe(pcold: &InhCold, old_cold: &InhCold, old_entering_cold: &InhCold) -> bool {
    pcold.rigid_gliding == old_cold.rigid_gliding
        && pcold.rigid_gliding == old_entering_cold.rigid_gliding
        && f32_same(old_cold.rigid_corr[0], old_entering_cold.rigid_corr[0])
        && f32_same(old_cold.rigid_corr[1], old_entering_cold.rigid_corr[1])
        && rigid_corr_quantized_pair(pcold.rigid_corr)
        && rigid_corr_quantized_pair(old_cold.rigid_corr)
}

/// XOR that unmasks a moved `InhCold::rounded` rect from `inh_base` (`inh::mix_round_mask`):
/// non-zero only when both frames carry a mask with the same radii at different rects.
#[inline(always)]
pub(super) fn round_mask_xor(old: Option<([f32; 4], [f32; 4])>, new: Option<([f32; 4], [f32; 4])>) -> u64 {
    match (old, new) {
        (Some((om, orad)), Some((nm, nrad)))
            if om.map(f32::to_bits) != nm.map(f32::to_bits) && orad.map(f32::to_bits) == nrad.map(f32::to_bits) =>
        {
            inh::mix_round_mask(old) ^ inh::mix_round_mask(new)
        }
        _ => 0,
    }
}

/// Where a rounded mask inherited from above a shifted subtree lands this frame: an edge that sat
/// on the old outer paint clip follows it to the new one, every other edge moves with the shift.
#[inline(always)]
#[doc(hidden)] pub fn ride_round_mask(mask: [f32; 4], (old_outer, new_outer): ([f32; 4], [f32; 4]), shift_x: f32, shift_y: f32) -> [f32; 4] {
    std::array::from_fn(|e| {
        let sh = if e % 2 == 0 { shift_x } else { shift_y };
        if mask[e].to_bits() == old_outer[e].to_bits() { new_outer[e] } else if sh != 0.0 { mask[e] + sh } else { mask[e] }
    })
}

/// True when the subtree's inherited rounded mask moved exactly as [`ride_round_mask`] moves it,
/// with radii no instance clip under it clamps on either frame.
#[cold]
#[inline(never)]
pub(super) fn round_mask_rides(
    old: Option<([f32; 4], [f32; 4])>,
    new: Option<([f32; 4], [f32; 4])>,
    (old_outer, new_outer): ([f32; 4], [f32; 4]),
    shift_x: f32,
    shift_y: f32,
) -> bool {
    let (Some((om, radii)), Some((nm, _))) = (old, new) else { return false };
    if shift_x == 0.0 && shift_y == 0.0 {
        return false;
    }
    let reach = 2.0 * radii.iter().fold(0.0f32, |m, r| m.max(r.abs()));
    let roomy = |c: [f32; 4]| c[2] - c[0] >= reach && c[3] - c[1] >= reach;
    roomy(old_outer) && roomy(new_outer)
        && ride_round_mask(om, (old_outer, new_outer), shift_x, shift_y).map(f32::to_bits) == nm.map(f32::to_bits)
}

/// The pivots of the scales above a shifted subtree moved exactly by its scroll delta
/// (`ddx`/`ddy` pt; `exact_anchor_y` pairs in device px), so its paint under them only moved.
#[cold]
pub(super) fn scale_anchors_ride(old: &InhCold, new: &InhCold, ddx: f32, ddy: f32, s: f32) -> bool {
    let moved = |o: [f32; 2], n: [f32; 2]| (o[0] + ddx).to_bits() == n[0].to_bits() && (o[1] + ddy).to_bits() == n[1].to_bits();
    let dy_px = f64::from(ddy) * f64::from(s);
    let moved_px = |o: f64, n: f64| (o == 0.0 && n == 0.0) || (o + dy_px).to_bits() == n.to_bits();
    old.has_exact_anchor == new.has_exact_anchor
        && moved(old.anchor, new.anchor)
        && moved(old.anchor_to, new.anchor_to)
        && moved(old.still.1, new.still.1)
        && moved(old.still.2, new.still.2)
        && moved(old.held.1, new.held.1)
        && moved(old.held.2, new.held.2)
        && moved_px(old.exact_anchor_y, new.exact_anchor_y)
        && moved_px(old.exact_anchor_to_y, new.exact_anchor_to_y)
}
