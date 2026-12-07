use super::*;
use super::tests::{rect, pixels, rgba, near};
use crate::{Color, Cx, El, Env, Live, Runtime, el};

fn filtered_with(shape: Instance, sigma: f32) -> Vec<Instance> {
    vec![Instance::begin_layer(shape.rect, NO_CLIP, LayerSpec { blur: sigma, ..Default::default() }), shape, Instance::end_layer()]
}

fn filtered(bounds: [f32; 4], sigma: f32) -> Vec<Instance> {
    vec![Instance::begin_layer(bounds, NO_CLIP, LayerSpec { blur: sigma, ..Default::default() }),
        rect(bounds, [1.0; 4]), Instance::end_layer()]
}

// Independent discrete Gaussian oracle (no paired taps, no renderer bounds/pooling logic).
fn coverage(x: i32, start: i32, end: i32, sigma: f32) -> f32 {
    let radius = (3.0 * sigma).ceil() as i32;
    let weight = |d: i32| (-0.5 * (d as f32 / sigma).powi(2)).exp();
    let total: f32 = (-radius..=radius).map(weight).sum();
    (-radius..=radius).filter(|d| (start..end).contains(&(x + d))).map(weight).sum::<f32>() / total
}

#[test]
fn gaussian_pixels_support_offscreen_saturation_and_pooling() {
    let Some(gpu) = Gpu::test_headless() else { return };
    let mut renderer = Renderer::new(&gpu.device, OFFSCREEN_FORMAT_LINEAR);
    let target = Offscreen::with_format(&gpu.device, 64, 48, OFFSCREEN_FORMAT_LINEAR);
    let mut atlas = crate::text::TextSystem::default().atlas;
    // Negative origin tests retained source outside the destination viewport. The duplicate
    // additive shape must saturate BEFORE blur (clamping after convolution doubles the halo).
    for (left, top, sigma, additive) in [(12, 10, 2.0, false), (-6, -4, 3.0, false), (12, 10, 2.0, true)] {
        let bounds = [left as f32, top as f32, 20.0, 16.0];
        let mut content = filtered(bounds, sigma);
        if additive { content[0].params[0] = 1.0; content.insert(2, rect(bounds, [1.0; 4])); }
        renderer.prepare(&gpu.device, &gpu.queue, &mut atlas, &content, (64, 48));
        assert_eq!(renderer.layer_stats().extra_passes, 3);
        let out = pixels(&gpu, &renderer, &target);
        for y in 0..48 { for x in 0..64 {
            let c = coverage(x, left, left + 20, sigma) * coverage(y, top, top + 16, sigma);
            let at = ((y * 64 + x) * 4) as usize;
            near(&out[at..at + 4], rgba([c; 4]));
        } }
    }
    let allocations = renderer.layer_stats().allocations;
    for sigma in [2.1, 2.4, 2.0] {
        renderer.prepare(&gpu.device, &gpu.queue, &mut atlas, &filtered([12.0, 10.0, 20.0, 16.0], sigma), (64, 48));
        assert_eq!(renderer.layer_stats().allocations, allocations);
    }
    for sigma in [0.0, -1.0, f32::NAN] {
        renderer.prepare(&gpu.device, &gpu.queue, &mut atlas, &filtered([12.0, 10.0, 20.0, 16.0], sigma), (64, 48));
        assert_eq!(renderer.layer_stats().targets, 0);
        assert_eq!(renderer.layer_stats().extra_passes, 0);
    }
}

#[test]
fn a_blur_can_spread_further_on_one_axis() {
    let Some(gpu) = Gpu::test_headless() else { return };
    let mut renderer = Renderer::new(&gpu.device, OFFSCREEN_FORMAT_LINEAR);
    let target = Offscreen::with_format(&gpu.device, 64, 48, OFFSCREEN_FORMAT_LINEAR);
    let mut atlas = crate::text::TextSystem::default().atlas;
    for (sx, sy) in [(3.0, 1.0), (1.0, 2.5)] {
        let bounds = [12.0, 10.0, 20.0, 16.0];
        let mut content = filtered(bounds, f32::max(sx, sy));
        content[0].border[0] = crate::render::blur_squash(sx, sy);
        renderer.prepare(&gpu.device, &gpu.queue, &mut atlas, &content, (64, 48));
        let out = pixels(&gpu, &renderer, &target);
        for y in 0..48 { for x in 0..64 {
            let c = coverage(x, 12, 32, sx) * coverage(y, 10, 26, sy);
            let at = ((y * 64 + x) * 4) as usize;
            near(&out[at..at + 4], rgba([c; 4]));
        } }
    }
}

#[test]
fn a_wide_blur_draws_below_its_size_and_still_spreads_as_a_gaussian() {
    let Some(gpu) = Gpu::test_headless() else { return };
    let format = wgpu::TextureFormat::Rgba8Unorm;
    let mut renderer = Renderer::new(&gpu.device, format);
    let (w, h) = (128, 128);
    let target = Offscreen::with_format(&gpu.device, w, h, format);
    let mut atlas = crate::text::TextSystem::default().atlas;
    // A blurred background: the window and 36 pixels of support each way, 200 pixels. Its edges
    // land on whole texels, so its contents hold its exact coverage. A quarter turn
    // about its centre leaves the same picture.
    for (sx, sy, turn) in [(12.0, 12.0, false), (12.0, 6.0, false), (12.0, 12.0, true)] {
        let mut content = filtered([0.0, 0.0, 128.0, 128.0], f32::max(sx, sy));
        content[0].border[0] = crate::render::blur_squash(sx, sy);
        if turn { content[0] = content[0].turned(std::f32::consts::FRAC_PI_2, [64.0, 64.0]); }
        renderer.prepare(&gpu.device, &gpu.queue, &mut atlas, &content, (w, h));
        let Disposition::Render { rect, texels, .. } = renderer.layers.planner.dispositions[0] else { panic!("the layer draws") };
        let expected = [sx, sy].map(|s| (200.0 / layer_blur::content_scale(s)).ceil());
        // A turned layer's support is the window turned back, a pixel wider once rounded out.
        if !turn { assert_eq!((rect[2], rect[3], texels), (200.0, 200.0, expected), "({sx}, {sy})"); }
        assert!(texels[0] < rect[2], "the wider axis draws below its size: {texels:?} of {rect:?}");
        let texture = &renderer.layers.targets[0].as_ref().unwrap().texture;
        assert!((texture.width() as f32) < rect[2], "a smaller texture: {}", texture.width());
        let out = pixels(&gpu, &renderer, &target);
        let mut worst = 0;
        for y in 0..h as i32 { for x in 0..w as i32 {
            let c = coverage(x, 0, 128, sx) * coverage(y, 0, 128, sy);
            worst = worst.max(out[((y * w as i32 + x) * 4 + 3) as usize].abs_diff((c * 255.0).round() as u8));
        } }
        assert!(worst <= 3, "({sx}, {sy}, {turn}) max alpha error versus full Gaussian={worst}/255");
    }
}

