//! Layer composites for blend modes that read the backdrop ([`BlendMode::reads_backdrop`]):
//! the frame pass splits to copy what lies under the layer, then a shader blends the two.

use super::*;

const WGSL: &str = r#"
struct Globals {
    viewport: vec2<f32>,
    pad: vec2<f32>,
    flags: vec4<f32>,
};

@group(0) @binding(0) var<uniform> g: Globals;
@group(0) @binding(2) var images: texture_2d<f32>;
@group(0) @binding(3) var<uniform> projection: vec4<f32>;
@group(1) @binding(0) var backdrop: texture_2d<f32>;

struct In {
    @builtin(vertex_index) vi: u32,
    @location(0) rect: vec4<f32>,
    @location(1) radii: vec4<f32>,
    @location(2) fill: vec4<f32>,
    @location(3) border: vec4<f32>,
    @location(4) params: vec4<f32>,
    @location(5) uv: vec4<f32>,
    @location(6) clip: vec4<f32>,
    @location(7) fade: vec4<u32>,
};

struct Out {
    @builtin(position) pos: vec4<f32>,
    @location(0) @interpolate(flat) rect: vec4<f32>,
    @location(1) @interpolate(flat) fill: vec4<f32>,
    @location(2) @interpolate(flat) uv: vec4<f32>,
    @location(3) @interpolate(flat) clip: vec4<f32>,
    @location(4) @interpolate(flat) fade: vec4<u32>,
};

@vertex
fn vs(i: In) -> Out {
    let corner = vec2<f32>(f32(i.vi & 1u), f32(i.vi >> 1u));
    let lo = i.rect.xy - vec2<f32>(1.0);
    let hi = i.rect.xy + i.rect.zw + vec2<f32>(1.0);
    let screen = select(lo, hi, corner > vec2<f32>(0.5));
    let size_px = select(g.viewport, projection.zw, projection.z > 0.0);
    let local = screen - projection.xy;
    var o: Out;
    o.pos = vec4<f32>(local.x / size_px.x * 2.0 - 1.0, 1.0 - local.y / size_px.y * 2.0, 0.0, 1.0);
    o.rect = i.rect;
    o.fill = i.fill;
    o.uv = i.uv;
    o.clip = i.clip;
    o.fade = i.fade;
    return o;
}

fn layer_texel(p: vec2<f32>, i: Out) -> vec4<f32> {
    if (i.uv.z > 0.0) {
        let local = p * i.uv.zw / i.rect.zw - vec2<f32>(0.5);
        let hi = max(vec2<i32>(i.uv.zw) - vec2<i32>(1), vec2<i32>(0));
        let base = floor(local);
        let f = local - base;
        let t0 = clamp(vec2<i32>(base), vec2<i32>(0), hi);
        let t1 = clamp(vec2<i32>(base) + vec2<i32>(1, 1), vec2<i32>(0), hi);
        return mix(
            mix(textureLoad(images, t0, 0), textureLoad(images, vec2<i32>(t1.x, t0.y), 0), f.x),
            mix(textureLoad(images, vec2<i32>(t0.x, t1.y), 0), textureLoad(images, t1, 0), f.x),
            f.y,
        );
    }
    return textureLoad(images, vec2<i32>(floor(p)), 0);
}

fn encode_srgb(c: vec3<f32>) -> vec3<f32> {
    let x = clamp(c, vec3<f32>(0.0), vec3<f32>(1.0));
    return select(1.055 * pow(x, vec3<f32>(1.0 / 2.4)) - 0.055, x * 12.92, x <= vec3<f32>(0.0031308));
}

fn decode_srgb(c: vec3<f32>) -> vec3<f32> {
    let x = clamp(c, vec3<f32>(0.0), vec3<f32>(1.0));
    return select(pow((x + 0.055) / 1.055, vec3<f32>(2.4)), x / 12.92, x <= vec3<f32>(0.04045));
}

fn to_gamma(c: vec4<f32>) -> vec4<f32> {
    if (c.a <= 0.0) { return vec4<f32>(0.0); }
    return vec4<f32>(encode_srgb(c.rgb / c.a) * c.a, c.a);
}

