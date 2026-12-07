//! GPU pipeline cache, uniform ABI, and offscreen scratch pass for per-element custom WGSL
//! fragment shaders (`El::shader`).
use std::mem::{offset_of, size_of};
use std::num::NonZeroU64;

use bytemuck::{Pod, Zeroable};

use crate::el::{ShaderImage, ShaderSpec};

#[cfg(test)]
#[path = "element_shader_tests.rs"]
mod tests;

/// Sentinel placed in `Instance::params[3]` on a `Kind::Layer` marker that carries a custom
/// element shader (distinct from `0.0` plain layers and `1.0` `El::cache` layers).
pub(crate) const LAYER_SHADER_PARAM: f32 = 2.0;

/// Maximum number of compiled element-shader pipelines retained in the per-renderer LRU cache.
pub(crate) const MAX_SHADER_PIPELINES: usize = 64;

/// Maximum number of uploaded shader images retained in the per-renderer LRU cache.
const MAX_SHADER_IMAGES: usize = 16;

/// WGSL prelude prepended before every caller-supplied element fragment shader.
pub const ELEMENT_SHADER_PRELUDE_WGSL: &str = r#"
struct RuneShaderUniforms {
    size: vec2<f32>,
    pixel_size: vec2<f32>,
    layer_offset: vec2<f32>,
    layer_size: vec2<f32>,
    scale: f32,
    time: f32,
    param_count: u32,
    srgb_blend: u32,
    params: array<vec4<f32>, 16>,
    backdrop: vec4<f32>,
};

struct RuneShaderIn {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@group(0) @binding(0) var t_src: texture_2d<f32>;
@group(0) @binding(1) var s_src: sampler;
@group(0) @binding(2) var<uniform> u_rune: RuneShaderUniforms;
@group(0) @binding(3) var t_image: texture_2d<f32>;
@group(0) @binding(4) var t_backdrop: texture_2d<f32>;

@vertex
fn rune_vs_main(@builtin(vertex_index) vi: u32) -> RuneShaderIn {
    let x = f32((vi << 1u) & 2u);
    let y = f32(vi & 2u);
    let layer_uv = vec2<f32>(x, 1.0 - y);
    let el_px = layer_uv * u_rune.layer_size + u_rune.layer_offset;
    let safe_size = max(u_rune.pixel_size, vec2<f32>(1.0));
    var out: RuneShaderIn;
    out.pos = vec4<f32>(x * 2.0 - 1.0, y * 2.0 - 1.0, 0.0, 1.0);
    out.uv = el_px / safe_size;
    return out;
}

fn rune_src_uv(uv: vec2<f32>) -> vec2<f32> {
    let tex_px = uv * u_rune.pixel_size - u_rune.layer_offset;
    let max_px = max(u_rune.layer_size - vec2<f32>(0.5), vec2<f32>(0.5));
    let clamped = clamp(tex_px, vec2<f32>(0.5), max_px);
    return clamped / vec2<f32>(textureDimensions(t_src));
}

fn rune_sample(uv: vec2<f32>) -> vec4<f32> {
    let tex_px = uv * u_rune.pixel_size - u_rune.layer_offset;
    if (tex_px.x < 0.0 || tex_px.y < 0.0 || tex_px.x > u_rune.layer_size.x || tex_px.y > u_rune.layer_size.y) {
        return vec4<f32>(0.0);
    }
    return textureSampleLevel(t_src, s_src, rune_src_uv(uv), 0.0);
}

fn rune_linear_to_srgb(x: vec3<f32>) -> vec3<f32> {
    let v = clamp(x, vec3<f32>(0.0), vec3<f32>(1.0));
    return select(1.055 * pow(v, vec3<f32>(1.0 / 2.4)) - 0.055, v * 12.92, v <= vec3<f32>(0.0031308));
}

fn rune_srgb_to_linear(x: vec3<f32>) -> vec3<f32> {
    let v = clamp(x, vec3<f32>(0.0), vec3<f32>(1.0));
    return select(pow((v + 0.055) / 1.055, vec3<f32>(2.4)), v / 12.92, v <= vec3<f32>(0.04045));
}

fn rune_to_srgb(c: vec4<f32>) -> vec4<f32> {
    if (c.a <= 0.0) {
        return vec4<f32>(0.0);
    }
    let straight = c.rgb / c.a;
    if (u_rune.srgb_blend != 0u) {
        return vec4<f32>(straight, c.a);
    }
    return vec4<f32>(rune_linear_to_srgb(straight), c.a);
}

fn rune_from_srgb(c: vec4<f32>) -> vec4<f32> {
    let a = clamp(c.a, 0.0, 1.0);
    if (u_rune.srgb_blend != 0u) {
        return vec4<f32>(clamp(c.rgb, vec3<f32>(0.0), vec3<f32>(1.0)) * a, a);
    }
    return vec4<f32>(rune_srgb_to_linear(c.rgb) * a, a);
}

fn rune_sample_srgb(uv: vec2<f32>) -> vec4<f32> {
    return rune_to_srgb(rune_sample(uv));
}

fn rune_image(uv: vec2<f32>) -> vec4<f32> {
    return textureSampleLevel(t_image, s_src, uv, 0.0);
}

fn rune_backdrop(uv: vec2<f32>) -> vec4<f32> {
    let p = uv * u_rune.pixel_size - u_rune.layer_offset;
    if (any(p < u_rune.backdrop.xy) || any(p >= u_rune.backdrop.zw)) {
        return vec4<f32>(0.0);
    }
    let q = clamp(p, u_rune.backdrop.xy + vec2<f32>(0.5), u_rune.backdrop.zw - vec2<f32>(0.5));
    return textureSampleLevel(t_backdrop, s_src, q / vec2<f32>(textureDimensions(t_backdrop)), 0.0);
}

fn rune_param(index: u32) -> f32 {
    let clamped = min(index, 63u);
    let v = u_rune.params[clamped >> 2u];
    let lane = clamped & 3u;
    if (lane == 0u) { return v.x; }
    if (lane == 1u) { return v.y; }
    if (lane == 2u) { return v.z; }
    return v.w;
}
"#;

/// Uniform buffer ABI matching `RuneShaderUniforms` in [`ELEMENT_SHADER_PRELUDE_WGSL`].
#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub(crate) struct UniformBlock {
    pub(crate) size: [f32; 2],
    pub(crate) pixel_size: [f32; 2],
    pub(crate) layer_offset: [f32; 2],
    pub(crate) layer_size: [f32; 2],
    pub(crate) scale: f32,
    pub(crate) time: f32,
    pub(crate) param_count: u32,
    pub(crate) srgb_blend: u32,
    pub(crate) params: [[f32; 4]; 16],
    /// The texels `[x0, y0, x1, y1)` of `t_backdrop` that hold what is behind the layer.
    pub(crate) backdrop: [f32; 4],
}

