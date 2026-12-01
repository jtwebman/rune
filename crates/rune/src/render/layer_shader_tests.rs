use super::*;
use super::tests::{near, pixels, rgba};
use crate::{Color, Cx, El, Env, Runtime, ShaderLayer, el};

const RED: Color = Color { r: 1.0, g: 0.0, b: 0.0, a: 1.0 };
const BLUE: Color = Color { r: 0.0, g: 0.0, b: 1.0, a: 1.0 };

/// Runs a frame of `rt` and reads back what it drew.
pub(super) fn snap<S: 'static>(gpu: &Gpu, renderer: &mut Renderer, rt: &mut Runtime<S>, (w, h): (u32, u32)) -> Vec<u8> {
    let target = Offscreen::new(&gpu.device, w, h);
    rt.frame(1.0 / 60.0);
    renderer.prepare_shaders(&rt.paint.shaders);
    renderer.prepare(&gpu.device, &gpu.queue, &mut rt.text.atlas, &rt.instances, (w, h));
    pixels(gpu, renderer, &target)
}

pub(super) fn at(out: &[u8], w: u32, x: u32, y: u32) -> &[u8] {
    let i = ((y * w + x) * 4) as usize;
    &out[i..i + 4]
}

const SWAP: &str = "fn effect(uv: vec2<f32>, px: vec2<f32>) -> vec4<f32> { return content(uv).brga; }";

#[test]
fn shader_reads_its_content_and_composites_over_what_is_behind() {
    // A red box whose shader swaps red into green, and makes its right half transparent, over
    // a blue backdrop: green on the left, blue showing through on the right.
    fn view(layer: &ShaderLayer, _: &mut Cx<ShaderLayer>) -> El {
        el().size(32.0, 16.0).fill(BLUE).child(
            el().size(32.0, 16.0).fill(RED).shader(layer, 0.0, &[]))
    }
    let layer = ShaderLayer::new("fn effect(uv: vec2<f32>, px: vec2<f32>) -> vec4<f32> {
        return select(content(uv).brga, vec4<f32>(0.0), uv.x > 0.5);
    }");
    // Rune's own Metal backend where it is the default, then wgpu's backends.
    for gpu in [Gpu::test_headless(), Gpu::test_headless_wgpu()].into_iter().flatten() {
        let mut renderer = Renderer::new(&gpu.device, OFFSCREEN_FORMAT);
        let mut rt = Runtime::new(layer.clone(), view, (32.0, 16.0), Env::new(true, 1.0));
        // A second frame copies what paint can keep; the shader layer must not be kept.
        for _ in 0..2 {
            let out = snap(&gpu, &mut renderer, &mut rt, (32, 16));
            near(at(&out, 32, 4, 8), rgba([0.0, 1.0, 0.0, 1.0]));
            near(at(&out, 32, 28, 8), rgba([0.0, 0.0, 1.0, 1.0]));
            assert_eq!(renderer.layer_stats().targets, 1);
            let input = renderer.layers.targets.iter().flatten().find_map(|t| t.shader.as_ref()).expect("a shader input");
            assert_eq!(input.format().block_copy_size(None), Some(4), "an 8-bit surface's shader layers read 8-bit content");
        }
    }
}

#[test]
fn a_blurred_shader_layer_shades_its_blurred_content() {
    fn view(layer: &ShaderLayer, _: &mut Cx<ShaderLayer>) -> El {
        el().size(64.0, 64.0).fill(BLUE).child(el().size(64.0, 64.0).fill(RED).blur(2.0).shader(layer, 0.0, &[]))
    }
    let layer = ShaderLayer::new(SWAP);
    for gpu in [Gpu::test_headless(), Gpu::test_headless_wgpu()].into_iter().flatten() {
        let mut renderer = Renderer::new(&gpu.device, OFFSCREEN_FORMAT);
        let mut rt = Runtime::new(layer.clone(), view, (64.0, 64.0), Env::new(true, 1.0));
        let out = snap(&gpu, &mut renderer, &mut rt, (64, 64));
        near(at(&out, 64, 32, 32), rgba([0.0, 1.0, 0.0, 1.0]));
        let input = renderer.layers.targets.iter().flatten().find_map(|t| t.shader.as_ref()).expect("a shader input");
        assert!(input.blurred, "a blurred layer copies its target into the input");
    }
}

