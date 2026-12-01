//! Element shader layers (`El::shader`): the layer's subtree draws into an input texture of its
//! own, and the app's WGSL reads it there and writes the layer, so its composite stays as it is.
use std::collections::HashMap;
use std::sync::Arc;

use bytemuck::{Pod, Zeroable};

use super::breaker::{self, Event, Health};
use crate::machine::Seq;
use super::layers::FORMAT;
use crate::el::shader::{Program, SHADER_PARAMS};

/// What one element asked of a shader layer this frame (`PaintState::shaders`). A layer record
/// names it by `border[0]`, its index plus one.
#[derive(Clone)]
pub(crate) struct ShaderDraw {
    pub program: Arc<Program>,
    /// The element's rect, device pixels in the layer's window space.
    pub rect: [f32; 4],
    pub scale: f32,
    pub time: f32,
    pub params: [f32; SHADER_PARAMS],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Uniforms {
    size: [f32; 2],
    origin: [f32; 2],
    resolution: [f32; 2],
    scale: f32,
    time: f32,
    params: [f32; SHADER_PARAMS],
    /// 1 when the layer holds sRGB-encoded colour (`Renderer::srgb_blend`), 0 for linear.
    encoded: f32,
    pad: f32,
    /// The drawn part of the input, which is a pooled texture and may be larger.
    drawn: [f32; 2],
}

const _: () = assert!(std::mem::size_of::<Uniforms>() == 112);

const PRELUDE: &str = r"
struct Layer {
    size: vec2<f32>,
    origin: vec2<f32>,
    resolution: vec2<f32>,
    scale: f32,
    time: f32,
    params: array<vec4<f32>, 4>,
    encoded: f32,
    drawn: vec2<f32>,
}
@group(0) @binding(0) var<uniform> layer: Layer;
@group(0) @binding(1) var layer_content: texture_2d<f32>;
@group(0) @binding(2) var layer_sampler: sampler;
@group(0) @binding(3) var layer_image: texture_2d<f32>;

fn layer_encode1(c: f32) -> f32 { return select(1.055 * pow(c, 1.0 / 2.4) - 0.055, c * 12.92, c <= 0.0031308); }
fn layer_decode1(c: f32) -> f32 { return select(pow((c + 0.055) / 1.055, 2.4), c / 12.92, c <= 0.04045); }
fn encode(c: vec4<f32>) -> vec4<f32> {
    if c.a <= 0.0 { return vec4<f32>(0.0); }
    let s = clamp(c.rgb / c.a, vec3<f32>(0.0), vec3<f32>(1.0));
    return vec4<f32>(vec3<f32>(layer_encode1(s.r), layer_encode1(s.g), layer_encode1(s.b)) * c.a, c.a);
}
fn decode(c: vec4<f32>) -> vec4<f32> {
    if c.a <= 0.0 { return vec4<f32>(0.0); }
    let s = clamp(c.rgb / c.a, vec3<f32>(0.0), vec3<f32>(1.0));
    return vec4<f32>(vec3<f32>(layer_decode1(s.r), layer_decode1(s.g), layer_decode1(s.b)) * c.a, c.a);
}
fn layer_texel(uv: vec2<f32>) -> vec4<f32> {
    let lo = max(layer.origin, vec2<f32>(0.0)) + 0.5;
    let hi = min(layer.origin + layer.size, layer.drawn) - 0.5;
    let p = clamp(layer.origin + uv * layer.size, lo, hi);
    return textureSampleLevel(layer_content, layer_sampler, p / layer.resolution, 0.0);
}
fn content(uv: vec2<f32>) -> vec4<f32> {
    let c = layer_texel(uv);
    if layer.encoded > 0.5 { return c; }
    return encode(c);
}
fn content_linear(uv: vec2<f32>) -> vec4<f32> {
    let c = layer_texel(uv);
    if layer.encoded > 0.5 { return decode(c); }
    return c;
}
fn image(uv: vec2<f32>) -> vec4<f32> { return textureSampleLevel(layer_image, layer_sampler, uv, 0.0); }

@vertex
fn layer_vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    let p = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    return vec4<f32>(p * 2.0 - 1.0, 0.0, 1.0);
}
";