const _: () = {
    assert!(size_of::<UniformBlock>() == 320);
    assert!(offset_of!(UniformBlock, backdrop) == 304);
    assert!(offset_of!(UniformBlock, size) == 0);
    assert!(offset_of!(UniformBlock, pixel_size) == 8);
    assert!(offset_of!(UniformBlock, layer_offset) == 16);
    assert!(offset_of!(UniformBlock, layer_size) == 24);
    assert!(offset_of!(UniformBlock, scale) == 32);
    assert!(offset_of!(UniformBlock, time) == 36);
    assert!(offset_of!(UniformBlock, param_count) == 40);
    assert!(offset_of!(UniformBlock, params) == 48);
};

/// Resolved per-frame draw descriptor emitted by `RuntimeCore` for one `El::shader` layer.
#[derive(Clone, Debug)]
pub(crate) struct ElementShaderDraw {
    /// Index of the owning `Kind::Layer` instance in `RuntimeCore::instances`.
    pub(crate) layer_instance: u32,
    /// Content-addressed WGSL fragment shader specification.
    pub(crate) spec: ShaderSpec,
    /// Logical element size in points `[width, height]`.
    pub(crate) logical_size: [f32; 2],
    /// Element's own rect in window device pixels `[x, y, width, height]`.
    pub(crate) element_rect: [f32; 4],
    /// Effective device scale factor (device pixels per logical point).
    pub(crate) scale: f32,
    /// Elapsed runtime seconds when opt-in clock is enabled; `0.0` otherwise.
    pub(crate) time: f32,
    /// Resolved caller uniform scalars packed into 16 x `vec4<f32>`.
    pub(crate) params: [[f32; 4]; 16],
    /// Active `f32` scalar count (`0..=64`).
    pub(crate) param_count: u32,
    /// Image the shader reads with `rune_image`.
    pub(crate) image: Option<ShaderImage>,
    /// The shader reads its backdrop, so it runs when the layer composites.
    pub(crate) backdrop: bool,
    /// The layer is bounded by its clip ([`crate::ElementShader::bounded_by_clip`]).
    pub(crate) bounded_by_clip: bool,
    /// Bitwise hash of shader identity and all resolved uniform inputs, packed into the
    /// `Kind::Layer` marker's `uv` field so `Damage::plan` detects uniform/time updates.
    pub(crate) state_hash: u64,
}