#[test]
fn a_cached_or_backdrop_shaded_blur_draws_at_its_size() {
    const INVERT: &str = "@fragment\nfn fs_main(in: RuneShaderIn) -> @location(0) vec4<f32> {\n    let c = rune_sample_srgb(in.uv);\n    return rune_from_srgb(vec4<f32>(1.0 - c.rgb, c.a));\n}\n";
    fn plain(_: &(), _: &mut Cx<()>) -> El { el().size(64.0, 64.0).fill(Color::WHITE).blur(12.0) }
    fn cached(_: &(), _: &mut Cx<()>) -> El { el().size(64.0, 64.0).fill(Color::WHITE).blur(12.0).cache() }
    fn shaded(_: &(), _: &mut Cx<()>) -> El {
        el().size(64.0, 64.0).fill(Color::WHITE).blur(12.0).shader(crate::ElementShader::new(INVERT))
    }
    fn backdrop(_: &(), _: &mut Cx<()>) -> El {
        el().size(64.0, 64.0).fill(Color::WHITE).blur(12.0).shader(crate::ElementShader::new(INVERT).backdrop(true))
    }
    let Some(gpu) = Gpu::test_headless() else { return };
    let target = Offscreen::new(&gpu.device, 128, 128);
    let views = [("plain", plain as fn(&(), &mut Cx<()>) -> El, true), ("cached", cached, false), ("shaded", shaded, true), ("backdrop", backdrop, false)];
    for (name, view, shrinks) in views {
        let mut renderer = Renderer::new(&gpu.device, OFFSCREEN_FORMAT);
        let mut rt = Runtime::new((), view, (128.0, 128.0), Env::new(true, 1.0));
        rt.frame(0.0);
        renderer.render_runtime_to_offscreen(&gpu.device, &gpu.queue, &target, &mut rt);
        let drawn: Vec<_> = renderer.layers.planner.dispositions.iter().enumerate().filter_map(|(index, d)| match *d {
            Disposition::Render { rect, texels, .. } => Some((index, texels != [rect[2], rect[3]])),
            _ => None,
        }).collect();
        assert!(!drawn.is_empty(), "{name}: the blur draws into a target");
        assert!(drawn.iter().all(|&(_, smaller)| smaller == shrinks), "{name}: {drawn:?}");
        if name != "plain" {
            assert!(drawn.iter().any(|&(index, _)| { let l = &renderer.layers.plan[index]; l.cache.is_some() || l.shader.is_some() }));
        }
    }
}

#[test]
fn a_shaded_wide_blur_draws_below_its_size_and_still_spreads_as_a_gaussian() {
    // The element's own pixels, then a square a pixel inside the element from `uv`, and from
    // `pos`, `layer_offset` and `scale`. Each lands where it should only if the shader's pixel
    // uniforms agree with its smaller target. The inner square's edges fall on whole texels.
    const SHADERS: [&str; 3] = [
        "@fragment\nfn fs_main(in: RuneShaderIn) -> @location(0) vec4<f32> {\n    return rune_sample(in.uv);\n}\n",
        "@fragment\nfn fs_main(in: RuneShaderIn) -> @location(0) vec4<f32> {\n    let on = all(in.uv >= vec2<f32>(1.0 / 64.0)) && all(in.uv <= vec2<f32>(63.0 / 64.0));\n    return select(vec4<f32>(0.0), vec4<f32>(1.0), on);\n}\n",
        "@fragment\nfn fs_main(in: RuneShaderIn) -> @location(0) vec4<f32> {\n    let p = (in.pos.xy + u_rune.layer_offset) / u_rune.scale;\n    let on = all(p >= vec2<f32>(1.0)) && all(p <= u_rune.size - 1.0);\n    return select(vec4<f32>(0.0), vec4<f32>(1.0), on);\n}\n",
    ];
    struct Shown { source: Option<usize> }
    fn view(state: &Shown, _: &mut Cx<Shown>) -> El {
        let square = el().size(64.0, 64.0).fill(Color::WHITE).blur(12.0);
        el().size(128.0, 128.0).padding(32.0).child(match state.source {
            Some(source) => square.shader(crate::ElementShader::new(SHADERS[source])),
            None => square,
        })
    }
    let Some(gpu) = Gpu::test_headless() else { return };
    let target = Offscreen::new(&gpu.device, 128, 128);
    let draw = |source: Option<usize>| {
        let mut renderer = Renderer::new(&gpu.device, OFFSCREEN_FORMAT);
        let mut rt = Runtime::new(Shown { source }, view, (128.0, 128.0), Env::new(true, 1.0));
        rt.transparent = true;
        rt.frame(0.0);
        renderer.render_runtime_to_offscreen(&gpu.device, &gpu.queue, &target, &mut rt);
        let at = renderer.layers.plan.iter().position(|l| l.blur > 0.0).expect("the blurred layer");
        let Disposition::Render { rect, texels, .. } = renderer.layers.planner.dispositions[at] else { panic!("the layer draws") };
        assert_eq!(renderer.layers.plan[at].shader.is_some(), source.is_some());
        assert_eq!([rect[2] / texels[0], rect[3] / texels[1]], [2.0; 2], "{source:?}: half the texels of {rect:?}");
        let texture = &renderer.layers.targets[at].as_ref().unwrap().texture;
        assert!((texture.width() as f32) < rect[2], "{source:?}: a smaller texture: {}", texture.width());
        target.read(&gpu.device)
    };
    let unshaded = draw(None);
    for source in 0..SHADERS.len() {
        let out = draw(Some(source));
        if source == 0 {
            let same = out.iter().zip(&unshaded).map(|(a, b)| a.abs_diff(*b)).max().unwrap();
            assert!(same <= 1, "max difference from the unshaded blur={same}/255");
        }
        let edges = if source == 0 { (32, 96) } else { (33, 95) };
        let mut worst = 0;
        for y in 0..128 { for x in 0..128 {
            let c = coverage(x, edges.0, edges.1, 12.0) * coverage(y, edges.0, edges.1, 12.0);
            worst = worst.max(out[((y * 128 + x) * 4 + 3) as usize].abs_diff((c * 255.0).round() as u8));
        } }
        assert!(worst <= 3, "shader {source}: max alpha error versus full Gaussian={worst}/255");
    }
}

// What the full-size path composites: `source`, one value per window pixel of a `w`-wide row-major
// picture, blurred by the discrete Gaussian of `coverage`, `sx` across and `sy` down.
fn blurred(source: &[f32], w: usize, sx: f32, sy: f32) -> Vec<f32> {
    let h = source.len() / w;
    let pass = |from: &[f32], step: (usize, usize), sigma: f32| -> Vec<f32> {
        let radius = (3.0 * sigma).ceil() as i32;
        let weights: Vec<f32> = (-radius..=radius).map(|d| (-0.5 * (d as f32 / sigma).powi(2)).exp()).collect();
        let total: f32 = weights.iter().sum();
        (0..from.len()).map(|at| {
            let (x, y) = ((at % w) as i32, (at / w) as i32);
            weights.iter().zip(-radius..=radius).map(|(k, d)| {
                let (sx, sy) = (x + d * step.0 as i32, y + d * step.1 as i32);
                if sx < 0 || sy < 0 || sx >= w as i32 || sy >= h as i32 { 0.0 } else { k * from[sy as usize * w + sx as usize] }
            }).sum::<f32>() / total
        }).collect()
    };
    pass(&pass(source, (1, 0), sx), (0, 1), sy)
}

