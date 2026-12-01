//! `El::destination_out`'s composite: the layer's quad through the uber shader, blended so its
//! parent keeps only what the layer leaves clear. Built the first time a frame needs it and
//! checked like the other lazy pipelines (`breaker`): one the device refuses draws no cut.
use super::*;
use super::super::breaker::{self, Event, Health};
use crate::machine::Seq;

/// Porter-Duff destination-out: the source adds nothing, and the destination keeps one minus
/// the source's alpha.
const BLEND: wgpu::BlendComponent = wgpu::BlendComponent {
    src_factor: wgpu::BlendFactor::Zero,
    dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
    operation: wgpu::BlendOperation::Add,
};

#[derive(Default)]
pub(in crate::render) struct Cut {
    health: Health,
    seq: Seq,
    pipeline: Option<wgpu::RenderPipeline>,
}

impl Cut {
    pub(in crate::render) fn pipeline(&self) -> Option<&wgpu::RenderPipeline> {
        self.pipeline.as_ref().filter(|_| self.health.working())
    }

    /// The uber shader changed: the pipeline is built again when a frame next needs it.
    pub(in crate::render) fn shader_changed(&mut self) {
        if self.health.step(&mut self.seq, Event::ShaderChanged).into_iter().any(|e| e == breaker::Effect::Drop) {
            self.pipeline = None;
        }
    }
}

/// Plans every cut hidden, so each parent stays as it drew.
pub(super) fn hide(plan: &mut [Layer]) {
    for l in plan.iter_mut().filter(|l| l.cut) { l.planned = Planned::Hidden; }
}

impl Renderer {
    /// Whether destination-out composites can draw now, building their pipeline the first time.
    pub(super) fn cut_ready(&mut self, device: &wgpu::Device) -> bool {
        let mut events = vec![self.layers.cut.health.answered().unwrap_or(Event::Wanted)];
        while let Some(event) = events.pop() {
            for effect in self.layers.cut.health.step(&mut self.layers.cut.seq, event) {
                match effect {
                    breaker::Effect::Build => {
                        let mut built = None;
                        let build = || built = Some(Self::pipeline_with(device, &self.layout, &self.shader, FORMAT, "vs",
                            "destination-out composite", wgpu::BlendState { color: BLEND, alpha: BLEND }));
                        #[cfg(target_arch = "wasm32")]
                        let verdict = breaker::checked(device, &self.uber_check_wake, build);
                        #[cfg(not(target_arch = "wasm32"))]
                        let verdict = breaker::checked(device, build);
                        self.layers.cut.pipeline = built;
                        events.push(Event::Built(verdict));
                    }
                    breaker::Effect::Drop => self.layers.cut.pipeline = None,
                    breaker::Effect::Report(why) => eprintln!("rune: a pipeline the GPU refused ({why}); destination-out layers draw nothing"),
                }
            }
        }
        self.layers.cut.health.working()
    }
}