impl ElementShaderDraw {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn new(
        layer_instance: u32,
        spec: ShaderSpec,
        logical_size: [f32; 2],
        element_rect: [f32; 4],
        scale: f32,
        time: f32,
        params: [[f32; 4]; 16],
        param_count: u32,
    ) -> Self {
        let state_hash = hash_draw_state(
            spec.content_hash(),
            logical_size,
            element_rect,
            scale,
            time,
            &params,
            param_count,
        );
        Self {
            layer_instance,
            spec,
            logical_size,
            element_rect,
            scale,
            time,
            params,
            param_count,
            image: None,
            backdrop: false,
            bounded_by_clip: false,
            state_hash,
        }
    }

    /// Adds the shader's image and whether it reads its backdrop.
    pub(crate) fn inputs(mut self, image: Option<ShaderImage>, backdrop: bool) -> Self {
        use std::hash::Hasher;
        let mut h = rune_motion::Fx::default();
        h.write_u64(self.state_hash);
        h.write_u64(image.as_ref().map_or(0, ShaderImage::content_hash));
        h.write_u8(u8::from(backdrop));
        self.state_hash = h.finish();
        self.image = image;
        self.backdrop = backdrop;
        self
    }

    /// Bounds the layer by its clip ([`crate::ElementShader::bounded_by_clip`]).
    pub(crate) fn bounded_by_clip(mut self, bounded: bool) -> Self {
        use std::hash::Hasher;
        let mut h = rune_motion::Fx::default();
        h.write_u64(self.state_hash);
        h.write_u8(u8::from(bounded));
        self.state_hash = h.finish();
        self.bounded_by_clip = bounded;
        self
    }

    /// `texel` is the window pixels one pixel of the layer's target covers. Every pixel measure,
    /// `scale` included, is in the target's pixels, so a shader sees a smaller target as the same
    /// element at a lower scale.
    pub(crate) fn uniform_block(&self, layer_rect: [f32; 4], texel: [f32; 2], srgb_blend: bool, backdrop: [f32; 4]) -> UniformBlock {
        UniformBlock {
            size: self.logical_size,
            pixel_size: [(self.element_rect[2] / texel[0]).max(1.0), (self.element_rect[3] / texel[1]).max(1.0)],
            layer_offset: [
                (layer_rect[0] - self.element_rect[0]) / texel[0],
                (layer_rect[1] - self.element_rect[1]) / texel[1],
            ],
            layer_size: [(layer_rect[2] / texel[0]).max(1.0), (layer_rect[3] / texel[1]).max(1.0)],
            scale: self.scale * 2.0 / (texel[0] + texel[1]),
            time: self.time,
            param_count: self.param_count,
            srgb_blend: u32::from(srgb_blend),
            params: self.params,
            backdrop,
        }
    }
}

fn hash_draw_state(
    spec_hash: u64,
    logical_size: [f32; 2],
    element_rect: [f32; 4],
    scale: f32,
    time: f32,
    params: &[[f32; 4]; 16],
    param_count: u32,
) -> u64 {
    use std::hash::Hasher;
    let mut h = rune_motion::Fx::default();
    h.write_u64(spec_hash);
    for v in logical_size { h.write_u32(v.to_bits()); }
    for v in element_rect { h.write_u32(v.to_bits()); }
    h.write_u32(scale.to_bits());
    h.write_u32(time.to_bits());
    h.write_u32(param_count);
    let active_vecs = (param_count as usize).div_ceil(4).min(16);
    for v in &params[..active_vecs] {
        for lane in v {
            h.write_u32(lane.to_bits());
        }
    }
    h.finish()
}

