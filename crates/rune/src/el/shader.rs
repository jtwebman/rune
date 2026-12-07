//! Per-element custom WGSL fragment shaders (`El::shader`), content-keyed shader specifications
//! (`ShaderSpec`) and static or `Live`-backed uniform blocks (`ShaderUniforms`).
use std::hash::{Hash, Hasher};
use std::rc::Rc;
use std::sync::Arc;

use crate::color::Color;
use crate::el::El;
use crate::live::{Live, Source};

/// Maximum number of `f32` uniform scalars a custom element shader can receive (16 `vec4<f32>`
/// slots = 256 bytes).
pub const MAX_SHADER_UNIFORM_FLOATS: usize = 64;

/// Maximum size in bytes of caller uniform data passed to a custom element shader (256 bytes).
pub const MAX_SHADER_UNIFORM_BYTES: usize = MAX_SHADER_UNIFORM_FLOATS * 4;

/// Content-addressed WGSL fragment shader specification for [`ElementShader`].
///
/// Construct once (for example from `include_str!("effect.wgsl")`) and clone cheaply across
/// frames. The GPU pipeline cache keys on [`Self::content_hash`], so distinct clones or freshly
/// constructed specs with identical WGSL source and entry point share the same compiled pipeline.
#[derive(Clone, Debug)]
pub struct ShaderSpec {
    source: Arc<str>,
    entry_point: Arc<str>,
    hash: u64,
}

impl ShaderSpec {
    /// Creates a shader specification from WGSL fragment source using the default `"fs_main"`
    /// entry point.
    pub fn new(source: impl Into<Arc<str>>) -> Self {
        Self::with_entry_point(source, "fs_main")
    }

    /// Creates a shader specification from WGSL fragment source and a custom fragment entry point
    /// name.
    pub fn with_entry_point(source: impl Into<Arc<str>>, entry_point: impl Into<Arc<str>>) -> Self {
        let source: Arc<str> = source.into();
        let entry_point: Arc<str> = entry_point.into();
        let hash = hash_shader_spec(&source, &entry_point);
        Self { source, entry_point, hash }
    }

    /// WGSL fragment shader source supplied by the caller (appended after Rune's prelude).
    #[inline]
    pub fn source(&self) -> &str {
        &self.source
    }

    /// Fragment entry point function name (defaults to `"fs_main"`).
    #[inline]
    pub fn entry_point(&self) -> &str {
        &self.entry_point
    }

    /// Content hash derived from the shader source and entry point name.
    #[inline]
    pub fn content_hash(&self) -> u64 {
        self.hash
    }
}

impl PartialEq for ShaderSpec {
    fn eq(&self, other: &Self) -> bool {
        self.hash == other.hash
            && (Arc::ptr_eq(&self.entry_point, &other.entry_point)
                || self.entry_point == other.entry_point)
            && (Arc::ptr_eq(&self.source, &other.source) || self.source == other.source)
    }
}

impl Eq for ShaderSpec {}

impl Hash for ShaderSpec {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.hash.hash(state);
    }
}

impl From<&str> for ShaderSpec {
    fn from(source: &str) -> Self {
        Self::new(source)
    }
}

impl From<String> for ShaderSpec {
    fn from(source: String) -> Self {
        Self::new(source)
    }
}

impl From<Arc<str>> for ShaderSpec {
    fn from(source: Arc<str>) -> Self {
        Self::new(source)
    }
}

impl From<&ShaderSpec> for ShaderSpec {
    fn from(spec: &ShaderSpec) -> Self {
        spec.clone()
    }
}

fn hash_shader_spec(source: &str, entry_point: &str) -> u64 {
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"rune-element-shader-v1\0");
    hasher.update(entry_point.as_bytes());
    hasher.update(b"\0");
    hasher.update(source.as_bytes());
    let digest = hasher.finalize();
    u64::from_le_bytes(digest.as_bytes()[..8].try_into().unwrap())
}