#[test]
fn a_hairline_in_a_blur_drawn_below_its_size_keeps_its_weight_at_every_offset() {
    // A 1 px stroke, a 1 px wide rect and a 1 px bar of two triangles, thinner than the target's
    // pixels, moved across two of them in quarter-pixel steps. Each target pixel takes the share of its footprint the line
    // covers, so the blurred line matches the full-size path wherever it sits and never vanishes
    // or doubles.
    let Some(gpu) = Gpu::test_headless() else { return };
    let format = wgpu::TextureFormat::Rgba8Unorm;
    let mut renderer = Renderer::new(&gpu.device, format);
    let (w, h) = (128usize, 128usize);
    let target = Offscreen::with_format(&gpu.device, w as u32, h as u32, format);
    let mut atlas = crate::text::TextSystem::default().atlas;
    for (sigma, shape) in [12.0, 24.0].into_iter().flat_map(|sigma| ["stroke", "rect", "triangles"].map(|shape| (sigma, shape))) {
        let texel = layer_blur::content_scale(sigma);
        let mut weights = Vec::new();
        for step in 0..(8.0 * texel) as i32 {
            let x0 = 64.0 + step as f32 * 0.25;
            let bounds = [x0 - 1.0, -64.0, 2.0, 256.0];
            let (l, r, t, b) = (x0 - 0.5, x0 + 0.5, -64.0, 192.0);
            let tri = |p: [f32; 2], q: [f32; 2], s: [f32; 2], aa: u32| Instance {
                rect: [l, t, 1.0, b - t], radii: [p[0], p[1], q[0], q[1]], uv: [s[0], s[1], 0.0, 0.0], fill: [1.0; 4],
                clip: NO_CLIP, params: [aa as f32, KIND_TRIANGLE, 0.0, 1.0], ..Instance::zeroed()
            };
            let lines = match shape {
                "stroke" => vec![Instance { rect: bounds, radii: [x0, t, x0, b], fill: [1.0; 4], clip: NO_CLIP,
                    params: [0.5, KIND_SEGMENT, 0.0, 1.0], ..Instance::zeroed() }],
                "rect" => vec![rect([l, t, 1.0, b - t], [1.0; 4])],
                _ => vec![tri([l, t], [r, t], [r, b], 0b011), tri([l, t], [r, b], [l, b], 0b110)],
            };
            let mut content = vec![Instance::begin_layer(bounds, NO_CLIP, LayerSpec { blur: sigma, ..Default::default() })];
            content.extend(lines);
            content.push(Instance::end_layer());
            renderer.prepare(&gpu.device, &gpu.queue, &mut atlas, &content, (w as u32, h as u32));
            let Disposition::Render { rect, texels, .. } = renderer.layers.planner.dispositions[0] else { panic!("the layer draws") };
            assert!((rect[2] / texels[0] - texel).abs() < 0.1, "sigma {sigma}: {texels:?} of {rect:?}");
            let out = pixels(&gpu, &renderer, &target);
            let full: Vec<f32> = (0..w * h).map(|at| (1.0 - ((at % w) as f32 + 0.5 - x0).abs()).max(0.0)).collect();
            let expected = blurred(&full, w, sigma, sigma);
            let row = h / 2;
            let mut worst = 0;
            let mut weight = 0.0;
            for x in 0..w {
                let got = out[(row * w + x) * 4 + 3];
                worst = worst.max(got.abs_diff((expected[row * w + x] * 255.0).round() as u8));
                weight += f32::from(got) / 255.0;
            }
            assert!(worst <= 1, "sigma {sigma}, {shape}, line at {x0}: max alpha error versus the full-size path={worst}/255");
            weights.push(weight);
        }
        let (lo, hi) = weights.iter().fold((f32::MAX, 0.0f32), |(lo, hi), &v| (lo.min(v), hi.max(v)));
        assert!(lo > 0.85 && hi < 1.15, "sigma {sigma}, {shape}: the line's blurred weight ranges {lo}..{hi} across offsets");
    }
}

#[test]
fn a_hairline_in_an_uneven_blur_keeps_its_weight_both_ways() {
    // A blur of 24 across and 3 down draws into pixels 4 wide and 1 tall. A horizontal 1 px line
    // is as thick as those pixels, so it keeps its whole weight; a vertical one is a quarter of
    // their width, so each takes its share wherever the line sits.
    let Some(gpu) = Gpu::test_headless() else { return };
    let format = wgpu::TextureFormat::Rgba8Unorm;
    let mut renderer = Renderer::new(&gpu.device, format);
    let (w, h) = (128usize, 128usize);
    let target = Offscreen::with_format(&gpu.device, w as u32, h as u32, format);
    let mut atlas = crate::text::TextSystem::default().atlas;
    let (sx, sy) = (24.0, 3.0);
    for (step, across) in (0..16).map(|s| (s, true)).chain((0..4).map(|s| (s, false))) {
        let at = 64.0 + step as f32 * 0.25;
        let (bounds, ends) = if across {
            ([at - 1.0, -64.0, 2.0, 256.0], [at, -64.0, at, 192.0])
        } else {
            ([-64.0, at - 1.0, 256.0, 2.0], [-64.0, at, 192.0, at])
        };
        let line = Instance { rect: bounds, radii: ends, fill: [1.0; 4], clip: NO_CLIP,
            params: [0.5, KIND_SEGMENT, 0.0, 1.0], ..Instance::zeroed() };
        let mut content = vec![Instance::begin_layer(bounds, NO_CLIP, LayerSpec { blur: sx, ..Default::default() }), line, Instance::end_layer()];
        content[0].border[0] = crate::render::blur_squash(sx, sy);
        renderer.prepare(&gpu.device, &gpu.queue, &mut atlas, &content, (w as u32, h as u32));
        let Disposition::Render { rect, texels, .. } = renderer.layers.planner.dispositions[0] else { panic!("the layer draws") };
        assert!(rect[2] / texels[0] > 3.9 && rect[3] == texels[1], "{texels:?} of {rect:?}");
        let out = pixels(&gpu, &renderer, &target);
        let full: Vec<f32> = (0..w * h).map(|p| {
            let centre = if across { (p % w) as f32 } else { (p / w) as f32 } + 0.5;
            (1.0 - (centre - at).abs()).max(0.0)
        }).collect();
        let expected = blurred(&full, w, sx, sy);
        // Across the line through the middle, far from where it runs out of the window.
        let worst = (0..w).map(|k| if across { h / 2 * w + k } else { k * w + w / 2 })
            .map(|p| out[p * 4 + 3].abs_diff((expected[p] * 255.0).round() as u8)).max().unwrap();
        assert!(worst <= 2, "line across {across} at {at}: max alpha error versus the full-size path={worst}/255");
    }
}