enum CompileState {
    Working(wgpu::RenderPipeline),
    Broken,
    #[cfg(target_arch = "wasm32")]
    Checking {
        pipeline: wgpu::RenderPipeline,
        answer: super::shader_check::Answer,
    },
}

struct CacheEntry {
    hash: u64,
    last_used: u64,
    state: CompileState,
}

struct ImageEntry {
    hash: u64,
    last_used: u64,
    view: wgpu::TextureView,
}

/// Bounded LRU pipeline cache for custom per-element WGSL fragment shaders.
pub(super) struct Cache {
    bind_layout: wgpu::BindGroupLayout,
    pipeline_layout: wgpu::PipelineLayout,
    sampler: wgpu::Sampler,
    entries: Vec<CacheEntry>,
    stamp: u64,
    images: Vec<ImageEntry>,
    /// A transparent 1x1 texture bound where a shader has no image or backdrop.
    none: wgpu::TextureView,
}

impl Cache {
    pub(super) fn new(device: &wgpu::Device) -> Self {
        let bind_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("element shader inputs"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: NonZeroU64::new(size_of::<UniformBlock>() as u64),
                    },
                    count: None,
                },
                texture_entry(3),
                texture_entry(4),
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("element shader"),
            bind_group_layouts: &[Some(&bind_layout)],
            immediate_size: 0,
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("element shader sampler"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            ..Default::default()
        });
        // New textures read as zero, so this one is transparent without an upload.
        let none = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("element shader no input"),
            size: wgpu::Extent3d { width: 1, height: 1, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        }).create_view(&Default::default());
        Self {
            bind_layout,
            pipeline_layout,
            sampler,
            entries: Vec::new(),
            stamp: 0,
            images: Vec::new(),
            none,
        }
    }

    /// The uploaded texture for `image`, uploading it on first use. `None` when its bytes don't
    /// match its size or it is larger than the device takes.
    fn image(&mut self, device: &wgpu::Device, staging: &rune_staging::Staging, image: &ShaderImage) -> Option<wgpu::TextureView> {
        self.stamp = self.stamp.wrapping_add(1);
        let (hash, stamp) = (image.content_hash(), self.stamp);
        if let Some(entry) = self.images.iter_mut().find(|e| e.hash == hash) {
            entry.last_used = stamp;
            return Some(entry.view.clone());
        }
        let (w, h) = (image.width(), image.height());
        let max = device.limits().max_texture_dimension_2d;
        if w == 0 || h == 0 || w > max || h > max || image.rgba().len() as u64 != u64::from(w) * u64::from(h) * 4 {
            return None;
        }
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("element shader image"),
            size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        staging.write_texture_rect(&texture, 0, 0, w, h, image.rgba());
        let view = texture.create_view(&Default::default());
        if self.images.len() >= MAX_SHADER_IMAGES
            && let Some((oldest, _)) = self.images.iter().enumerate().min_by_key(|(_, e)| e.last_used)
        {
            self.images.swap_remove(oldest);
        }
        self.images.push(ImageEntry { hash, last_used: stamp, view: view.clone() });
        Some(view)
    }

    fn bind_group(&self, device: &wgpu::Device, input: &wgpu::TextureView, uniforms: &wgpu::Buffer,
        image: &wgpu::TextureView, backdrop: &wgpu::TextureView) -> wgpu::BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("element shader bind group"),
            layout: &self.bind_layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(input) },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&self.sampler) },
                wgpu::BindGroupEntry { binding: 2, resource: uniforms.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::TextureView(image) },
                wgpu::BindGroupEntry { binding: 4, resource: wgpu::BindingResource::TextureView(backdrop) },
            ],
        })
    }

    /// Compiles or retrieves the cached pipeline for `spec`. Returns `Some(content_hash)` when
    /// validated and ready to encode, or `None` if compilation failed or is still pending on
    /// browser WebGPU (in which case the element draws unshaded).
    pub(super) fn prepare_pipeline(
        &mut self,
        device: &wgpu::Device,
        spec: &ShaderSpec,
        #[cfg(target_arch = "wasm32")] wake: &super::shader_check::WakeSlot,
    ) -> Option<u64> {
        self.poll_checks();
        self.stamp = self.stamp.wrapping_add(1);
        let stamp = self.stamp;
        let hash = spec.content_hash();

        if let Some(entry) = self.entries.iter_mut().find(|e| e.hash == hash) {
            entry.last_used = stamp;
            return matches!(entry.state, CompileState::Working(_)).then_some(hash);
        }

        if self.entries.len() >= MAX_SHADER_PIPELINES
            && let Some((oldest, _)) = self.entries.iter().enumerate().min_by_key(|(_, e)| e.last_used)
        {
            self.entries.swap_remove(oldest);
        }

        let state = compile_pipeline(
            device,
            &self.pipeline_layout,
            spec,
            #[cfg(target_arch = "wasm32")]
            wake,
        );
        let ok = matches!(state, CompileState::Working(_));
        self.entries.push(CacheEntry { hash, last_used: stamp, state });
        ok.then_some(hash)
    }

    /// Polls any async browser WebGPU validation checks, settling them into `Working` or `Broken`.
    pub(super) fn poll_checks(&mut self) -> bool {
        #[cfg(target_arch = "wasm32")]
        {
            let mut settled = false;
            for entry in &mut self.entries {
                let answer = match &entry.state {
                    CompileState::Checking { answer, .. } => {
                        answer.lock().unwrap_or_else(|e| e.into_inner()).take()
                    }
                    _ => None,
                };
                if let Some(error) = answer {
                    settled = true;
                    let prev = std::mem::replace(&mut entry.state, CompileState::Broken);
                    match (prev, error) {
                        (CompileState::Checking { pipeline, .. }, None) => {
                            entry.state = CompileState::Working(pipeline);
                        }
                        (_, Some(why)) => {
                            report_compile_error(&why);
                            entry.state = CompileState::Broken;
                        }
                        _ => {}
                    }
                }
            }
            settled
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            false
        }
    }

    pub(super) fn checking(&self) -> bool {
        #[cfg(target_arch = "wasm32")]
        {
            self.entries.iter().any(|e| matches!(e.state, CompileState::Checking { .. }))
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            false
        }
    }

    /// Allocates an offscreen input texture and uniform buffer matching `size` (the owning layer
    /// target's bucket size).
    pub(super) fn scratch(&self, device: &wgpu::Device, size: wgpu::Extent3d) -> Scratch {
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("element shader input"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: super::layers::FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let view = texture.create_view(&Default::default());
        let uniforms = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("element shader uniforms"),
            size: size_of::<UniformBlock>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bind_group = self.bind_group(device, &view, &uniforms, &self.none, &self.none);
        Scratch {
            texture,
            view,
            uniforms,
            bind_group,
            bound: (None, None),
            pipeline_hash: None,
            size: [0.0; 2],
            last_key: None,
            deferred: false,
            backdrop: None,
            region: None,
        }
    }

    /// Runs the compiled fragment shader reading `scratch.texture` (`t_src`) and writing into
    /// `destination` (the layer's composite target).
    pub(super) fn encode(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        scratch: &Scratch,
        destination: &wgpu::TextureView,
    ) {
        let Some(hash) = scratch.pipeline_hash else { return };
        let Some(CompileState::Working(pipeline)) =
            self.entries.iter().find(|e| e.hash == hash).map(|e| &e.state)
        else {
            return;
        };
        if scratch.size[0] <= 0.0 || scratch.size[1] <= 0.0 {
            return;
        }
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("element shader"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: destination,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    store: wgpu::StoreOp::Store,
                },
            })],
            ..Default::default()
        });
        pass.set_viewport(0.0, 0.0, scratch.size[0], scratch.size[1], 0.0, 1.0);
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, &scratch.bind_group, &[]);
        pass.draw(0..3, 0..1);
    }

    #[cfg(test)]
    pub(super) fn len(&self) -> usize {
        self.entries.len()
    }

    #[cfg(test)]
    pub(super) fn is_broken(&self, hash: u64) -> bool {
        self.entries
            .iter()
            .any(|e| e.hash == hash && matches!(e.state, CompileState::Broken))
    }
}

