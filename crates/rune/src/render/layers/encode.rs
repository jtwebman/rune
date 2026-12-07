use std::ops::Range;

use super::plan::Disposition;
use super::*;

impl Renderer {
    /// Encode isolated scopes before opening a compositor render pass that calls `draw_range`.
    /// `draw`/`draw_timed` do this automatically. Contents are redrawn each presentation so GPU
    /// springs and newly latched native surfaces stay live; textures, not content, are pooled.
    pub fn encode_layers(&self, encoder: &mut wgpu::CommandEncoder) {
        self.encode_layers_timed(encoder, None, &mut |_, _| {});
    }

    /// `encode_layers` that calls `hook` at each effect slot inside an isolated layer, in painter
    /// order within that layer's pass. The layer's opacity, blur, dissolve and clip then apply to
    /// whatever the hook drew when the layer composites. Slots outside any layer are reached by
    /// `draw_range_with` or `draw_with`.
    pub fn encode_layers_with(&self, encoder: &mut wgpu::CommandEncoder, hook: &mut EffectHook<'_>) {
        self.encode_layers_timed(encoder, None, &mut |phase, site| {
            if let EffectPhase::Draw(pass) = phase { hook(pass, site); }
        });
    }

    /// `encode_layers_with` that also calls `hook(EffectPhase::Backdrop(encoder), site)` outside
    /// the render pass at each backdrop slot (`El::effect_backdrop(true)`) inside an isolated
    /// layer, right after copying the layer's target up to that slot into `EffectSite::backdrop`
    /// and before re-opening the layer's pass for `EffectPhase::Draw(pass)`.
    pub fn encode_layers_with_backdrop(&self, encoder: &mut wgpu::CommandEncoder, hook: &mut EffectBackdropHook<'_>) {
        self.encode_layers_timed(encoder, None, hook);
    }

    /// Resolves which pass will draw effect slot at instance index `at`, returning `None` when an
    /// enclosing layer is skipped or reuses a cached texture. Returns `(target, inline_clip)`,
    /// where `target` is `Some(layer_idx)` for an isolated layer pass or `None` for the main frame
    /// pass, and `inline_clip` is the intersection of any enclosing inline layer clips in window
    /// device pixels.
    pub(in crate::render) fn effect_target(&self, at: u32) -> Option<(Option<usize>, Option<[f32; 4]>)> {
        let mut layer = self.layers.plan.iter().rposition(|l| at > l.begin && at < l.end);
        let mut clip: Option<[f32; 4]> = None;
        while let Some(index) = layer {
            let l = self.layers.plan[index];
            let disposition = self.layers.planner.dispositions.get(index).copied().unwrap_or(Disposition::Skip);
            match disposition {
                Disposition::Skip | Disposition::Cached { .. } => return None,
                Disposition::Render { .. } => {
                    if self.layers.targets[index].is_some() {
                        return Some((Some(index), clip));
                    }
                    return None;
                }
                Disposition::Inline => {
                    if l.clip != NO_CLIP {
                        clip = Some(match clip {
                            Some(c) => [c[0].max(l.clip[0]), c[1].max(l.clip[1]), c[2].min(l.clip[2]), c[3].min(l.clip[3])],
                            None => l.clip,
                        });
                    }
                    layer = l.parent;
                }
            }
        }
        Some((None, clip))
    }

    /// The pass layer `index` composites into, as a backdrop-reading shader copies it: `None`
    /// for a turned layer, whose pixels don't line up with the window's.
    pub(super) fn pass_below(&self, index: usize) -> Option<element_shader::Below> {
        let l = &self.layers.plan[index];
        if l.free { return None; }
        Some(match self.layer_target(l.parent) {
            Some(p) => {
                let r = self.layers.planner.dispositions[p].rect();
                ([r[0], r[1]], [r[2] as u32, r[3] as u32], FORMAT)
            }
            None => ([0.0; 2], [self.layers.viewport.0, self.layers.viewport.1], self.format),
        })
    }

    /// Whether a layer this frame draws runs a shader that reads its backdrop.
    pub(in crate::render) fn layer_reads_backdrop(&self) -> bool {
        self.layers.targets.iter().flatten().any(|t| t.shader.as_ref().is_some_and(|s| s.active() && s.deferred))
    }