#[test]
fn a_whole_pixel_clip_in_a_blur_drawn_below_its_size_cuts_between_its_pixels() {
    // A group clipped to whole window pixels draws inline through a scissor elsewhere. Here its
    // edges fall inside the target's pixels, so it composites with the clip's coverage instead.
    // Then a rect clipped to its own bounds: the edge it shares with its clip counts once.
    let Some(gpu) = Gpu::test_headless() else { return };
    let format = wgpu::TextureFormat::Rgba8Unorm;
    let mut renderer = Renderer::new(&gpu.device, format);
    let target = Offscreen::with_format(&gpu.device, 128, 128, format);
    let mut atlas = crate::text::TextSystem::default().atlas;
    for sigma in [12.0, 24.0] {
        for left in 40..44 {
            let clip = [left as f32, 40.0, 88.0, 88.0];
            let content = vec![
                Instance::begin_layer([0.0, 0.0, 128.0, 128.0], NO_CLIP, LayerSpec { blur: sigma, ..Default::default() }),
                Instance::begin_layer([0.0, 0.0, 128.0, 128.0], clip, LayerSpec::default()),
                rect([0.0, 0.0, 128.0, 128.0], [1.0; 4]),
                Instance::end_layer(),
                Instance::end_layer(),
            ];
            renderer.prepare(&gpu.device, &gpu.queue, &mut atlas, &content, (128, 128));
            let out = pixels(&gpu, &renderer, &target);
            let mut worst = 0;
            for y in 0..128 { for x in 0..128 {
                let c = coverage(x, left, 88, sigma) * coverage(y, 40, 88, sigma);
                worst = worst.max(out[((y * 128 + x) * 4 + 3) as usize].abs_diff((c * 255.0).round() as u8));
            } }
            assert!(worst <= 3, "sigma {sigma}, clip from {left}: max alpha error versus full Gaussian={worst}/255");
            let mut own = rect([left as f32, 40.0, 88.0 - left as f32, 48.0], [1.0; 4]);
            own.clip = clip;
            renderer.prepare(&gpu.device, &gpu.queue, &mut atlas, &filtered_with(own, sigma), (128, 128));
            let out = pixels(&gpu, &renderer, &target);
            let mut worst = 0;
            for y in 0..128 { for x in 0..128 {
                let c = coverage(x, left, 88, sigma) * coverage(y, 40, 88, sigma);
                worst = worst.max(out[((y * 128 + x) * 4 + 3) as usize].abs_diff((c * 255.0).round() as u8));
            } }
            assert!(worst <= 3, "sigma {sigma}, rect and its own clip from {left}: max alpha error versus full Gaussian={worst}/255");
        }
    }
}

#[test]
fn an_image_in_a_blur_drawn_below_its_size_matches_the_full_size_path() {
    // One-pixel stripes are the worst case: a pixel of the smaller target that read one point of
    // them would land on a stripe or a gap depending on where the image sits.
    use crate::pixels::{ImageAtlas, Pixels};
    let Some(gpu) = Gpu::test_headless() else { return };
    let format = wgpu::TextureFormat::Rgba8Unorm;
    let mut renderer = Renderer::new(&gpu.device, format);
    let (w, h) = (128usize, 128usize);
    let target = Offscreen::with_format(&gpu.device, w as u32, h as u32, format);
    let mut atlas = crate::text::TextSystem::default().atlas;
    let n = 64usize;
    let mut seed = 0x2545_f491_u32;
    let mut noise = || { seed ^= seed << 13; seed ^= seed >> 17; seed ^= seed << 5; (seed >> 24) as u8 };
    let pictures: [(&str, Vec<u8>); 3] = [
        ("stripes", (0..n * n).map(|at| if at % 2 == 0 { 255 } else { 0 }).collect()),
        ("noise", (0..n * n).map(|_| noise()).collect()),
        ("ramp", (0..n * n).map(|at| ((at % n) * 255 / (n - 1)) as u8).collect()),
    ];
    for (name, alpha) in &pictures {
        let mut images = ImageAtlas::default();
        let picture = Pixels::new();
        picture.set(n as u32, n as u32, alpha.iter().flat_map(|&a| [255, 255, 255, a]).collect());
        let image = images.place(&picture, [n as f32; 2]).unwrap();
        for sigma in [12.0, 18.0, 24.0] {
            for shift in [0.0, 0.5] {
                let bounds = [32.0 + shift, 32.0, n as f32, n as f32];
                let drawn = Instance { rect: bounds, fill: [1.0; 4], clip: NO_CLIP, uv: image.rect.map(|v| v as f32),
                    params: [image.page as f32, KIND_IMAGE, 0.0, 1.0], ..Instance::zeroed() };
                let content = vec![Instance::begin_layer(bounds, NO_CLIP, LayerSpec { blur: sigma, ..Default::default() }), drawn, Instance::end_layer()];
                renderer.prepare(&gpu.device, &gpu.queue, &mut atlas, &content, (w as u32, h as u32));
                renderer.upload_images(&gpu.device, &gpu.queue, &mut images);
                let out = pixels(&gpu, &renderer, &target);
                let texel = |x: i32, y: i32| f32::from(alpha[y.clamp(0, n as i32 - 1) as usize * n + x.clamp(0, n as i32 - 1) as usize]) / 255.0;
                let full: Vec<f32> = (0..w * h).map(|at| {
                    let p = [(at % w) as f32 + 0.5 - bounds[0], (at / w) as f32 + 0.5 - bounds[1]];
                    let q = [(p[0] - bounds[2] / 2.0).abs() - bounds[2] / 2.0, (p[1] - bounds[3] / 2.0).abs() - bounds[3] / 2.0];
                    let d = q[0].max(q[1]).min(0.0) + q[0].max(0.0).hypot(q[1].max(0.0));
                    let local = [p[0] - 0.5, p[1] - 0.5];
                    let (bx, by) = (local[0].floor(), local[1].floor());
                    let (fx, fy) = (local[0] - bx, local[1] - by);
                    let (bx, by) = (bx as i32, by as i32);
                    let top = texel(bx, by) * (1.0 - fx) + texel(bx + 1, by) * fx;
                    let bottom = texel(bx, by + 1) * (1.0 - fx) + texel(bx + 1, by + 1) * fx;
                    (top * (1.0 - fy) + bottom * fy) * (0.5 - d).clamp(0.0, 1.0)
                }).collect();
                let expected = blurred(&full, w, sigma, sigma);
                let worst = (0..w * h).map(|at| out[at * 4 + 3].abs_diff((expected[at] * 255.0).round() as u8)).max().unwrap();
                assert!(worst <= 3, "{name}, sigma {sigma}, shifted {shift}: max alpha error versus the full-size path={worst}/255");
            }
        }
    }
}

#[test]
fn a_blurred_layer_holding_text_draws_at_its_size() {
    fn view(_: &(), _: &mut Cx<()>) -> El {
        el().size(96.0, 32.0).fill(Color::BLACK).child(crate::text("Hairline").color(Color::WHITE)).blur(12.0)
    }
    fn without_text(_: &(), _: &mut Cx<()>) -> El {
        el().size(96.0, 32.0).fill(Color::BLACK).child(el().size(48.0, 16.0).fill(Color::WHITE)).blur(12.0)
    }
    let Some(gpu) = Gpu::test_headless() else { return };
    let target = Offscreen::new(&gpu.device, 128, 128);
    let mut renderer = Renderer::new(&gpu.device, OFFSCREEN_FORMAT);
    for (view, text) in [(view as fn(&(), &mut Cx<()>) -> El, true), (without_text, false)] {
        let mut rt = Runtime::new((), view, (128.0, 128.0), Env::new(true, 1.0));
        rt.frame(0.0);
        renderer.render_runtime_to_offscreen(&gpu.device, &gpu.queue, &target, &mut rt);
        let at = renderer.layers.plan.iter().position(|l| l.blur > 0.0).expect("the blurred layer");
        let Disposition::Render { rect, texels, .. } = renderer.layers.planner.dispositions[at] else { panic!("the layer draws") };
        if text {
            assert_eq!(texels, [rect[2], rect[3]], "a glyph reads one atlas texel per pixel, so the layer keeps its size");
        } else {
            assert!(texels[0] < rect[2], "the same layer without text draws below its size: {texels:?} of {rect:?}");
        }
    }
}