/// Per-target input texture and uniform buffer for an active element shader pass.
pub(super) struct Scratch {
    texture: wgpu::Texture,
    pub(super) view: wgpu::TextureView,
    uniforms: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
    /// The image hash and backdrop format `bind_group` was made with.
    bound: (Option<u64>, Option<wgpu::TextureFormat>),
    pipeline_hash: Option<u64>,
    size: [f32; 2],
    last_key: Option<(u64, [u32; 4], [u32; 2], bool, [u32; 4])>,
    /// The shader reads its backdrop, so it runs when the layer composites (`copy_backdrop`).
    pub(super) deferred: bool,
    /// What `rune_backdrop` reads: a copy of the pass below, in that pass's format.
    backdrop: Option<wgpu::Texture>,
    /// Where the copy comes from in the pass below and lands in `backdrop`.
    region: Option<Region>,
}

/// A copy of the pass below a layer into its backdrop, in texels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Region {
    pub(super) src: [u32; 2],
    pub(super) dst: [u32; 2],
    pub(super) size: [u32; 2],
}

/// The pass a layer composites into: its window device-pixel origin and size, and its format.
pub(super) type Below = ([f32; 2], [u32; 2], wgpu::TextureFormat);

/// The part of `below` under the layer at window device-pixel `rect`.
pub(super) fn region(rect: [f32; 4], (origin, size, _): Below) -> Option<Region> {
    let lo = [rect[0].max(origin[0]), rect[1].max(origin[1])];
    let hi = [(rect[0] + rect[2]).min(origin[0] + size[0] as f32), (rect[1] + rect[3]).min(origin[1] + size[1] as f32)];
    (hi[0] > lo[0] && hi[1] > lo[1]).then(|| Region {
        src: [(lo[0] - origin[0]) as u32, (lo[1] - origin[1]) as u32],
        dst: [(lo[0] - rect[0]) as u32, (lo[1] - rect[1]) as u32],
        size: [(hi[0] - lo[0]) as u32, (hi[1] - lo[1]) as u32],
    })
}