#[test]
fn params_time_size_and_scale_reach_the_shader() {
    // Each channel reports one input, sRGB-encoded so the readback holds the value as it is.
    fn view(layer: &ShaderLayer, _: &mut Cx<ShaderLayer>) -> El {
        el().size(20.0, 10.0).shader(layer, 0.25, &[0.5, 0.0, 0.0, 0.0, 0.75]).fill(Color::WHITE)
    }
    let Some(gpu) = Gpu::test_headless() else { return };
    let layer = ShaderLayer::new("fn effect(uv: vec2<f32>, px: vec2<f32>) -> vec4<f32> {
        let points = layer.size / layer.scale;
        return vec4<f32>(layer.params[0].x, layer.params[1].x, layer.time + f32(points.x == 20.0 && layer.scale == 2.0) * 0.5, 1.0);
    }");
    let mut renderer = Renderer::new(&gpu.device, OFFSCREEN_FORMAT);
    let mut rt = Runtime::new(layer, view, (20.0, 10.0), Env::new(true, 2.0));
    let out = snap(&gpu, &mut renderer, &mut rt, (40, 20));
    let encoded = |v: f32| (v * 255.0).round() as u8;
    near(at(&out, 40, 10, 10), [encoded(0.5), encoded(0.75), encoded(0.75), 255]);
}

#[test]
fn uv_spans_the_element_and_its_clip_still_applies() {
    // The element is twice as wide as the clip around it: what shows is its left half, with uv
    // still measured across the whole element.
    fn view(layer: &ShaderLayer, _: &mut Cx<ShaderLayer>) -> El {
        el().size(64.0, 8.0).child(
            el().size(32.0, 8.0).clip_rounded(0.0).child(el().size(64.0, 8.0).fill(Color::WHITE).shader(layer, 0.0, &[])))
    }
    let Some(gpu) = Gpu::test_headless() else { return };
    let layer = ShaderLayer::new("fn effect(uv: vec2<f32>, px: vec2<f32>) -> vec4<f32> { return vec4<f32>(uv.x, 0.0, 0.0, 1.0); }");
    let mut renderer = Renderer::new(&gpu.device, OFFSCREEN_FORMAT);
    let mut rt = Runtime::new(layer, view, (64.0, 8.0), Env::new(true, 1.0));
    let out = snap(&gpu, &mut renderer, &mut rt, (64, 8));
    for x in [0u32, 15, 31] {
        let want = ((x as f32 + 0.5) / 64.0 * 255.0).round() as u8;
        near(at(&out, 64, x, 4), [want, 0, 0, 255]);
    }
    near(at(&out, 64, 40, 4), [0; 4]);
}

#[test]
fn a_shader_reads_the_part_of_its_element_a_clip_hides() {
    // A red and blue element twice the width of the clip around it. The shader shows the
    // hidden right half in the visible left half, and a sample past the element's right edge
    // reads that edge, not the empty texels past it.
    fn view(layer: &ShaderLayer, _: &mut Cx<ShaderLayer>) -> El {
        el().size(64.0, 8.0).child(el().size(32.0, 8.0).clip_rounded(0.0).child(
            el().size(64.0, 8.0).shader(layer, 0.0, &[])
                .child(el().absolute(0.0, 0.0).size(32.0, 8.0).fill(RED))
                .child(el().absolute(32.0, 0.0).size(32.0, 8.0).fill(BLUE))))
    }
    let Some(gpu) = Gpu::test_headless() else { return };
    let layer = ShaderLayer::new("fn effect(uv: vec2<f32>, px: vec2<f32>) -> vec4<f32> {
        return select(content(vec2<f32>(uv.x + 0.5, uv.y)), content(vec2<f32>(3.0, uv.y)), uv.x > 0.25);
    }");
    let mut renderer = Renderer::new(&gpu.device, OFFSCREEN_FORMAT);
    let mut rt = Runtime::new(layer, view, (64.0, 8.0), Env::new(true, 1.0));
    let out = snap(&gpu, &mut renderer, &mut rt, (64, 8));
    near(at(&out, 64, 4, 4), rgba([0.0, 0.0, 1.0, 1.0]));
    near(at(&out, 64, 24, 4), rgba([0.0, 0.0, 1.0, 1.0]));
    near(at(&out, 64, 40, 4), [0; 4]);
}