#[test]
fn blur_squash_round_trips_each_axis() {
    for (sx, sy) in [(4.0, 4.0), (4.0, 1.0), (1.0, 4.0), (6.0, 0.0), (0.0, 6.0), (0.0, 0.0)] {
        let [x, y] = crate::render::blur_axes(f32::max(sx, sy), crate::render::blur_squash(sx, sy));
        assert!((x - sx).abs() < 1e-5 && (y - sy).abs() < 1e-5, "{sx},{sy} came back {x},{y}");
    }
}

#[test]
fn cached_blur_only_counts_passes_when_it_draws_the_layer() {
    fn view(_: &(), _: &mut Cx<()>) -> El {
        el().size(20.0, 16.0).fill(Color::WHITE).blur(2.0).cache()
    }
    let Some(gpu) = Gpu::test_headless() else { return };
    let mut renderer = Renderer::new(&gpu.device, OFFSCREEN_FORMAT);
    let mut rt = Runtime::new((), view, (32.0, 32.0), Env::new(true, 1.0));
    let target = Offscreen::new(&gpu.device, 32, 32);
    for expected in [3, 0] {
        rt.frame(1.0 / 60.0);
        renderer.prepare(&gpu.device, &gpu.queue, &mut rt.text.atlas, &rt.instances, (32, 32));
        let _ = pixels(&gpu, &renderer, &target);
        assert_eq!(renderer.layer_stats().extra_passes, expected);
    }
}

#[test]
fn blur_live_springs_curves_and_zero_bypass() {
    fn view(value: &Live<f32>, _: &mut Cx<Live<f32>>) -> El {
        el().size(20.0, 16.0).fill(Color::WHITE).live_blur(value)
    }
    let mut rt = Runtime::new(Live::new(0.0), view, (64.0, 48.0), Env { scale: 2.0, system_dark: true });
    rt.frame(0.0);
    assert_eq!(rt.instances.len(), 1);
    let commits = rt.stats.commits;
    rt.state.set(2.0); rt.frame(0.0);
    assert_eq!(rt.instances[0].params[1], KIND_LAYER);
    assert_eq!(rt.instances[0].params[2], 4.0);
    assert_eq!(rt.instances[1].params[2], 0.0, "do not also blur each primitive");
    rt.state.set(0.0); rt.frame(0.0);
    assert_eq!(rt.instances.len(), 1);
    assert_eq!(rt.stats.commits, commits);

    fn smooth(value: &Live<f32>, _: &mut Cx<Live<f32>>) -> El {
        el().size(20.0, 16.0).fill(Color::WHITE).live_blur(value.smooth(crate::Spring::new(0.3, 0.0)))
    }
    let mut rt = Runtime::new(Live::new(0.0), smooth, (64.0, 48.0), Env { scale: 1.0, system_dark: true });
    rt.frame(0.0); rt.state.set(4.0); rt.frame(0.05);
    let first = rt.instances[0].params[2];
    assert!(first > 0.0 && first < 4.0);
    rt.frame(0.05);
    assert!(rt.instances[0].params[2] > first);

    fn curve(value: &f32, _: &mut Cx<f32>) -> El {
        el().size(20.0, 16.0).fill(Color::WHITE).blur(*value)
            .blur_motion(rune_motion::Curve::ease_in_out(0.2))
    }
    let mut rt = Runtime::new(4.0, curve, (64.0, 48.0), Env { scale: 1.0, system_dark: true });
    rt.frame(0.0); rt.state = 0.0; rt.invalidate(); rt.frame(0.0); rt.frame(0.05);
    assert!(rt.instances[0].params[2] > 0.0 && rt.instances[0].params[2] < 4.0);
    for _ in 0..30 { rt.frame(1.0 / 60.0); }
    assert_eq!(rt.instances.len(), 1);
}

#[test]
fn runtime_keeps_offscreen_blur_sources_and_presence_transitions() {
    fn offscreen(_: &(), _: &mut Cx<()>) -> El {
        el().child(el().size(6.0, 12.0).absolute(-8.0, 12.0).fill(Color::WHITE).blur(4.0))
    }
    let Some(gpu) = Gpu::test_headless() else { return };
    let mut renderer = Renderer::new(&gpu.device, OFFSCREEN_FORMAT);
    let target = Offscreen::new(&gpu.device, 64, 48);
    let mut rt = Runtime::new((), offscreen, (64.0, 48.0), Env { scale: 1.0, system_dark: true });
    rt.frame(0.0);
    assert!(rt.instances.iter().any(|i| i.params[1] == KIND_RECT && i.rect[0] < 0.0));
    renderer.prepare(&gpu.device, &gpu.queue, &mut rt.text.atlas, &rt.instances, (64, 48));
    let out = pixels(&gpu, &renderer, &target);
    assert!(out[(18 * 64) * 4 + 3] > 0, "offscreen paint contributes to the visible halo");

    fn presence(show: &bool, _: &mut Cx<bool>) -> El {
        el().children(show.then(|| el().key("state").size(20.0, 16.0).fill(Color::WHITE)
            .transition(rune_motion::Transition::blur(4.0))))
    }
    let mut rt = Runtime::new(false, presence, (64.0, 48.0), Env { scale: 1.0, system_dark: true });
    rt.frame(0.0); rt.state = true; rt.invalidate(); rt.frame(0.0); rt.frame(0.05);
    assert!(rt.instances.iter().any(|i| i.params[1] == KIND_LAYER && i.params[2] > 0.0));
    assert!(rt.instances.iter().filter(|i| i.params[1] == KIND_RECT).all(|i| i.params[2] == 0.0));
    for _ in 0..120 { rt.frame(1.0 / 120.0); }
    assert!(rt.instances.iter().all(|i| i.params[1] != KIND_LAYER));
}

#[test]
fn later_live_blur_binding_replaces_the_earlier_source() {
    type State = (Live<f32>, Live<f32>);
    fn view(s: &State, _: &mut Cx<State>) -> El {
        el().size(20.0, 16.0).fill(Color::WHITE).live_blur(&s.0).live_blur(&s.1)
    }
    let mut rt = Runtime::new((Live::new(1.0), Live::new(2.0)), view, (64.0, 48.0), Env { scale: 1.0, system_dark: true });
    rt.frame(0.0);
    rt.state.0.set(4.0); rt.frame(0.0);
    assert_eq!(rt.instances[0].params[2], 2.0);
}