impl Scratch {
    #[inline]
    pub(super) fn active(&self) -> bool {
        self.pipeline_hash.is_some()
    }

    #[inline]
    pub(super) fn bytes(&self) -> u64 {
        let bytes = |t: &wgpu::Texture| u64::from(t.width()) * u64::from(t.height()) * u64::from(t.format().block_copy_size(None).unwrap_or(8));
        bytes(&self.texture) + self.backdrop.as_ref().map_or(0, bytes)
    }

    pub(super) fn forget_uniforms(&mut self) {
        self.last_key = None;
    }

    /// Readies the shader for `draw` over a layer whose drawn area is `layer_rect`, `texel` window
    /// pixels to a target pixel, composited into `below` (`None` for a turned layer, whose
    /// backdrop reads transparent). A shader that reads its backdrop has one-pixel texels.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn prepare(
        &mut self,
        device: &wgpu::Device,
        staging: &rune_staging::Staging,
        cache: &mut Cache,
        draw: &ElementShaderDraw,
        layer_rect: [f32; 4],
        texel: [f32; 2],
        srgb_blend: bool,
        below: Option<Below>,
    ) {
        self.pipeline_hash = Some(draw.spec.content_hash());
        self.size = [layer_rect[2] / texel[0], layer_rect[3] / texel[1]];
        self.deferred = draw.backdrop;
        let below = below.filter(|_| draw.backdrop);
        let backdrop_format = below.map(|(_, _, f)| f);
        if self.backdrop.as_ref().map(wgpu::Texture::format) != backdrop_format {
            self.backdrop = backdrop_format.map(|format| device.create_texture(&wgpu::TextureDescriptor {
                label: Some("element shader backdrop"),
                size: self.texture.size(),
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            }));
        }
        let image = draw.image.as_ref().and_then(|i| cache.image(device, staging, i).map(|v| (i.content_hash(), v)));
        let bound = (image.as_ref().map(|(h, _)| *h), backdrop_format);
        if self.bound != bound {
            let backdrop = self.backdrop.as_ref().map(|t| t.create_view(&Default::default()));
            self.bind_group = cache.bind_group(device, &self.view, &self.uniforms,
                image.as_ref().map_or(&cache.none, |(_, v)| v), backdrop.as_ref().unwrap_or(&cache.none));
            self.bound = bound;
        }
        self.region = below.and_then(|below| region(layer_rect, below));
        let held = self.region.map_or([0.0; 4], |r| [r.dst[0] as f32, r.dst[1] as f32, (r.dst[0] + r.size[0]) as f32, (r.dst[1] + r.size[1]) as f32]);
        let key = (draw.state_hash, layer_rect.map(f32::to_bits), texel.map(f32::to_bits), srgb_blend, held.map(f32::to_bits));
        if self.last_key == Some(key) {
            return;
        }
        let block = draw.uniform_block(layer_rect, texel, srgb_blend, held);
        staging.write_buffer(&self.uniforms, 0, bytemuck::bytes_of(&block));
        self.last_key = Some(key);
    }

    /// Copies what `below`, the target of the pass the layer composites into, holds under the
    /// layer into its backdrop. False when `below` can't be copied there, so the layer draws
    /// nothing.
    pub(super) fn copy_backdrop(&self, encoder: &mut wgpu::CommandEncoder, below: &wgpu::Texture) -> bool {
        let (Some(backdrop), Some(r)) = (&self.backdrop, self.region) else { return true };
        if backdrop.format().remove_srgb_suffix() != below.format().remove_srgb_suffix()
            || r.src[0] + r.size[0] > below.width() || r.src[1] + r.size[1] > below.height()
            || r.dst[0] + r.size[0] > backdrop.width() || r.dst[1] + r.size[1] > backdrop.height() {
            return false;
        }
        encoder.copy_texture_to_texture(
            wgpu::TexelCopyTextureInfo { texture: below, mip_level: 0, origin: wgpu::Origin3d { x: r.src[0], y: r.src[1], z: 0 }, aspect: wgpu::TextureAspect::All },
            wgpu::TexelCopyTextureInfo { texture: backdrop, mip_level: 0, origin: wgpu::Origin3d { x: r.dst[0], y: r.dst[1], z: 0 }, aspect: wgpu::TextureAspect::All },
            wgpu::Extent3d { width: r.size[0], height: r.size[1], depth_or_array_layers: 1 },
        );
        true
    }
}