#[derive(Clone)]
enum LiveUniformSource {
    F32(Live<f32>),
    Vec2(Live<[f32; 2]>),
    Vec4(Live<[f32; 4]>),
    Color(Live<Color>),
}

impl LiveUniformSource {
    #[inline]
    fn source(&self) -> &Arc<Source> {
        match self {
            Self::F32(v) => &v.source,
            Self::Vec2(v) => &v.source,
            Self::Vec4(v) => &v.source,
            Self::Color(v) => &v.source,
        }
    }

    #[inline]
    fn read_into(&self, dst: &mut [f32]) {
        match self {
            Self::F32(v) => {
                if let Some(slot) = dst.first_mut() {
                    *slot = v.get();
                }
            }
            Self::Vec2(v) => {
                let vals = v.get();
                for (d, s) in dst.iter_mut().zip(vals) {
                    *d = s;
                }
            }
            Self::Vec4(v) => {
                let vals = v.get();
                for (d, s) in dst.iter_mut().zip(vals) {
                    *d = s;
                }
            }
            Self::Color(v) => {
                let c = v.get();
                for (d, s) in dst.iter_mut().zip([c.r, c.g, c.b, c.a]) {
                    *d = s;
                }
            }
        }
    }
}

impl std::fmt::Debug for LiveUniformSource {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::F32(_) => f.write_str("Live<f32>"),
            Self::Vec2(_) => f.write_str("Live<[f32; 2]>"),
            Self::Vec4(_) => f.write_str("Live<[f32; 4]>"),
            Self::Color(_) => f.write_str("Live<Color>"),
        }
    }
}

impl PartialEq for LiveUniformSource {
    fn eq(&self, other: &Self) -> bool {
        std::mem::discriminant(self) == std::mem::discriminant(other)
            && Arc::ptr_eq(self.source(), other.source())
    }
}

#[derive(Clone, Debug, PartialEq)]
struct LiveUniformBinding {
    offset: u8,
    lanes: u8,
    value: LiveUniformSource,
}

/// Caller uniform parameters for an [`ElementShader`], packing up to
/// [`MAX_SHADER_UNIFORM_FLOATS`] `f32` scalars (16 `vec4<f32>` slots = 256 bytes) with optional
/// [`Live`] bindings that update at display rate without view rebuilds.
///
/// Scalars are packed sequentially in float order into `u_rune.params: array<vec4<f32>, 16>`:
/// float index `k` lives at `u_rune.params[k / 4][k % 4]` (or read directly with the WGSL helper
/// `rune_param(k)`). Values pushed past the 64-float capacity are ignored.
#[derive(Clone, Debug)]
pub struct ShaderUniforms {
    values: [f32; MAX_SHADER_UNIFORM_FLOATS],
    len: u8,
    live: Vec<LiveUniformBinding>,
}

impl Default for ShaderUniforms {
    fn default() -> Self {
        Self::new()
    }
}

impl PartialEq for ShaderUniforms {
    fn eq(&self, other: &Self) -> bool {
        if self.len != other.len || self.live != other.live {
            return false;
        }
        let n = usize::from(self.len);
        self.values[..n]
            .iter()
            .zip(&other.values[..n])
            .all(|(a, b)| a.to_bits() == b.to_bits())
    }
}

impl ShaderUniforms {
    /// Creates an empty uniform block.
    pub const fn new() -> Self {
        Self {
            values: [0.0; MAX_SHADER_UNIFORM_FLOATS],
            len: 0,
            live: Vec::new(),
        }
    }

    /// Number of `f32` scalars currently packed into this block (`0..=64`).
    #[inline]
    pub const fn len(&self) -> usize {
        self.len as usize
    }

    /// Whether no uniform values have been added.
    #[inline]
    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Whether any slot is driven by a [`Live`] value.
    #[inline]
    pub fn has_live(&self) -> bool {
        !self.live.is_empty()
    }

    /// Appends one `f32` scalar.
    pub fn f32(mut self, value: f32) -> Self {
        self.push_slice(&[value]);
        self
    }