fn to_linear(c: vec4<f32>) -> vec4<f32> {
    if (c.a <= 0.0) { return vec4<f32>(0.0); }
    return vec4<f32>(decode_srgb(c.rgb / c.a) * c.a, c.a);
}

fn difference(s: vec4<f32>, b: vec4<f32>) -> vec4<f32> {
    return vec4<f32>(s.rgb + b.rgb - 2.0 * min(s.rgb * b.a, b.rgb * s.a), s.a + b.a * (1.0 - s.a));
}

fn source(i: Out) -> vec4<f32> {
    let screen = i.pos.xy + projection.xy;
    let p = screen - i.rect.xy;
    if (any(p < vec2<f32>(0.0)) || any(p >= i.rect.zw)) {
        discard;
    }
    return layer_texel(p, i) * i.fill.a * clip_alpha_stops(screen, i.clip, i.fade, g.flags.zw);
}

fn under(i: Out) -> vec4<f32> {
    return textureLoad(backdrop, vec2<i32>(floor(i.pos.xy + projection.xy)), 0);
}

@fragment
fn fs(i: Out) -> @location(0) vec4<f32> {
    return difference(source(i), under(i));
}

@fragment
fn fs_linear(i: Out) -> @location(0) vec4<f32> {
    return to_linear(difference(to_gamma(source(i)), to_gamma(under(i))));
}
"#;

/// Whether `format` stores linear light, so the blend runs on sRGB-encoded values the way it
/// does on a gamma-space target.
fn linear(format: rune_gpu::TextureFormat) -> bool {
    format.is_srgb()
        || matches!(
            format,
            rune_gpu::TextureFormat::Rgba16Float | rune_gpu::TextureFormat::Rgba32Float
        )
}

/// Pipelines per target format, plus the bind group of each format's pooled backdrop.
pub struct DifferencePipelines {
    layout: rune_gpu::PipelineLayout,
    backdrop_layout: rune_gpu::BindGroupLayout,
    shader: crate::dxbc::Shaders,
    pipelines: Vec<(rune_gpu::TextureFormat, rune_gpu::RenderPipeline)>,
    backdrops: Vec<(rune_gpu::TextureFormat, rune_gpu::BindGroup)>,
}

impl DifferencePipelines {
    /// `None` when the build cannot compile WGSL at run time: those composite with the
    /// fixed-function fallback of [`crate::blend_mode_state`].
    pub fn new(device: &rune_gpu::Device, bind_layout: &rune_gpu::BindGroupLayout) -> Option<Self> {
        if !super::filter::can_compile_runtime_wgsl(device) {
            return None;
        }
        let backdrop_layout =
            device.create_bind_group_layout(&rune_gpu::BindGroupLayoutDescriptor {
                label: Some("difference backdrop"),
                entries: &[rune_gpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: rune_gpu::ShaderStages::FRAGMENT,
                    ty: rune_gpu::BindingType::Texture {
                        sample_type: rune_gpu::TextureSampleType::Float { filterable: false },
                        view_dimension: rune_gpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                }],
            });
        let layout = device.create_pipeline_layout(&rune_gpu::PipelineLayoutDescriptor {
            label: Some("difference layer composite"),
            bind_group_layouts: &[Some(bind_layout), Some(&backdrop_layout)],
            immediate_size: 0,
        });
        let wgsl = [crate::CLIP_WGSL, "\n", WGSL].concat();
        let shader =
            crate::dxbc::Shaders::from_flat_wgsl(device, Some("difference layer composite"), &wgsl);
        Some(Self {
            layout,
            backdrop_layout,
            shader,
            pipelines: Vec::new(),
            backdrops: Vec::new(),
        })
    }