fn texture_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable: true },
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        },
        count: None,
    }
}

fn build_pipeline(
    device: &wgpu::Device,
    pipeline_layout: &wgpu::PipelineLayout,
    spec: &ShaderSpec,
) -> wgpu::RenderPipeline {
    let mut full = String::with_capacity(ELEMENT_SHADER_PRELUDE_WGSL.len() + spec.source().len() + 2);
    full.push_str(ELEMENT_SHADER_PRELUDE_WGSL);
    full.push('\n');
    full.push_str(spec.source());
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("element shader"),
        source: wgpu::ShaderSource::Wgsl(full.into()),
    });
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("element shader"),
        layout: Some(pipeline_layout),
        vertex: wgpu::VertexState {
            module: &module,
            entry_point: Some("rune_vs_main"),
            compilation_options: Default::default(),
            buffers: &[],
        },
        primitive: Default::default(),
        depth_stencil: None,
        multisample: Default::default(),
        fragment: Some(wgpu::FragmentState {
            module: &module,
            entry_point: Some(spec.entry_point()),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format: super::layers::FORMAT,
                blend: None,
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        multiview_mask: None,
        cache: None,
    })
}

fn compile_pipeline(
    device: &wgpu::Device,
    pipeline_layout: &wgpu::PipelineLayout,
    spec: &ShaderSpec,
    #[cfg(target_arch = "wasm32")] wake: &super::shader_check::WakeSlot,
) -> CompileState {
    #[cfg(target_arch = "wasm32")]
    if let Some(scopes) = crate::platform::web::health::Scopes::push(device) {
        let pipeline = build_pipeline(device, pipeline_layout, spec);
        let answer = super::shader_check::pop_scope_answer(scopes, wake);
        return CompileState::Checking { pipeline, answer };
    }
    let (pipeline, errors) = rune_gpu::health::with_error_scopes(device, || {
        build_pipeline(device, pipeline_layout, spec)
    });
    if let Some(err) = errors.internal.or(errors.memory).or(errors.validation) {
        report_compile_error(&err.to_string());
        CompileState::Broken
    } else {
        CompileState::Working(pipeline)
    }
}

fn report_compile_error(why: &str) {
    #[cfg(target_arch = "wasm32")]
    web_sys::console::error_1(
        &format!("rune: element shader failed to compile ({why}); drawing element unshaded").into(),
    );
    #[cfg(not(target_arch = "wasm32"))]
    eprintln!("rune: element shader failed to compile ({why}); drawing element unshaded");
}