    /// Appends a `[f32; 2]` pair.
    pub fn vec2(mut self, value: [f32; 2]) -> Self {
        self.push_slice(&value);
        self
    }

    /// Appends a `[f32; 4]` vector.
    pub fn vec4(mut self, value: [f32; 4]) -> Self {
        self.push_slice(&value);
        self
    }

    /// Appends a linear RGBA [`Color`] as four floats `[r, g, b, a]`.
    pub fn color(mut self, color: Color) -> Self {
        self.push_slice(&[color.r, color.g, color.b, color.a]);
        self
    }

    /// Appends raw little-endian uniform bytes, zero-padded to a 4-byte multiple and truncated to
    /// remaining capacity (up to [`MAX_SHADER_UNIFORM_BYTES`]).
    pub fn bytes(mut self, raw: &[u8]) -> Self {
        let (chunks, rem) = raw.as_chunks::<4>();
        for &chunk in chunks {
            if usize::from(self.len) >= MAX_SHADER_UNIFORM_FLOATS {
                return self;
            }
            let bits = u32::from_le_bytes(chunk);
            self.values[usize::from(self.len)] = f32::from_bits(bits);
            self.len += 1;
        }
        if !rem.is_empty() && usize::from(self.len) < MAX_SHADER_UNIFORM_FLOATS {
            let mut tail = [0u8; 4];
            tail[..rem.len()].copy_from_slice(rem);
            self.values[usize::from(self.len)] = f32::from_bits(u32::from_le_bytes(tail));
            self.len += 1;
        }
        self
    }

    /// Appends a [`Live<f32>`] slot sampled on each frame without rebuilding the view.
    pub fn live_f32(mut self, value: &Live<f32>) -> Self {
        self.push_live(1, LiveUniformSource::F32(value.clone()));
        self
    }

    /// Appends a [`Live<[f32; 2]>`] slot sampled on each frame without rebuilding the view.
    pub fn live_vec2(mut self, value: &Live<[f32; 2]>) -> Self {
        self.push_live(2, LiveUniformSource::Vec2(value.clone()));
        self
    }

    /// Appends a [`Live<[f32; 4]>`] slot sampled on each frame without rebuilding the view.
    pub fn live_vec4(mut self, value: &Live<[f32; 4]>) -> Self {
        self.push_live(4, LiveUniformSource::Vec4(value.clone()));
        self
    }

    /// Appends a [`Live<Color>`] slot (linear `[r, g, b, a]`) sampled on each frame without
    /// rebuilding the view.
    pub fn live_color(mut self, value: &Live<Color>) -> Self {
        self.push_live(4, LiveUniformSource::Color(value.clone()));
        self
    }

    fn push_slice(&mut self, values: &[f32]) {
        for &v in values {
            if usize::from(self.len) >= MAX_SHADER_UNIFORM_FLOATS {
                break;
            }
            self.values[usize::from(self.len)] = v;
            self.len += 1;
        }
    }

    fn push_live(&mut self, lanes: u8, source: LiveUniformSource) {
        let start = usize::from(self.len);
        if start + usize::from(lanes) > MAX_SHADER_UNIFORM_FLOATS {
            return;
        }
        source.read_into(&mut self.values[start..start + usize::from(lanes)]);
        self.live.push(LiveUniformBinding {
            offset: self.len,
            lanes,
            value: source,
        });
        self.len += lanes;
    }

    /// Resolves static uniform floats overlaid with the latest atomic values of all [`Live`]
    /// bindings into the 16 x `vec4<f32>` layout uploaded to `u_rune.params`.
    pub fn resolve(&self) -> ([[f32; 4]; 16], u32) {
        let mut flat = self.values;
        for binding in &self.live {
            let start = usize::from(binding.offset);
            let end = (start + usize::from(binding.lanes)).min(MAX_SHADER_UNIFORM_FLOATS);
            binding.value.read_into(&mut flat[start..end]);
        }
        let params = std::array::from_fn(|i| {
            let base = i * 4;
            [flat[base], flat[base + 1], flat[base + 2], flat[base + 3]]
        });
        (params, u32::from(self.len))
    }