#[test]
fn nested_blur_and_capsule_mask_apply_to_completed_output() {
    let Some(gpu) = Gpu::test_headless() else { return };
    let mut renderer = Renderer::new(&gpu.device, OFFSCREEN_FORMAT_LINEAR);
    let target = Offscreen::with_format(&gpu.device, 64, 48, OFFSCREEN_FORMAT_LINEAR);
    let mut atlas = crate::text::TextSystem::default().atlas;
    let clip = [8.0, 8.0, 56.0, 40.0];
    // The source covers the capsule plus filter support; mask AFTER filtering must preserve
    // unit coverage in the middle of its straight edges and transparent corner exteriors.
    let mut outer = Instance::begin_layer([0.0, 0.0, 64.0, 48.0], clip,
        LayerSpec { blur: 2.0, clip_radius: 16.0, opacity: 0.5, ..Default::default() });
    let mut all = vec![outer];
    all.extend(filtered([0.0, 0.0, 64.0, 48.0], 2.0));
    all.push(Instance::end_layer());
    renderer.prepare(&gpu.device, &gpu.queue, &mut atlas, &all, (64, 48));
    assert_eq!(renderer.layer_stats().extra_passes, 6);
    let out = pixels(&gpu, &renderer, &target);
    for (x, y, c) in [(8, 8, 0.0), (55, 39, 0.0), (32, 24, 0.5), (32, 9, 0.5), (4, 24, 0.0)] {
        let at = (y * 64 + x) * 4;
        near(&out[at..at + 4], rgba([c; 4]));
    }
    // An intersecting rectangular ancestor must not recenter the child's rounded rectangle.
    outer = Instance::begin_layer([0.0, 0.0, 64.0, 48.0], [24.0, 0.0, 64.0, 48.0],
        LayerSpec { opacity: 0.5, ..Default::default() });
    all = vec![outer, Instance::begin_layer([0.0, 0.0, 64.0, 48.0], clip,
        LayerSpec { clip_radius: 16.0, ..Default::default() }), rect([0.0, 0.0, 64.0, 48.0], [1.0; 4]),
        Instance::end_layer(), Instance::end_layer()];
    renderer.prepare(&gpu.device, &gpu.queue, &mut atlas, &all, (64, 48));
    let out = pixels(&gpu, &renderer, &target);
    near(&out[(8 * 64 + 24) * 4..(8 * 64 + 25) * 4], rgba([0.5; 4]));
    near(&out[(24 * 64 + 20) * 4..(24 * 64 + 21) * 4], [0; 4]);
}

#[test]
fn nested_targets_bound_ancestor_support_without_losing_halos() {
    let Some(gpu) = Gpu::test_headless() else { return };
    let mut renderer = Renderer::new(&gpu.device, OFFSCREEN_FORMAT);
    let target = Offscreen::new(&gpu.device, 512, 512);
    let mut atlas = crate::text::TextSystem::default().atlas;
    let clip = [240.0, 240.0, 272.0, 272.0];
    let mut content = vec![Instance::begin_layer([0.0, 0.0, 512.0, 512.0], NO_CLIP,
        LayerSpec { blur: 3.0, ..Default::default() })];
    content.push(Instance::begin_layer([0.0, 0.0, 512.0, 512.0], NO_CLIP,
        LayerSpec { blur: 2.0, ..Default::default() }));
    content.extend(filtered([232.0, 246.0, 6.0, 20.0], 1.0));
    content.extend([Instance::end_layer(), Instance::end_layer()]);
    renderer.prepare(&gpu.device, &gpu.queue, &mut atlas, &content, (512, 512));
    let reference = pixels(&gpu, &renderer, &target);
    content[0].clip = clip;
    renderer.prepare(&gpu.device, &gpu.queue, &mut atlas, &content, (512, 512));
    for t in renderer.layers.targets.iter().flatten() {
        assert!(t.texture.width() <= 64 && t.texture.height() <= 64, "bound every nested texture");
    }
    let out = pixels(&gpu, &renderer, &target);
    let mut halo = false;
    for y in 0..512 { for x in 0..512 {
        let at = (y * 512 + x) * 4 + 3;
        let inside = (240..272).contains(&x) && (240..272).contains(&y);
        let want = if inside { reference[at] } else { 0 };
        assert!(out[at].abs_diff(want) <= 1, "({x},{y})");
        halo |= inside && out[at] > 0;
    } }
    assert!(halo, "off-wall source still contributes through all ancestor filters");
}

#[test]
fn unchanged_blur_reuses_uniforms_and_changed_inputs_refresh_them() {
    let Some(gpu) = Gpu::test_headless() else { return };
    let mut renderer = Renderer::new(&gpu.device, OFFSCREEN_FORMAT);
    let mut atlas = crate::text::TextSystem::default().atlas;
    let mut writes = 0;
    for (width, sigma, additive, changed) in [(20.0, 2.0, false, true), (20.0, 2.0, false, false),
        (20.0, 2.5, false, true), (22.0, 2.5, false, true), (22.0, 2.5, true, true),
        (22.0, 4.0, true, true), (22.0, 4.0, true, false), (22.0, 2.0, true, true)] {
        let mut content = filtered([12.0, 10.0, width, 16.0], sigma);
        content[0].params[0] = if additive { 1.0 } else { 0.0 };
        renderer.prepare(&gpu.device, &gpu.queue, &mut atlas, &content, (64, 48));
        let blur = renderer.layers.targets[0].as_ref().unwrap().blur.as_ref().unwrap();
        let expected = writes + if changed { blur.passes() } else { 0 };
        assert_eq!(blur.uniform_writes, expected);
        writes = expected;
    }
}

#[test]
fn filtered_video_and_image_page_match_primitive_source() {
    use crate::native_surface::{ByteFrame, ColorInfo, Format, NativeSurface, SurfaceDraw, SurfaceFit};
    use crate::pixels::{Pixels, ImageAtlas};
    let Some(gpu) = Gpu::test_headless() else { return };
    let mut renderer = Renderer::new(&gpu.device, OFFSCREEN_FORMAT);
    let target = Offscreen::new(&gpu.device, 64, 48);
    let mut atlas = crate::text::TextSystem::default().atlas;
    let bounds = [12.0, 10.0, 20.0, 16.0];
    let mut content = filtered(bounds, 2.0);
    renderer.prepare(&gpu.device, &gpu.queue, &mut atlas, &content, (64, 48));
    let reference = pixels(&gpu, &renderer, &target);
    let mut images = ImageAtlas::default();
    let full = Pixels::new(); full.set(1024, 1024, vec![255; 1024 * 1024 * 4]);
    images.place(&full, [1024.0; 2]).unwrap();
    let white = Pixels::new(); white.set(1, 1, vec![255; 4]);
    let image = images.place(&white, [20.0, 16.0]).unwrap();
    assert_eq!(image.page, 1);
    content[1] = Instance { rect: bounds, fill: [0.0, 0.0, 0.0, 1.0], clip: NO_CLIP,
        uv: image.rect.map(|v| v as f32), params: [image.page as f32, KIND_IMAGE, 0.0, 1.0], ..Instance::zeroed() };
    renderer.prepare(&gpu.device, &gpu.queue, &mut atlas, &content, (64, 48));
    renderer.upload_images(&gpu.device, &gpu.queue, &mut images);
    let img_px = pixels(&gpu, &renderer, &target);
    assert!(img_px.iter().zip(&reference).all(|(a, b)| a.abs_diff(*b) <= 1), "filtered image page matches primitive source within 1 LSB");
    content.remove(1);
    renderer.prepare(&gpu.device, &gpu.queue, &mut atlas, &content, (64, 48));
    let surface = NativeSurface::new();
    surface.push_bytes(ByteFrame { width: 1, height: 1, format: Format::Bgra, color: ColorInfo::default(),
        planes: [vec![255; 4], vec![]] }, 1).unwrap();
    renderer.prepare_surfaces(&gpu.device, &gpu.queue, &[SurfaceDraw { surface: surface.clone(), fit: SurfaceFit::Fill,
        before_instance: 1, rect: bounds, radii: [0.0; 4], clip: NO_CLIP, fade: [0; 4], opacity: 1.0 }], (64, 48));
    let vid_px = pixels(&gpu, &renderer, &target);
    assert!(vid_px.iter().zip(&reference).all(|(a, b)| a.abs_diff(*b) <= 1), "filtered video matches primitive source within 1 LSB");
    surface.push_bytes(ByteFrame { width: 1, height: 1, format: Format::Bgra, color: ColorInfo::default(),
        planes: [vec![0, 0, 0, 255], vec![]] }, 2).unwrap();
    renderer.prepare_surfaces(&gpu.device, &gpu.queue, &[SurfaceDraw { surface, fit: SurfaceFit::Fill,
        before_instance: 1, rect: bounds, radii: [0.0; 4], clip: NO_CLIP, fade: [0; 4], opacity: 1.0 }], (64, 48));
    let black = pixels(&gpu, &renderer, &target);
    assert_eq!(black[(18 * 64 + 22) * 4], 0, "new video frame is never cached");
    assert_eq!(black[(18 * 64 + 22) * 4 + 3], reference[(18 * 64 + 22) * 4 + 3]);
}

