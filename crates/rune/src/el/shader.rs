//! Element shader layers (`El::shader`): an app's WGSL fragment shader over one element's drawn
//! subtree.
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::El;

/// How many app floats a shader layer takes (`El::shader`), as `layer.params[0..4]` in WGSL.
pub const SHADER_PARAMS: usize = 16;

/// A WGSL fragment shader an element's drawn subtree runs through (`El::shader`).
///
/// The source defines `fn effect(uv: vec2<f32>, px: vec2<f32>) -> vec4<f32>`, called once per
/// device pixel of the element's visible area. `uv` is the pixel's position across the element
/// (`0..1` at its edges) and `px` the same in device pixels from its top-left. It returns
/// premultiplied colour in the space [`content`](Self) reads. Rune prepends a prelude that
/// declares:
///
/// - `layer.size`: the element's size in device pixels; `layer.size / layer.scale` is points.
/// - `layer.resolution`: the size of the texture the subtree drew into, in device pixels.
/// - `layer.scale`: device pixels per point, including the element's own scale.
/// - `layer.time`: the time the view passed to `El::shader`, in seconds.
/// - `layer.params`: the view's 16 floats, as `array<vec4<f32>, 4>`.
/// - `content(uv)`: the drawn subtree at element `uv`, premultiplied and sRGB-encoded, as a
///   CSS or Skia shader sees it; `content_linear(uv)` gives it in linear light.
/// - `image(uv)`: the image set with [`ShaderLayer::image`], or transparent black.
/// - `backdrop(uv)` and `backdrop_linear(uv)`: what is drawn behind the element at element
///   `uv`, as `content` and `content_linear` give the element, once the shader
///   [`reads_backdrop`](ShaderLayer::reads_backdrop); transparent black otherwise.
/// - `encode(c)` and `decode(c)`: premultiplied linear to sRGB-encoded and back.
///
/// The subtree draws only what its clips leave visible, so a sample outside that area reads
/// the nearest visible edge. The output is clipped, faded and composited like any isolated
/// layer, at the element's opacity. A device that can't build the shader, and a software
/// adapter, draw the element without it.
#[derive(Clone)]
pub struct ShaderLayer(pub(crate) Arc<Program>);

#[doc(hidden)]
pub struct Program {
    pub(crate) id: u64,
    pub(crate) wgsl: Box<str>,
    pub(crate) linear_output: bool,
    pub(crate) image: Option<(u32, u32, Box<[u8]>)>,
    pub(crate) backdrop: bool,
}

impl std::fmt::Debug for ShaderLayer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ShaderLayer").field("id", &self.0.id).finish()
    }
}

impl ShaderLayer {
    /// A shader from WGSL that defines `effect` (see [`ShaderLayer`]). Its output is sRGB-encoded.
    pub fn new(wgsl: &str) -> Self {
        Self(Arc::new(Program { id: next_id(), wgsl: wgsl.into(), linear_output: false, image: None, backdrop: false }))
    }

    /// `effect` returns linear-light colour instead of sRGB-encoded.
    pub fn linear_output(self) -> Self {
        self.rebuilt(|p| p.linear_output = true)
    }

    /// An RGBA8 image (`width * height * 4` bytes, straight alpha) the shader reads with
    /// `image(uv)`, such as a noise texture. Its bytes reach the shader as they are, with no
    /// colour conversion.
    pub fn image(self, width: u32, height: u32, rgba: impl Into<Box<[u8]>>) -> Self {
        let rgba = rgba.into();
        assert_eq!(rgba.len(), width as usize * height as usize * 4, "a shader image is width * height * 4 bytes");
        self.rebuilt(|p| p.image = Some((width, height, rgba)))
    }

    /// `backdrop(uv)` reads what is drawn behind the element: everything its group drew before
    /// it, up to the nearest ancestor drawn as a layer of its own, or the window. The output
    /// still composites over that backdrop, so a blend that replaces it with `r` returns
    /// `r - d * (1 - a)` at alpha `a`, where `d` is the backdrop. A difference blend, as
    /// Skia's `BlendMode::difference` gives it:
    ///
    /// ```wgsl
    /// fn effect(uv: vec2<f32>, px: vec2<f32>) -> vec4<f32> {
    ///     let s = content(uv);
    ///     let d = backdrop(uv);
    ///     return vec4<f32>(s.rgb + d.rgb * s.a - 2.0 * min(s.rgb * d.a, d.rgb * s.a), s.a);
    /// }
    /// ```
    ///
    /// The shader runs once what is behind the element has drawn, which costs a copy of the
    /// pixels under the element each frame. A turned element reads a transparent backdrop. One
    /// drawn into a caller's own `wgpu::RenderPass` (`Renderer::draw_range`), or into a target
    /// that can't be copied (no `COPY_SRC`), draws nothing.
    pub fn reads_backdrop(self) -> Self {
        self.rebuilt(|p| p.backdrop = true)
    }

    fn rebuilt(self, change: impl FnOnce(&mut Program)) -> Self {
        let p = &self.0;
        let mut program = Program { id: next_id(), wgsl: p.wgsl.clone(), linear_output: p.linear_output, image: p.image.clone(), backdrop: p.backdrop };
        change(&mut program);
        Self(Arc::new(program))
    }
}

/// Pipelines are kept per program, so a changed copy is another program.
fn next_id() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

/// One element's use of a shader layer (`El::shader`).
#[derive(Clone, Debug)]
pub(crate) struct ShaderUse {
    pub layer: ShaderLayer,
    pub time: f32,
    pub params: [f32; SHADER_PARAMS],
}

impl PartialEq for ShaderUse {
    fn eq(&self, o: &Self) -> bool {
        Arc::ptr_eq(&self.layer.0, &o.layer.0) && self.time.to_bits() == o.time.to_bits()
            && self.params.map(f32::to_bits) == o.params.map(f32::to_bits)
    }
}

impl El {
    /// Draws this element's subtree into its own layer and runs `layer`'s shader over it, with
    /// `time` and up to [`SHADER_PARAMS`] floats (the rest are zero). The element's clip,
    /// opacity and transform apply to the result. Changing `time` or `params` takes a new view,
    /// as any other style does.
    pub fn shader(mut self, layer: &ShaderLayer, time: f32, params: &[f32]) -> Self {
        let mut all = [0.0; SHADER_PARAMS];
        let n = params.len().min(SHADER_PARAMS);
        all[..n].copy_from_slice(&params[..n]);
        self.vis.cold_mut().shader = Some(Box::new(ShaderUse { layer: layer.clone(), time, params: all }));
        self
    }
}