    pub(crate) fn live_sources(&self) -> impl Iterator<Item = &Arc<Source>> {
        self.live.iter().map(|b| b.value.source())
    }
}

/// Tightly packed RGBA8 image an [`ElementShader`] reads with `rune_image(uv)`.
///
/// The GPU keeps one texture per distinct image, keyed on [`Self::content_hash`], so rebuilding
/// the same image every frame uploads it once.
#[derive(Clone)]
pub struct ShaderImage {
    width: u32,
    height: u32,
    rgba: Arc<[u8]>,
    hash: u64,
}

impl ShaderImage {
    /// An image of `width` by `height` pixels from `rgba`, which holds `width * height * 4` bytes.
    /// Bytes are sampled as they are, with no colour conversion. An image whose bytes don't match
    /// its size reads as transparent black.
    pub fn new(width: u32, height: u32, rgba: impl Into<Arc<[u8]>>) -> Self {
        let rgba: Arc<[u8]> = rgba.into();
        let mut hasher = blake3::Hasher::new();
        hasher.update(b"rune-shader-image-v1\0");
        hasher.update(&width.to_le_bytes());
        hasher.update(&height.to_le_bytes());
        hasher.update(&rgba);
        let hash = u64::from_le_bytes(hasher.finalize().as_bytes()[..8].try_into().unwrap());
        Self { width, height, rgba, hash }
    }

    /// Width in pixels.
    #[inline]
    pub fn width(&self) -> u32 {
        self.width
    }

    /// Height in pixels.
    #[inline]
    pub fn height(&self) -> u32 {
        self.height
    }

    /// The RGBA8 bytes.
    #[inline]
    pub fn rgba(&self) -> &[u8] {
        &self.rgba
    }

    /// Content hash of the size and bytes.
    #[inline]
    pub fn content_hash(&self) -> u64 {
        self.hash
    }
}

impl std::fmt::Debug for ShaderImage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "ShaderImage({}x{}, {:016x})", self.width, self.height, self.hash)
    }
}

impl PartialEq for ShaderImage {
    fn eq(&self, other: &Self) -> bool {
        self.hash == other.hash && self.width == other.width && self.height == other.height
            && (Arc::ptr_eq(&self.rgba, &other.rgba) || self.rgba == other.rgba)
    }
}

/// Custom WGSL fragment shader attachment for [`El::shader`].
///
/// Isolates the element and its subtree into an offscreen premultiplied linear `Rgba16Float`
/// texture, passes it to the fragment shader, and composites the result back with the element's
/// opacity, clip, rounded corners, blur and transform.
///
/// Static shaders keep the runtime clock off by default so resting windows draw nothing. Call
/// [`Self::clock(true)`](Self::clock) or [`Self::with_clock`] to opt into `u_rune.time`.
#[derive(Clone, Debug, PartialEq)]
pub struct ElementShader {
    spec: ShaderSpec,
    uniforms: ShaderUniforms,
    clock: bool,
    image: Option<ShaderImage>,
    backdrop: bool,
    bounded_by_clip: bool,
}

impl ElementShader {
    /// Creates an element shader from a [`ShaderSpec`] or WGSL fragment source string.
    pub fn new(spec: impl Into<ShaderSpec>) -> Self {
        Self {
            spec: spec.into(),
            uniforms: ShaderUniforms::new(),
            clock: false,
            image: None,
            backdrop: false,
            bounded_by_clip: false,
        }
    }

    /// Replaces the caller uniform parameters for this shader.
    pub fn uniforms(mut self, uniforms: ShaderUniforms) -> Self {
        self.uniforms = uniforms;
        self
    }

    /// Opts into or out of the runtime animation clock (`u_rune.time`). Defaults to `false` so
    /// static shaders allow the window to go idle.
    pub fn clock(mut self, enabled: bool) -> Self {
        self.clock = enabled;
        self
    }