const ENTRY: &str = r"
override LINEAR_OUTPUT: bool = false;
@fragment
fn layer_fs(@builtin(position) p: vec4<f32>) -> @location(0) vec4<f32> {
    let px = p.xy - layer.origin;
    let out = effect(px / layer.size, px);
    let encoded = layer.encoded > 0.5;
    if LINEAR_OUTPUT { return select(out, encode(out), encoded); }
    return select(decode(out), out, encoded);
}
";

/// The full module an app's shader builds into.
pub(crate) fn module_source(program: &Program) -> String {
    format!("{PRELUDE}\n{}\n{ENTRY}", program.wgsl)
}

struct Built {
    pipeline: wgpu::RenderPipeline,
    image: wgpu::TextureView,
}

#[derive(Default)]
struct Slot {
    health: Health,
    built: Option<Built>,
    /// The last `Programs::frame` a layer asked for it.
    used: u64,
}

/// Each program's pipeline, built the first time a layer needs it and checked like the
/// renderer's other lazy pipelines (`breaker`): one the device refuses draws its layers plain.
#[derive(Default)]
pub(super) struct Programs {
    slots: HashMap<u64, Slot>,
    seq: Seq,
    shared: Option<(wgpu::BindGroupLayout, wgpu::Sampler, wgpu::TextureView)>,
    software: Option<bool>,
    frame: u64,
}

/// A layer target's input, the texture its subtree draws into, and the bindings the shader reads
/// it through.
pub(super) struct Scratch {
    input: wgpu::Texture,
    pub view: wgpu::TextureView,
    /// A blurred layer blurs in its own target, so its content is copied into the input.
    pub blurred: bool,
    uniforms: wgpu::Buffer,
    bind: wgpu::BindGroup,
    program: u64,
    pipeline: wgpu::RenderPipeline,
    /// The layer's size this frame, in device pixels.
    size: [u32; 2],
}

impl Scratch {
    pub fn bytes(&self) -> u64 {
        u64::from(self.input.width()) * u64::from(self.input.height()) * u64::from(self.input.format().block_copy_size(None).unwrap_or(8))
    }

    pub fn format(&self) -> wgpu::TextureFormat { self.input.format() }
}

/// The input's format. sRGB-encoded content is 8 bits a channel, as Skia's layers hold it, and
/// linear content is stored sRGB-encoded in 8 bits. A wide or float surface, and a blurred layer,
/// whose content is copied from its target, keep the target's format.
pub(super) fn input_format(surface: wgpu::TextureFormat, encoded: bool, blurred: bool) -> wgpu::TextureFormat {
    use wgpu::TextureFormat as F;
    if blurred || !matches!(surface, F::Bgra8Unorm | F::Bgra8UnormSrgb | F::Rgba8Unorm | F::Rgba8UnormSrgb) {
        FORMAT
    } else if encoded {
        F::Rgba8Unorm
    } else {
        F::Rgba8UnormSrgb
    }
}

impl Programs {
    /// Starts a frame: programs no layer asked for in the last one are let go.
    pub fn begin(&mut self) {
        let last = self.frame;
        self.slots.retain(|_, s| s.used >= last || matches!(s.health, Health::Broken));
        self.frame += 1;
    }