    /// Origin and size of a pass's target: a layer's bounds, or the frame viewport.
    pub(in crate::render) fn target_frame(&self, target: Option<usize>) -> ([f32; 2], [u32; 2]) {
        match target {
            Some(index) => {
                let b = self.layers.planner.dispositions.get(index).map_or([0.0; 4], |d| d.rect());
                ([b[0], b[1]], [b[2] as u32, b[3] as u32])
            }
            None => ([0.0, 0.0], [self.layers.viewport.0, self.layers.viewport.1]),
        }
    }

    /// `target_frame`, with the target's size in its own pixels and the window pixels each covers:
    /// a plain blur's target holds fewer pixels than its place in the window (`plan::texels`).
    fn target_texels(&self, target: Option<usize>) -> ([f32; 2], [u32; 2], [f32; 2]) {
        match target.and_then(|index| self.layers.planner.dispositions.get(index)) {
            Some(&Disposition::Render { rect, texels, .. }) =>
                ([rect[0], rect[1]], texels.map(|t| t as u32), [rect[2] / texels[0], rect[3] / texels[1]]),
            _ => { let (origin, size) = self.target_frame(target); (origin, size, [1.0; 2]) }
        }
    }

    pub(in crate::render) fn encode_layers_timed(&self, encoder: &mut wgpu::CommandEncoder, timestamps: Option<&wgpu::RenderPassTimestampWrites<'_>>, hook: &mut EffectBackdropHook<'_>) {
        self.flush_uploads(encoder);
        let mut first = true;
        for (index, l) in self.layers.plan.iter().enumerate().rev() {
            let Some(Disposition::Render { texels, .. }) = self.layers.planner.dispositions.get(index).copied() else { continue };
            let Some(target) = &self.layers.targets[index] else { continue };
            let draw_view = target.shader.as_ref().filter(|s| s.active()).map_or(&target.view, |s| &s.view);
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("isolated group"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: draw_view, depth_slice: None, resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT), store: wgpu::StoreOp::Store },
                })], depth_stencil_attachment: None,
                timestamp_writes: if first { timestamps.map(|t| wgpu::RenderPassTimestampWrites {
                    query_set: t.query_set, beginning_of_pass_write_index: t.beginning_of_pass_write_index,
                    end_of_pass_write_index: None,
                }) } else { None },
                occlusion_query_set: None, multiview_mask: None,
            }).forget_lifetime();
            first = false;
            pass.set_viewport(0.0, 0.0, texels[0], texels[1], 0.0, 1.0);
            let mut active = ActivePass::owned(pass, encoder, draw_view);
            self.draw_layer_range(&mut active, FORMAT, l.begin + 1..l.end, Some(index), hook);
            drop(active);
            // A shader that reads its backdrop runs when the layer composites
            // (`draw_layer_range`), and the blur over its output with it.
            if target.shader.as_ref().is_some_and(|s| s.active() && s.deferred) { continue; }
            self.finish_target(encoder, target);
        }
    }

    /// Runs the shader and then the blur over a target whose subtree has drawn.
    fn finish_target(&self, encoder: &mut wgpu::CommandEncoder, target: &Target) {
        if let Some(shader) = target.shader.as_ref().filter(|s| s.active()) {
            self.layers.element_shaders.as_ref().unwrap().encode(encoder, shader, &target.view);
        }
        if let Some(blur) = &target.blur {
            self.layers.blur.as_ref().unwrap().encode(encoder, blur, &target.view);
        }
    }

    pub(in crate::render) fn draw_layer_range(&self, pass: &mut ActivePass<'_, '_>, format: wgpu::TextureFormat, range: Range<u32>, target: Option<usize>, hook: &mut EffectBackdropHook<'_>) {
        let mut cursor = range.start;
        for (index, l) in self.layers.plan.iter().enumerate() {
            if l.begin < cursor || l.begin >= range.end { continue; }
            assert!(l.end < range.end, "draw_range must not split a layer scope");
            self.draw_plain(pass, format, cursor..l.begin, target, true, hook);
            let disposition = self.layers.planner.dispositions.get(index).copied().unwrap_or(Disposition::Skip);
            let ran = |pass: &mut ActivePass<'_, '_>, t: &Target| match t.shader.as_ref().filter(|s| s.active() && s.deferred && matches!(disposition, Disposition::Render { .. })) {
                Some(s) => pass.interrupt(target.is_some(), self.target_frame(target).1, |encoder, below| {
                    s.copy_backdrop(encoder, below) && { self.finish_target(encoder, t); true }
                }) == Some(true),
                None => true,
            };
            if let (Disposition::Render { .. } | Disposition::Cached { .. }, Some(t)) = (disposition, &self.layers.targets[index])
                && ran(pass, t) {
                let pipeline = if l.cut {
                    self.layers.cut.pipeline().expect("a planned cut has its pipeline")
                } else if self.layer_blend(target) == Blend::PlusLighter {
                    &self.layers.additive.as_ref().expect("prepared dissolve").1
                } else if let Some(at) = target && self.below_size(at) {
                    self.draw_pipeline(format, target)
                } else { &self.layers.pipelines.iter().find(|(f, _)| *f == format).expect("Renderer::add_format first").1 };
                pass.set_pipeline(pipeline);
                if let Some(properties) = &self.springs { pass.set_bind_group(1, &properties.group, &[]); }
                pass.set_bind_group(0, &t.composite, &[]);
                pass.set_vertex_buffer(0, t.quad.slice(..));
                pass.draw(0..4, 0..1);
            } else if disposition == Disposition::Inline {
                // An opaque group that needs no target, or any group while layers can't isolate
                // (`breaker`).
                if l.clip != NO_CLIP {
                    let (origin, size, texel) = self.target_texels(target);
                    // A pixel of a smaller target is in when its centre is, as its contents are sampled.
                    let edge = |v: f32, o: f32, t: f32, max: u32| ((v - o) / t).round().clamp(0.0, max as f32) as u32;
                    let (mut x0, mut y0) = (edge(l.clip[0].floor(), origin[0], texel[0], size[0]), edge(l.clip[1].floor(), origin[1], texel[1], size[1]));
                    let (mut x1, mut y1) = (edge(l.clip[2].ceil(), origin[0], texel[0], size[0]), edge(l.clip[3].ceil(), origin[1], texel[1], size[1]));
                    // Inside an enclosing inline clip: both apply.
                    let outer = pass.scissor();
                    if let Some([ox, oy, ow, oh]) = outer {
                        (x0, y0, x1, y1) = (x0.max(ox), y0.max(oy), x1.min(ox + ow), y1.min(oy + oh));
                    }
                    if x1 > x0 && y1 > y0 {
                        pass.set_scissor(Some([x0, y0, x1 - x0, y1 - y0]), size);
                        self.draw_layer_range(pass, format, l.begin + 1..l.end, target, hook);
                        pass.set_scissor(outer, size);
                    }
                } else {
                    self.draw_layer_range(pass, format, l.begin + 1..l.end, target, hook);
                }
            }
            cursor = l.end + 1;
        }
        let include_end = range.end == self.count || self.layers.plan.iter().any(|l| l.end == range.end);
        self.draw_plain(pass, format, cursor..range.end, target, include_end, hook);
    }

    pub(in crate::render) fn validate_layer_range(&self, range: &Range<u32>) {
        for l in &self.layers.plan {
            assert!(!(l.begin < range.start && range.start <= l.end)
                && !(l.begin < range.end && range.end <= l.end), "draw_range must not split a layer scope");
        }
    }

    fn draw_plain(&self, pass: &mut ActivePass<'_, '_>, format: wgpu::TextureFormat, range: Range<u32>, target: Option<usize>, include_end: bool, hook: &mut EffectBackdropHook<'_>) {
        let mut cursor = range.start;
        if let Some(s) = &self.surfaces {
            for index in 0..s.len() {
                let before = s.before_instance(index);
                if before < range.start || before > range.end || (before == range.end && !include_end) { continue; }
                self.draw_with_effects(pass, format, cursor..before, target, hook);
                // Only the window's own pass can punch a video's place out for its layer.
                match target {
                    None => s.draw_main(pass, index, format, self.layer_blend(target)),
                    Some(_) => s.draw_isolated(pass, index, format, self.layer_blend(target)),
                }
                cursor = before;
            }
        }
        self.draw_with_effects(pass, format, cursor..range.end, target, hook);
    }
}