pub(super) fn gpu_time(gpu: &Gpu, mut draw: impl FnMut(&mut wgpu::CommandEncoder, wgpu::RenderPassTimestampWrites<'_>)) -> (f64, f64) {
    const N: u32 = 68;
    let queries = gpu.device.create_query_set(&wgpu::QuerySetDescriptor { label: None, ty: wgpu::QueryType::Timestamp, count: N * 2 });
    let resolve = gpu.device.create_buffer(&wgpu::BufferDescriptor { label: None, size: u64::from(N) * 16,
        usage: wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC, mapped_at_creation: false });
    let read = gpu.device.create_buffer(&wgpu::BufferDescriptor { label: None, size: u64::from(N) * 16,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ, mapped_at_creation: false });
    for i in 0..N {
        let mut enc = gpu.device.create_command_encoder(&Default::default());
        draw(&mut enc, wgpu::RenderPassTimestampWrites { query_set: &queries,
            beginning_of_pass_write_index: Some(i * 2), end_of_pass_write_index: Some(i * 2 + 1) });
        gpu.queue.submit([enc.finish()]);
        gpu.device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    }
    let mut enc = gpu.device.create_command_encoder(&Default::default());
    enc.resolve_query_set(&queries, 0..N * 2, &resolve, 0);
    enc.copy_buffer_to_buffer(&resolve, 0, &read, 0, u64::from(N) * 16);
    gpu.queue.submit([enc.finish()]);
    read.slice(..).map_async(wgpu::MapMode::Read, |_| {});
    gpu.device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    let bytes = read.slice(..).get_mapped_range().unwrap();
    let mut ms: Vec<f64> = bytes.as_chunks::<16>().0.iter().skip(8).map(|b| {
        let a = u64::from_le_bytes(b[..8].try_into().unwrap());
        let z = u64::from_le_bytes(b[8..].try_into().unwrap());
        assert!(z >= a && z != 0);
        (z - a) as f64 * f64::from(gpu.queue.get_timestamp_period()) / 1e6
    }).collect();
    ms.sort_by(f64::total_cmp);
    (ms[30], ms[56])
}

#[test]
#[ignore = "manual 400x40pt pill and oversized 400x120pt stress fixture at 2x"]
fn pill_blur_gpu_cost() {
    let Some(gpu) = Gpu::test_headless() else { return };
    eprintln!("adapter: {:?}", gpu.adapter.get_info());
    let mut renderer = Renderer::new(&gpu.device, OFFSCREEN_FORMAT);
    let target = Offscreen::new(&gpu.device, 1024, 512);
    let mut atlas = crate::text::TextSystem::default().atlas;
    for height in [80.0, 240.0] {
      let mut baseline = 0.0;
      for sigma in [0.0, 3.0, 8.0, 16.0] {
        let mut all = filtered([112.0, 136.0, 800.0, height], sigma);
        all[0].fill[3] = 0.5; // already-isolated crossfade, measure incremental filter cost
        all[1].radii = [height * 0.5; 4];
        renderer.prepare(&gpu.device, &gpu.queue, &mut atlas, &all, (1024, 512));
        let (median, p95) = gpu_time(&gpu, |enc, writes| renderer.draw_timed(enc, &target.view, [0.0; 4], Some(writes)));
        if sigma == 0.0 { baseline = median; }
        eprintln!("pill height={height}px sigma={sigma}px: median={median:.6}ms p95={p95:.6}ms added={:.6}ms {:?}", median - baseline, renderer.layer_stats());
      }
    }
}

#[test]
fn reduced_gaussian_accuracy_and_resolution_boundary_continuity() {
    let Some(gpu) = Gpu::test_headless() else { return };
    let format = wgpu::TextureFormat::Rgba8Unorm;
    let mut renderer = Renderer::new(&gpu.device, format);
    let target = Offscreen::with_format(&gpu.device, 128, 96, format);
    let mut atlas = crate::text::TextSystem::default().atlas;
    let mut previous: Option<Vec<u8>> = None;
    for sigma in [2.999, 3.001, 4.0, 8.0, 16.0, 24.0, 64.0] {
        renderer.prepare(&gpu.device, &gpu.queue, &mut atlas, &filtered([24.0, 24.0, 80.0, 48.0], sigma), (128, 96));
        let out = pixels(&gpu, &renderer, &target);
        let mut worst = 0;
        for y in 0..96 { for x in 0..128 {
            let c = coverage(x, 24, 104, sigma) * coverage(y, 24, 72, sigma);
            worst = worst.max(out[((y * 128 + x) * 4 + 3) as usize].abs_diff((c * 255.0).round() as u8));
        } }
        eprintln!("sigma={sigma} max alpha error versus full Gaussian={worst}/255");
        assert!(worst <= 3, "sigma={sigma} error={worst}");
        if sigma == 3.001 {
            let before = previous.as_ref().unwrap();
            assert!(out.iter().zip(before).all(|(a,b)| a.abs_diff(*b) <= 1), "resolution boundary must be continuous");
        }
        previous = Some(out);
    }
}

#[test]
fn a_blur_wider_than_64_device_pixels_is_that_wide() {
    let Some(gpu) = Gpu::test_headless() else { return };
    let format = wgpu::TextureFormat::Rgba8Unorm;
    let mut renderer = Renderer::new(&gpu.device, format);
    let (w, h) = (1024u32, 64u32);
    let target = Offscreen::with_format(&gpu.device, w, h, format);
    let mut atlas = crate::text::TextSystem::default().atlas;
    for sigma in [100.0, 200.0] {
        renderer.prepare(&gpu.device, &gpu.queue, &mut atlas, &filtered([462.0, 0.0, 100.0, 64.0], sigma), (w, h));
        let out = pixels(&gpu, &renderer, &target);
        let mut worst = 0;
        for x in 0..w as i32 {
            let c = coverage(x, 462, 562, sigma) * coverage(32, 0, 64, sigma);
            worst = worst.max(out[((32 * w as i32 + x) * 4 + 3) as usize].abs_diff((c * 255.0).round() as u8));
        }
        assert!(worst <= 3, "sigma={sigma} max alpha error versus full Gaussian={worst}/255");
    }
}

#[test]
#[ignore = "manual legacy/4pt/equivalent/capped presence-blur comparison and list GPU cost"]
fn blur_replace_cost_and_appearance() {
    struct State { rows: usize, alpha: f32, sigma: f32, scale: Live<f32> }
    fn view(s: &State, _: &mut Cx<State>) -> El {
        el().fill(Color { r: 0.012, g: 0.012, b: 0.016, a: 1.0 }).children((0..s.rows).map(|i| {
            el().size(300.0, 36.0).absolute(12.0, 12.0 + i as f32 * 48.0)
                .radius(8.0).fill(Color { r: 0.055, g: 0.07, b: 0.10, a: 1.0 })
                .opacity(s.alpha).blur(s.sigma).live_scale(&s.scale)
                .child(el().size(16.0, 16.0).absolute(10.0, 10.0).radius(8.0)
                    .fill(Color { r: 0.08, g: 0.45, b: 0.8, a: 1.0 }))
                .child(crate::text("Replace this row").absolute(36.0, 8.0).color(Color::WHITE))
        }))
    }
    let Some(gpu) = Gpu::test_headless() else { return };
    eprintln!("adapter: {:?}", gpu.adapter.get_info());
    let modes = [("legacy-radius4", 4.0), ("sigma4", 4.0), ("equivalent", 4.0 / 3.0f32.sqrt()),
        ("capped", rune_motion::Transition::blur_replace().insertion.blur)];
    let mut sheet = vec![0u8; 648 * 120 * 4 * modes.len()];
    for rows in [1, 12] {
        let size = (648, (rows as u32 * 48 + 12) * 2);
        let target = Offscreen::new(&gpu.device, size.0, size.1);
        for alpha in [0.25, 0.5, 0.75] {
            let mut renderers = Vec::new();
            for (mode, (_, peak)) in modes.into_iter().enumerate() {
                let mut renderer = Renderer::new(&gpu.device, OFFSCREEN_FORMAT);
                let mut rt = Runtime::new(State { rows, alpha, sigma: peak * (1.0 - alpha),
                    scale: Live::new(0.96 + 0.04 * alpha) }, view,
                    (size.0 as f32 / 2.0, size.1 as f32 / 2.0), Env { scale: 2.0, system_dark: true });
                rt.frame(0.0);
                if mode == 0 {
                    // Reconstruct pre-b3 emission: opacity scopes already existed; radius was
                    // a linear SDF ramp on rects, half-radius added to shadows, no glyph blur.
                    let mut depth = 0;
                    for i in &mut rt.instances {
                        match i.params[1] {
                            KIND_LAYER => { depth += 1; i.params[2] = 0.0; }
                            KIND_LAYER_END => depth -= 1,
                            KIND_RECT if depth > 0 => i.params[2] = 4.0 * (1.0 - alpha) * 2.0,
                            KIND_SHADOW if depth > 0 => i.params[2] += 4.0 * (1.0 - alpha),
                            _ => {},
                        }
                    }
                }
                renderer.prepare(&gpu.device, &gpu.queue, &mut rt.text.atlas, &rt.instances, size);
                if rows == 1 && alpha == 0.5 {
                    let out = pixels(&gpu, &renderer, &target);
                    let start = mode * out.len();
                    sheet[start..start + out.len()].copy_from_slice(&out);
                }
                renderers.push(renderer);
            }
            let samples = interleaved_gpu_times(&gpu, &renderers, &target);
            for (mode, (name, _)) in modes.into_iter().enumerate() {
                let mut times = samples[mode].clone();
                let mut deltas: Vec<_> = times.iter().zip(&samples[0]).map(|(a,b)| a-b).collect();
                times.sort_by(f64::total_cmp); deltas.sort_by(f64::total_cmp);
                eprintln!("blur_replace rows={rows} alpha={alpha} {name}: median={:.6}ms p95={:.6}ms paired-added={:.6}ms per-row={:.6}ms {:?}",
                    times[30], times[56], deltas[30], deltas[30] / rows as f64, renderers[mode].layer_stats());
            }
        }
    }
    if let Some(path) = std::env::var_os("RUNE_TRANSITION_PROOF") {
        write_png(&std::path::PathBuf::from(path), 648, 480, &sheet).unwrap();
    }
}

// Rotate order every sample to avoid attributing a changing shared-worker load to a variant.
fn interleaved_gpu_times(gpu: &Gpu, renderers: &[Renderer], target: &Offscreen) -> Vec<Vec<f64>> {
    let count = 68 * renderers.len() as u32;
    let queries = gpu.device.create_query_set(&wgpu::QuerySetDescriptor { label: None, ty: wgpu::QueryType::Timestamp, count: count * 2 });
    let resolve = gpu.device.create_buffer(&wgpu::BufferDescriptor { label: None, size: u64::from(count) * 16,
        usage: wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC, mapped_at_creation: false });
    let read = gpu.device.create_buffer(&wgpu::BufferDescriptor { label: None, size: u64::from(count) * 16,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ, mapped_at_creation: false });
    for sample in 0..68 {
        for j in 0..renderers.len() {
            let mode = (j + sample) % renderers.len();
            let index = (sample * renderers.len() + mode) as u32;
            let mut enc = gpu.device.create_command_encoder(&Default::default());
            renderers[mode].draw_timed(&mut enc, &target.view, [0.0; 4], Some(wgpu::RenderPassTimestampWrites {
                query_set: &queries, beginning_of_pass_write_index: Some(index * 2), end_of_pass_write_index: Some(index * 2 + 1) }));
            gpu.queue.submit([enc.finish()]);
            gpu.device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        }
    }
    let mut enc = gpu.device.create_command_encoder(&Default::default());
    enc.resolve_query_set(&queries, 0..count * 2, &resolve, 0);
    enc.copy_buffer_to_buffer(&resolve, 0, &read, 0, u64::from(count) * 16);
    gpu.queue.submit([enc.finish()]);
    read.slice(..).map_async(wgpu::MapMode::Read, |_| {});
    gpu.device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    let bytes = read.slice(..).get_mapped_range().unwrap();
    let mut samples = vec![Vec::new(); renderers.len()];
    for (index, b) in bytes.as_chunks::<16>().0.iter().enumerate().skip(8 * renderers.len()) {
        let a = u64::from_le_bytes(b[..8].try_into().unwrap());
        let z = u64::from_le_bytes(b[8..].try_into().unwrap());
        assert!(z >= a && z != 0);
        samples[index % renderers.len()].push((z - a) as f64 * f64::from(gpu.queue.get_timestamp_period()) / 1e6);
    }
    samples
}