    /// Whether `program` can draw on `device` now, building it the first time.
    pub fn ready(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, #[cfg(target_arch = "wasm32")] wake: &super::shader_check::WakeSlot, program: &Program) -> bool {
        let software = *self.software.get_or_insert_with(|| device.adapter_info().device_type == wgpu::DeviceType::Cpu);
        if software { return false; }
        let frame = self.frame;
        let slot = self.slots.entry(program.id).or_default();
        slot.used = frame;
        let mut events = vec![slot.health.answered().unwrap_or(Event::Wanted)];
        while let Some(event) = events.pop() {
            for effect in slot.health.step(&mut self.seq, event) {
                match effect {
                    breaker::Effect::Build => {
                        let shared = self.shared.get_or_insert_with(|| shared(device, queue));
                        let mut built = None;
                        let build = || built = Some(build(device, queue, shared, program));
                        #[cfg(target_arch = "wasm32")]
                        let verdict = breaker::checked(device, wake, build);
                        #[cfg(not(target_arch = "wasm32"))]
                        let verdict = breaker::checked(device, build);
                        slot.built = built;
                        events.push(Event::Built(verdict));
                    }
                    breaker::Effect::Drop => slot.built = None,
                    breaker::Effect::Report(why) => eprintln!("rune: a layer shader the GPU refused ({why}); its layers draw without it"),
                }
            }
        }
        slot.health.working()
    }

    /// Whether a check is waiting on the browser.
    pub fn checking(&self) -> bool { self.slots.values().any(|s| matches!(s.health, Health::Checking { .. })) }

    /// Readies `scratch` for `draw` over `target`, whose drawn area is `rect`. False when the
    /// program isn't ready, so the layer draws plain.
    pub fn prepare(&self, device: &wgpu::Device, staging: &rune_staging::Staging, scratch: &mut Option<Scratch>,
        (target, rect): (&wgpu::Texture, [f32; 4]), draw: &ShaderDraw, encoded: bool, (surface, blurred): (wgpu::TextureFormat, bool)) -> bool {
        let format = input_format(surface, encoded, blurred);
        let (Some(slot), Some((layout, sampler, _))) = (self.slots.get(&draw.program.id), &self.shared) else { return false };
        let Some(built) = slot.built.as_ref().filter(|_| slot.health.working()) else { return false };
        let fits = scratch.as_ref().is_some_and(|s| s.input.size() == target.size() && s.program == draw.program.id && s.input.format() == format);
        if !fits {
            let input = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("layer shader input"), size: target.size(), mip_level_count: 1, sample_count: 1,
                dimension: wgpu::TextureDimension::D2, format,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::TEXTURE_BINDING, view_formats: &[],
            });
            let uniforms = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("layer shader uniforms"), size: std::mem::size_of::<Uniforms>() as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false,
            });
            let view = input.create_view(&Default::default());
            let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("layer shader inputs"), layout,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: uniforms.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&view) },
                    wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(sampler) },
                    wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::TextureView(&built.image) },
                ],
            });
            *scratch = Some(Scratch { input, view, blurred, uniforms, bind, program: draw.program.id, pipeline: built.pipeline.clone(), size: [0; 2] });
        }
        let Some(s) = scratch.as_mut() else { return false };
        s.blurred = blurred;
        s.size = [rect[2] as u32, rect[3] as u32];
        let u = Uniforms {
            size: [draw.rect[2], draw.rect[3]],
            origin: [draw.rect[0] - rect[0], draw.rect[1] - rect[1]],
            resolution: [target.width() as f32, target.height() as f32],
            scale: draw.scale, time: draw.time, params: draw.params,
            encoded: if encoded { 1.0 } else { 0.0 }, pad: 0.0, drawn: [rect[2], rect[3]],
        };
        staging.write_buffer(&s.uniforms, 0, bytemuck::bytes_of(&u));
        true
    }
}

/// Runs the shader over the layer's drawn content into `view`, its target.
pub(super) fn encode(encoder: &mut wgpu::CommandEncoder, s: &Scratch, target: &wgpu::Texture, view: &wgpu::TextureView) {
    let [w, h] = s.size;
    if w == 0 || h == 0 { return; }
    if s.blurred {
        let extent = wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 };
        encoder.copy_texture_to_texture(target.as_image_copy(), s.input.as_image_copy(), extent);
    }
    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("layer shader"),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment { view, depth_slice: None, resolve_target: None,
            ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store } })],
        ..Default::default()
    });
    pass.set_viewport(0.0, 0.0, w as f32, h as f32, 0.0, 1.0);
    pass.set_pipeline(&s.pipeline);
    pass.set_bind_group(0, &s.bind, &[]);
    pass.draw(0..3, 0..1);
}