#[test]
fn a_pixelate_shader_follows_its_cell_size() {
    // A vertical ramp pixelated into cells: every pixel in a cell takes the cell's colour, and
    // a larger cell makes larger steps.
    fn view(s: &(ShaderLayer, f32), _: &mut Cx<(ShaderLayer, f32)>) -> El {
        el().size(64.0, 64.0).shader(&s.0, 0.0, &[s.1]).child(el().size(64.0, 64.0).gradient(Color::BLACK, Color::WHITE))
    }
    let Some(gpu) = Gpu::test_headless() else { return };
    let layer = ShaderLayer::new("fn effect(uv: vec2<f32>, px: vec2<f32>) -> vec4<f32> {
        let cell = layer.params[0].x;
        let centre = (floor(px / cell) + 0.5) * cell;
        return content(centre / layer.size);
    }");
    let mut renderer = Renderer::new(&gpu.device, OFFSCREEN_FORMAT);
    let mut runs = Vec::new();
    for cell in [4.0, 16.0] {
        let mut rt = Runtime::new((layer.clone(), cell), view, (64.0, 64.0), Env::new(true, 1.0));
        let out = snap(&gpu, &mut renderer, &mut rt, (64, 64));
        let column: Vec<u8> = (0..64).map(|y| at(&out, 64, 2, y)[0]).collect();
        for y in 0..64 { assert_eq!(column[y], column[y / cell as usize * cell as usize], "cell {cell} at {y}"); }
        assert!(column[63] > column[0], "{column:?}");
        runs.push(column);
    }
    assert_ne!(runs[0][20], runs[1][20]);
}

/// Skia's `BlendMode::difference`, composited over the backdrop it read.
const DIFFERENCE: &str = "fn effect(uv: vec2<f32>, px: vec2<f32>) -> vec4<f32> {
    let s = content(uv);
    let d = backdrop(uv);
    return vec4<f32>(s.rgb + d.rgb * s.a - 2.0 * min(s.rgb * d.a, d.rgb * s.a), s.a);
}";

#[test]
fn a_difference_shader_inverts_what_is_behind_white_and_keeps_white_over_nothing() {
    // White through a difference shader, over a known colour on its left half and nothing on
    // its right.
    const BEHIND: Color = Color { r: 0.2, g: 0.5, b: 0.05, a: 1.0 };
    fn view(layer: &ShaderLayer, _: &mut Cx<ShaderLayer>) -> El {
        el().size(32.0, 16.0).child(el().absolute(0.0, 0.0).size(16.0, 16.0).fill(BEHIND))
            .child(el().absolute(0.0, 0.0).size(32.0, 16.0).fill(Color::WHITE).shader(layer, 0.0, &[]))
    }
    let layer = ShaderLayer::new(DIFFERENCE).reads_backdrop();
    let behind = rgba([BEHIND.r, BEHIND.g, BEHIND.b, 1.0]);
    for gpu in [Gpu::test_headless(), Gpu::test_headless_wgpu()].into_iter().flatten() {
        let mut renderer = Renderer::new(&gpu.device, OFFSCREEN_FORMAT);
        let mut rt = Runtime::new(layer.clone(), view, (32.0, 16.0), Env::new(true, 1.0));
        for _ in 0..2 {
            let out = snap(&gpu, &mut renderer, &mut rt, (32, 16));
            near(at(&out, 32, 4, 8), [255 - behind[0], 255 - behind[1], 255 - behind[2], 255]);
            near(at(&out, 32, 28, 8), [255; 4]);
        }
    }
}

#[test]
fn a_difference_shader_reads_a_shader_layer_behind_it_inside_its_group() {
    // Inside a half-faded group, a red box a shader turns green sits under the left half of a
    // white difference layer. The backdrop is the group's own green, so the left half is
    // magenta and the right half white, each at the group's half opacity.
    fn view(layer: &ShaderLayer, _: &mut Cx<ShaderLayer>) -> El {
        let swap = ShaderLayer::new(SWAP);
        el().size(32.0, 16.0).fill(BLUE).child(el().size(32.0, 16.0).layer_opacity(0.5)
            .child(el().absolute(0.0, 0.0).size(16.0, 16.0).fill(RED).shader(&swap, 0.0, &[]))
            .child(el().absolute(0.0, 0.0).size(32.0, 16.0).fill(Color::WHITE).shader(layer, 0.0, &[])))
    }
    let layer = ShaderLayer::new(DIFFERENCE).reads_backdrop();
    for gpu in [Gpu::test_headless(), Gpu::test_headless_wgpu()].into_iter().flatten() {
        let mut renderer = Renderer::new(&gpu.device, OFFSCREEN_FORMAT);
        let mut rt = Runtime::new(layer.clone(), view, (32.0, 16.0), Env::new(true, 1.0));
        let out = snap(&gpu, &mut renderer, &mut rt, (32, 16));
        // Half of magenta and half of white, each over the blue behind the group.
        near(at(&out, 32, 4, 8), [128, 0, 255, 255]);
        near(at(&out, 32, 28, 8), [128, 128, 255, 255]);
    }
}