    pub fn ensure(&mut self, device: &rune_gpu::Device, format: rune_gpu::TextureFormat) {
        if self.pipelines.iter().any(|(f, _)| *f == format) {
            return;
        }
        let pipeline_cache = crate::pipelines::cache::borrow_pipeline_cache(device);
        let pipeline = self.shader.create_render_pipeline(
            device,
            &crate::dxbc::RenderPipelineSpec {
                label: Some("difference layer composite"),
                layout: Some(&self.layout),
                vertex_entry: Some("vs"),
                vertex_buffers: &[Some(crate::metallib::uber_vertex_layout())],
                primitive: crate::metallib::uber_primitive(),
                fragment_entry: Some(if linear(format) { "fs_linear" } else { "fs" }),
                fragment_constants: &[],
                targets: &[Some(rune_gpu::ColorTargetState {
                    format,
                    blend: None,
                    write_mask: rune_gpu::ColorWrites::ALL,
                })],
                cache: pipeline_cache.as_deref(),
            },
        );
        crate::pipelines::cache::note_pipeline_compiled(device);
        self.pipelines.push((format, pipeline));
    }

    /// Binds this frame's pooled backdrops, one per format.
    pub fn bind_backdrops(
        &mut self,
        device: &rune_gpu::Device,
        backdrops: &[crate::pass::Backdrop],
    ) {
        self.backdrops.clear();
        for bd in backdrops {
            let group = device.create_bind_group(&rune_gpu::BindGroupDescriptor {
                label: Some("difference backdrop"),
                layout: &self.backdrop_layout,
                entries: &[rune_gpu::BindGroupEntry {
                    binding: 0,
                    resource: rune_gpu::BindingResource::TextureView(&bd.view),
                }],
            });
            self.backdrops.push((bd.format, group));
        }
    }

    pub fn get(
        &self,
        format: rune_gpu::TextureFormat,
    ) -> Option<(&rune_gpu::RenderPipeline, &rune_gpu::BindGroup)> {
        let pipeline = self
            .pipelines
            .iter()
            .find(|(f, _)| *f == format)
            .map(|(_, p)| p)?;
        let group = self
            .backdrops
            .iter()
            .find(|(f, _)| *f == format)
            .map(|(_, g)| g)?;
        Some((pipeline, group))
    }
}

pub(crate) trait LayersDifferenceFxExt {
    fn draw_backdrop_blend_layer(
        &self,
        pass: &mut ActivePass<'_, '_>,
        format: rune_gpu::TextureFormat,
        layer: &Target,
        rect: [f32; 4],
        target: Option<usize>,
    ) -> bool;
}

impl LayersDifferenceFxExt for crate::Renderer {
    /// Splits the pass to copy what lies under `rect` (window device pixels `[x, y, w, h]`), then
    /// composites `layer` over it in the shader. `false` when the pass cannot split, so the
    /// caller falls back to the fixed-function blend.
    fn draw_backdrop_blend_layer(
        &self,
        pass: &mut ActivePass<'_, '_>,
        format: rune_gpu::TextureFormat,
        layer: &Target,
        rect: [f32; 4],
        target: Option<usize>,
    ) -> bool {
        let Some(fx) = self.layers.fx.layers_ref() else {
            return false;
        };
        let Some((pipeline, backdrop)) = fx.difference.as_ref().and_then(|d| d.get(format)) else {
            return false;
        };
        let Some(quad) = fx.slabs.quad_slice(layer.slab_slot.index()) else {
            return true;
        };
        let (origin, size) = self.target_frame(target);
        let x0 = rect[0].max(origin[0]).floor();
        let y0 = rect[1].max(origin[1]).floor();
        let x1 = (rect[0] + rect[2]).min(origin[0] + size[0] as f32).ceil();
        let y1 = (rect[1] + rect[3]).min(origin[1] + size[1] as f32).ceil();
        if x1 <= x0 || y1 <= y0 {
            return true;
        }
        let outer = pass.scissor();
        if pass
            .split(
                self,
                format,
                origin,
                size,
                target.is_some(),
                Some(&[[x0, y0, x1, y1]]),
                |_, _| {},
            )
            .is_none()
        {
            return false;
        }
        pass.reset_render_state();
        pass.mark_translucent();
        pass.set_viewport(0.0, 0.0, size[0] as f32, size[1] as f32, 0.0, 1.0);
        pass.set_scissor(outer, size);
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, &layer.composite, &[]);
        pass.set_bind_group(1, backdrop, &[]);
        pass.set_vertex_buffer(0, quad);
        self.frame_draw_counters.add_draws(1);
        pass.draw(0..4, 0..1);
        true
    }
}