    /// Shorthand for [`Self::clock(true)`](Self::clock).
    pub fn with_clock(self) -> Self {
        self.clock(true)
    }

    /// Gives the shader an image to read with `rune_image(uv)`.
    pub fn image(mut self, image: ShaderImage) -> Self {
        self.image = Some(image);
        self
    }

    /// Tells the renderer the shader needs its element only where the element's clip shows it,
    /// as one that reads only at or near the pixel it writes does. Its layer is then bounded by
    /// the clip as a plain layer is, rather than drawn whole, which costs less when most of a
    /// large element is clipped away. Inside a shader that reads its whole element, it is drawn
    /// whole too. Defaults to `false`.
    pub fn bounded_by_clip(mut self, enabled: bool) -> Self {
        self.bounded_by_clip = enabled;
        self
    }

    /// Whether the shader's layer is bounded by its clip ([`Self::bounded_by_clip`]).
    #[inline]
    pub const fn is_bounded_by_clip(&self) -> bool {
        self.bounded_by_clip
    }

    /// Lets the shader read what is drawn behind the element with `rune_backdrop(uv)`. The
    /// shader then runs when the element composites, after everything below it has drawn.
    pub fn backdrop(mut self, enabled: bool) -> Self {
        self.backdrop = enabled;
        self
    }

    /// Appends one static `f32` uniform parameter.
    pub fn uniform_f32(mut self, value: f32) -> Self {
        self.uniforms = self.uniforms.f32(value);
        self
    }

    /// Appends one static `[f32; 2]` uniform parameter.
    pub fn uniform_vec2(mut self, value: [f32; 2]) -> Self {
        self.uniforms = self.uniforms.vec2(value);
        self
    }

    /// Appends one static `[f32; 4]` uniform parameter.
    pub fn uniform_vec4(mut self, value: [f32; 4]) -> Self {
        self.uniforms = self.uniforms.vec4(value);
        self
    }

    /// Appends one static linear RGBA [`Color`] uniform parameter.
    pub fn uniform_color(mut self, color: Color) -> Self {
        self.uniforms = self.uniforms.color(color);
        self
    }

    /// Appends raw little-endian uniform bytes (padded to 4-byte float slots).
    pub fn uniform_bytes(mut self, raw: &[u8]) -> Self {
        self.uniforms = self.uniforms.bytes(raw);
        self
    }

    /// Appends a [`Live<f32>`] uniform parameter that animates without view rebuilds.
    pub fn live_f32(mut self, value: &Live<f32>) -> Self {
        self.uniforms = self.uniforms.live_f32(value);
        self
    }

    /// Appends a [`Live<[f32; 2]>`] uniform parameter that animates without view rebuilds.
    pub fn live_vec2(mut self, value: &Live<[f32; 2]>) -> Self {
        self.uniforms = self.uniforms.live_vec2(value);
        self
    }

    /// Appends a [`Live<[f32; 4]>`] uniform parameter that animates without view rebuilds.
    pub fn live_vec4(mut self, value: &Live<[f32; 4]>) -> Self {
        self.uniforms = self.uniforms.live_vec4(value);
        self
    }

    /// Appends a [`Live<Color>`] uniform parameter that animates without view rebuilds.
    pub fn live_color(mut self, value: &Live<Color>) -> Self {
        self.uniforms = self.uniforms.live_color(value);
        self
    }

    /// Shader source and content key.
    #[inline]
    pub fn spec(&self) -> &ShaderSpec {
        &self.spec
    }

    /// Caller uniform parameters.
    #[inline]
    pub fn uniform_data(&self) -> &ShaderUniforms {
        &self.uniforms
    }

    /// Whether this shader opted into the runtime clock (`u_rune.time`).
    #[inline]
    pub const fn uses_clock(&self) -> bool {
        self.clock
    }

    /// The image set with [`Self::image`].
    #[inline]
    pub fn image_data(&self) -> Option<&ShaderImage> {
        self.image.as_ref()
    }