#[test]
fn a_shader_the_device_refuses_draws_its_element_plain() {
    fn view(layer: &ShaderLayer, _: &mut Cx<ShaderLayer>) -> El {
        el().size(16.0, 16.0).fill(RED).shader(layer, 0.0, &[])
    }
    let Some(gpu) = Gpu::test_headless() else { return };
    let broken = ShaderLayer::new("fn effect(uv: vec2<f32>) -> vec4<f32> { return missing(uv); }");
    let mut renderer = Renderer::new(&gpu.device, OFFSCREEN_FORMAT);
    let mut rt = Runtime::new(broken, view, (16.0, 16.0), Env::new(true, 1.0));
    for _ in 0..2 {
        let out = snap(&gpu, &mut renderer, &mut rt, (16, 16));
        near(at(&out, 16, 8, 8), rgba([1.0, 0.0, 0.0, 1.0]));
    }
}

#[test]
fn an_element_without_a_shader_takes_no_layer() {
    fn view(_: &ShaderLayer, _: &mut Cx<ShaderLayer>) -> El { el().size(16.0, 16.0).fill(Color::WHITE) }
    let Some(gpu) = Gpu::test_headless() else { return };
    let mut renderer = Renderer::new(&gpu.device, OFFSCREEN_FORMAT);
    let mut rt = Runtime::new(ShaderLayer::new(SWAP), view, (16.0, 16.0), Env::new(true, 1.0));
    let _ = snap(&gpu, &mut renderer, &mut rt, (16, 16));
    assert_eq!(renderer.layer_stats().targets, 0);
    assert!(rt.paint.shaders.is_empty());
}


/// Manual GPU cost of a 360x504 pt element at 2x through a 21-tap radial zoom shader, against
/// the same element plain: `cargo test -p rune --profile perf --lib shader_layer_cost -- --ignored --nocapture`.
#[test]
#[ignore = "manual GPU cost of a full-card shader layer at 2x"]
fn shader_layer_cost() {
    const ZOOM: &str = "fn effect(uv: vec2<f32>, px: vec2<f32>) -> vec4<f32> {
        var c = vec3<f32>(0.0);
        var total = 0.0;
        for (var t = 0.0; t <= 20.0; t += 1.0) {
            let p = t / 20.0;
            let w = p - p * p;
            c += content(uv + (vec2<f32>(0.5) - uv) * p * 0.1).rgb * w;
            total += w;
        }
        return vec4<f32>(c / total, 1.0);
    }";
    fn view(layer: &Option<ShaderLayer>, _: &mut Cx<Option<ShaderLayer>>) -> El {
        let rows = (0..42).map(|i| el().w_full().h(12.0).fill(crate::oklch(0.7, 0.16, (i as f32 * 47.0) % 360.0)));
        let card = crate::col().size(360.0, 504.0).children(rows);
        match layer { Some(layer) => card.shader(layer, 0.0, &[]), None => card }
    }
    fn gpu_ms(gpu: &Gpu, renderer: &Renderer, view: &wgpu::TextureView) -> f64 {
        const K: u32 = 24;
        let mut enc = gpu.device.create_command_encoder(&Default::default());
        for _ in 0..K { renderer.draw(&mut enc, view, [1.0; 4]); }
        let commands = enc.finish();
        gpu.device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        let t0 = crate::time::now();
        gpu.queue.submit([commands]);
        gpu.device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        t0.elapsed().as_secs_f64() * 1000.0 / f64::from(K)
    }
    let Some(gpu) = Gpu::test_headless() else { return };
    let size = (720, 1008);
    let target = Offscreen::new(&gpu.device, size.0, size.1);
    let mut sides: Vec<_> = [None, Some(ShaderLayer::new(ZOOM))].into_iter().map(|layer| {
        let shaded = layer.is_some();
        let mut rt = Runtime::new(layer, view, (360.0, 504.0), Env::new(true, 2.0));
        rt.frame(0.0);
        let mut renderer = Renderer::new(&gpu.device, OFFSCREEN_FORMAT);
        renderer.prepare_shaders(&rt.paint.shaders);
        renderer.prepare(&gpu.device, &gpu.queue, &mut rt.text.atlas, &rt.instances, size);
        (shaded, renderer, Vec::new())
    }).collect();
    for round in 0..12 {
        for (_, renderer, ms) in &mut sides {
            let t = gpu_ms(&gpu, renderer, &target.view);
            if round > 1 { ms.push(t); }
        }
    }
    for (shaded, _, mut ms) in sides {
        ms.sort_by(f64::total_cmp);
        eprintln!("shader={shaded}: gpu {:.4} ms a frame (median of {})", ms[ms.len() / 2], ms.len());
    }
}