fn shared(device: &wgpu::Device, queue: &wgpu::Queue) -> (wgpu::BindGroupLayout, wgpu::Sampler, wgpu::TextureView) {
    let texture = |binding| wgpu::BindGroupLayoutEntry { binding, visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true },
            view_dimension: wgpu::TextureViewDimension::D2, multisampled: false }, count: None };
    let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("layer shader inputs"), entries: &[
            wgpu::BindGroupLayoutEntry { binding: 0, visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None }, count: None },
            texture(1),
            wgpu::BindGroupLayoutEntry { binding: 2, visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering), count: None },
            texture(3),
        ],
    });
    let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
        label: Some("layer shader linear"), mag_filter: wgpu::FilterMode::Linear, min_filter: wgpu::FilterMode::Linear,
        ..Default::default()
    });
    let none = image(device, queue, 1, 1, &[0; 4]);
    (layout, sampler, none)
}

fn image(device: &wgpu::Device, queue: &wgpu::Queue, width: u32, height: u32, rgba: &[u8]) -> wgpu::TextureView {
    use wgpu::util::DeviceExt;
    let texture = device.create_texture_with_data(queue, &wgpu::TextureDescriptor {
        label: Some("layer shader image"), size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
        mip_level_count: 1, sample_count: 1, dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm, usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    }, wgpu::util::TextureDataOrder::LayerMajor, rgba);
    texture.create_view(&Default::default())
}

fn build(device: &wgpu::Device, queue: &wgpu::Queue, (layout, _, none): &(wgpu::BindGroupLayout, wgpu::Sampler, wgpu::TextureView), program: &Program) -> Built {
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("layer shader"), source: wgpu::ShaderSource::Wgsl(module_source(program).into()),
    });
    let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("layer shader"), bind_group_layouts: &[Some(layout)], immediate_size: 0,
    });
    let constants = [("LINEAR_OUTPUT", if program.linear_output { 1.0 } else { 0.0 })];
    let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("layer shader"), layout: Some(&pipeline_layout),
        vertex: wgpu::VertexState { module: &module, entry_point: Some("layer_vs"), compilation_options: Default::default(), buffers: &[] },
        primitive: Default::default(), depth_stencil: None, multisample: Default::default(),
        fragment: Some(wgpu::FragmentState { module: &module, entry_point: Some("layer_fs"),
            compilation_options: wgpu::PipelineCompilationOptions { constants: &constants, ..Default::default() },
            targets: &[Some(wgpu::ColorTargetState { format: FORMAT, blend: None, write_mask: wgpu::ColorWrites::ALL })] }),
        multiview_mask: None, cache: None,
    });
    let image = program.image.as_ref().map_or_else(|| none.clone(), |(w, h, rgba)| image(device, queue, *w, *h, rgba));
    Built { pipeline, image }
}

impl super::Renderer {
    /// The `El::shader` uses the next `prepare` draws (`PaintState::shaders`), in the order the
    /// layer records name them.
    pub(crate) fn prepare_shaders(&mut self, draws: &[ShaderDraw]) {
        self.layers.draws.clear();
        self.layers.draws.extend_from_slice(draws);
    }

    /// Builds, or checks on, the program of `Layers::draws[at]`.
    pub(super) fn ready_layer_shader(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, at: u32) {
        {
            let Some(draw) = self.layers.draws.get(at as usize) else { return };
            let program = draw.program.clone();
            #[cfg(target_arch = "wasm32")]
            self.layers.shaders.ready(device, queue, &self.uber_check_wake, &program);
            #[cfg(not(target_arch = "wasm32"))]
            self.layers.shaders.ready(device, queue, &program);
        }
    }
}