    /// Whether the shader reads its backdrop ([`Self::backdrop`]).
    #[inline]
    pub const fn uses_backdrop(&self) -> bool {
        self.backdrop
    }

    /// Whether any uniform parameter is backed by a [`Live`] value.
    #[inline]
    pub fn has_live(&self) -> bool {
        self.uniforms.has_live()
    }

    pub(crate) fn live_sources(&self) -> impl Iterator<Item = &Arc<Source>> {
        self.uniforms.live_sources()
    }
}

impl El {
    /// Runs a custom WGSL fragment shader over this element and its rendered subtree.
    ///
    /// Rune isolates the element's subtree into an offscreen premultiplied linear `Rgba16Float`
    /// texture, invokes the caller's fragment entry point (default `fs_main`), and composites the
    /// shaded output back with the element's clip, rounded corners, opacity, blur and transform.
    /// The subtree draws whole, even where an ancestor's clip hides it, so the shader can sample
    /// past that clip, as a Skia or Flutter shader over a child does; the clip applies to the
    /// result.
    ///
    /// Rune prepends a prelude providing:
    /// - `@group(0) @binding(0) var t_src: texture_2d<f32>` (the element's isolated texture)
    /// - `@group(0) @binding(1) var s_src: sampler` (linear clamping sampler)
    /// - `@group(0) @binding(2) var<uniform> u_rune: RuneShaderUniforms` with `size`,
    ///   `pixel_size`, `layer_offset`, `layer_size`, `scale`, `time`, `param_count`,
    ///   `params: array<vec4<f32>, 16>` and `backdrop`
    /// - `@group(0) @binding(3) var t_image: texture_2d<f32>` ([`ElementShader::image`])
    /// - `@group(0) @binding(4) var t_backdrop: texture_2d<f32>` ([`ElementShader::backdrop`])
    /// - `RuneShaderIn { @builtin(position) pos: vec4<f32>, @location(0) uv: vec2<f32> }`
    /// - Helpers: `rune_sample(uv)`, `rune_sample_srgb(uv)`, `rune_src_uv(uv)`,
    ///   `rune_to_srgb(c)`, `rune_from_srgb(c)`, `rune_linear_to_srgb(rgb)`,
    ///   `rune_srgb_to_linear(rgb)`, `rune_param(index)`, `rune_image(uv)` (the image's bytes, or
    ///   transparent black) and `rune_backdrop(uv)` (what is drawn behind the element at element
    ///   `uv`, in `t_src`'s encoding, or transparent black where nothing was or the shader
    ///   doesn't read its backdrop).
    ///
    /// The pixel uniforms (`pixel_size`, `layer_offset`, `layer_size`, `scale`) and `pos` count
    /// pixels of `t_src`. With a [`El::blur`] past sigma 6 and no backdrop read, `t_src` holds the
    /// element at a fraction of its window resolution, the blur runs there and the result scales
    /// up, so the shader sees the element as at a lower `scale`.
    ///
    /// When shaders cannot run (on `CpuPainter`, when layer isolation is unavailable, or if WGSL
    /// compilation/validation fails), Rune draws the element unshaded without panicking.
    ///
    /// ```
    /// use rune::{Color, ElementShader, ShaderSpec, el};
    ///
    /// let invert = ShaderSpec::new(r#"
    ///     @fragment
    ///     fn fs_main(in: RuneShaderIn) -> @location(0) vec4<f32> {
    ///         let c = rune_sample_srgb(in.uv);
    ///         return rune_from_srgb(vec4<f32>(1.0 - c.rgb, c.a));
    ///     }
    /// "#);
    /// let card = el().size(64.0, 64.0).fill(Color::WHITE).shader(ElementShader::new(&invert));
    /// # let _ = card;
    /// ```
    pub fn shader(mut self, shader: ElementShader) -> Self {
        self.vis.cold_mut().shader = Some(Rc::new(shader));
        self
    }
}
