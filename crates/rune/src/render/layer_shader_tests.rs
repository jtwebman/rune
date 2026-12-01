use super::*;
use super::tests::{near, pixels, rgba};
use crate::{Color, Cx, El, Env, Runtime, ShaderLayer, el};

const RED: Color = Color { r: 1.0, g: 0.0, b: 0.0, a: 1.0 };
const BLUE: Color = Color { r: 0.0, g: 0.0, b: 1.0, a: 1.0 };

/// Runs a frame of `rt` and reads back what it drew.
fn snap<S: 'static>(gpu: &Gpu, renderer: &mut Renderer, rt: &mut Runtime<S>, (w, h): (u32, u32)) -> Vec<u8> {
    let target = Offscreen::new(&gpu.device, w, h);
    rt.frame(1.0 / 60.0);
    renderer.prepare_shaders(&rt.paint.shaders);
    renderer.prepare(&gpu.device, &gpu.queue, &mut rt.text.atlas, &rt.instances, (w, h));
    pixels(gpu, renderer, &target)
}

fn at(out: &[u8], w: u32, x: u32, y: u32) -> &[u8] {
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
        }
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

