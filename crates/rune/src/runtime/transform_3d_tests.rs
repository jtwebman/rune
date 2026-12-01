use std::f32::consts::PI;

use crate::Color;
use crate::color::hex;
use crate::render::{Gpu, Offscreen, Proj, Renderer};
use crate::{Cx, El, Env, Runtime, Transform3d, el};

const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
const W: u32 = 400;
const H: u32 = 300;

fn render_gpu<S: 'static>(rt: &mut Runtime<S>) -> Option<Vec<u8>> {
    let gpu = Gpu::test_headless()?;
    let mut renderer = Renderer::new(&gpu.device, FORMAT);
    renderer.set_srgb_blend(rt.srgb_blend());
    let target = Offscreen::with_format(&gpu.device, W, H, FORMAT);
    renderer.prepare(&gpu.device, &gpu.queue, &mut rt.text.atlas, &rt.instances, (W, H));
    let mut enc = gpu.device.create_command_encoder(&Default::default());
    renderer.draw(&mut enc, &target.view, [0.0, 0.0, 0.0, 1.0]);
    target.copy(&mut enc);
    renderer.submit(&gpu.queue, enc);
    Some(target.read(&gpu.device))
}

fn px(img: &[u8], x: f32, y: f32) -> [u8; 3] {
    let i = ((y as u32 * W + x as u32) * 4) as usize;
    [img[i], img[i + 1], img[i + 2]]
}

fn count(img: &[u8], rgb: [u8; 3]) -> usize {
    img.as_chunks::<4>().0.iter().filter(|p| p[..3] == rgb).count()
}

/// Where the point `local` of a 200×100 box at (100, 100), turned by `t` about its centre, lands.
fn project(t: Transform3d, local: [f32; 2]) -> [f32; 2] {
    Proj::from_mat4(&t.to_cols_array(), [200.0, 150.0], 1.0).apply([100.0 + local[0], 100.0 + local[1]]).expect("in front of the eye")
}

fn quad_area(t: Transform3d) -> f32 {
    let c = [[0.0, 0.0], [200.0, 0.0], [200.0, 100.0], [0.0, 100.0]].map(|p| project(t, p));
    (0..4).map(|k| { let (a, b) = (c[k], c[(k + 1) % 4]); a[0] * b[1] - b[0] * a[1] }).sum::<f32>().abs() * 0.5
}

fn rgb(s: &str) -> Color {
    hex(s).expect("a colour")
}

fn card(t: &Transform3d, _: &mut Cx<Transform3d>) -> El {
    el().w_full().h_full().child(el().absolute(100.0, 100.0).size(200.0, 100.0).fill(rgb("#ff0000")).transform_3d(*t))
}

#[test]
fn projection_math_round_trips() {
    let t = Transform3d::perspective(500.0) * Transform3d::rotate_x(0.3) * Transform3d::rotate_y(-0.7);
    let m = Proj::from_mat4(&t.to_cols_array(), [50.0, 40.0], 2.0);
    let inv = m.inverse().expect("invertible");
    for p in [[0.0, 0.0], [120.0, -30.0], [77.5, 64.25]] {
        let back = inv.apply(m.apply(p).unwrap()).unwrap();
        assert!((back[0] - p[0]).abs() < 1e-3 && (back[1] - p[1]).abs() < 1e-3, "{p:?} came back as {back:?}");
    }
    assert!(!m.mirrored());
    assert!(Proj::from_mat4(&(Transform3d::perspective(500.0) * Transform3d::rotate_y(PI - 0.2)).to_cols_array(), [0.0; 2], 1.0).mirrored());
    // CSS: rotateY(a) swings the right edge away, so it lands nearer the middle than the left edge.
    let r = Transform3d::perspective(400.0) * Transform3d::rotate_y(0.5);
    let (left, right) = (project(r, [0.0, 50.0]), project(r, [200.0, 50.0]));
    assert!(200.0 - left[0] > right[0] - 200.0, "left {left:?} right {right:?}");
    assert!((left[0] - (200.0 - 100.0 * 0.5f32.cos() / (1.0 - 100.0 * 0.5f32.sin() / 400.0))).abs() < 1e-3);
}

#[test]
fn a_tilted_card_draws_exactly_its_projected_quad() {
    let t = Transform3d::perspective(400.0) * Transform3d::rotate_x(0.35) * Transform3d::rotate_y(0.6);
    let mut rt = Runtime::new(t, card, (W as f32, H as f32), Env::new(true, 1.0));
    rt.frame(0.0);
    let Some(img) = render_gpu(&mut rt) else { return };
    let red = count(&img, [255, 0, 0]) as f32;
    let area = quad_area(t);
    // Every pixel wholly inside the projected quad is red; its edges are antialiased.
    let edge = 2.0 * (2.0 * (200.0 + 100.0));
    assert!(red > area - edge && red < area, "{red} solid red pixels for a quad of {area}");
    let near_left = project(t, [4.0, 50.0]);
    assert_eq!(px(&img, near_left[0], near_left[1]), [255, 0, 0], "near the left edge at {near_left:?}");
    // The near corner reaches past the upright box, so the quad itself is projected.
    let corner = (0..20).map(|k| project(t, [3.0 + k as f32 * 0.5, 3.0])).find(|p| p[0] < 100.0 || p[1] < 100.0).expect("a corner outside the box");
    assert_eq!(px(&img, corner[0], corner[1]), [255, 0, 0], "outside the upright box at {corner:?}");
    let past_right = project(t, [204.0, 50.0]);
    assert_eq!(px(&img, past_right[0], past_right[1]), [0, 0, 0], "past the right edge at {past_right:?}");
}

#[test]
fn a_flipped_card_shows_its_back_the_right_way_round() {
    fn view(angle: &f32, _: &mut Cx<f32>) -> El {
        let t = Transform3d::perspective(400.0) * Transform3d::rotate_y(*angle);
        el().w_full().h_full().child(
            el().key("card").absolute(100.0, 100.0).size(200.0, 100.0).transform_3d(t)
                .child(el().absolute(0.0, 0.0).size(200.0, 100.0).fill(rgb("#ff0000")).backface_hidden(true))
                .child(el().absolute(0.0, 0.0).size(200.0, 100.0).fill(rgb("#0000ff")).backface_hidden(true)
                    .transform_3d(Transform3d::rotate_y(PI))
                    .child(el().absolute(10.0, 10.0).size(30.0, 30.0).fill(rgb("#00ff00")))),
        )
    }
    let mut rt = Runtime::new(0.3f32, view, (W as f32, H as f32), Env::new(true, 1.0));
    rt.frame(0.0);
    let Some(front) = render_gpu(&mut rt) else { return };
    assert_eq!(px(&front, 200.0, 150.0), [255, 0, 0], "front faces the viewer at 0.3 rad");
    assert_eq!(count(&front, [0, 0, 255]), 0, "the back is hidden");

    let flip = PI - 0.3;
    rt.update(|a, _| *a = flip);
    rt.frame(0.0);
    let back = render_gpu(&mut rt).expect("a GPU rendered the front");
    assert_eq!(px(&back, 200.0, 150.0), [0, 0, 255], "the back faces the viewer past half a turn");
    assert_eq!(count(&back, [255, 0, 0]), 0, "the front is hidden");
    // The back's own top-left marker shows at the card's top-left on screen, not mirrored.
    let card = Transform3d::perspective(400.0) * Transform3d::rotate_y(flip) * Transform3d::rotate_y(PI);
    let marker = project(card, [25.0, 25.0]);
    assert!(marker[0] < 200.0, "marker centre {marker:?} is on the left");
    assert_eq!(px(&back, marker[0], marker[1]), [0, 255, 0], "marker at {marker:?}");
}

#[test]
fn hits_follow_the_projection_and_skip_a_hidden_face() {
    #[derive(Default)]
    struct State { hits: Vec<&'static str> }
    let t = Transform3d::perspective(400.0) * Transform3d::rotate_y(0.9);
    fn view(_: &State, _: &mut Cx<State>) -> El {
        let t = Transform3d::perspective(400.0) * Transform3d::rotate_y(0.9);
        el().w_full().h_full()
            .child(el().absolute(100.0, 100.0).size(200.0, 100.0).transform_3d(t)
                .on_press(|s: &mut State| s.hits.push("card")))
            .child(el().absolute(100.0, 100.0).size(200.0, 100.0).transform_3d(Transform3d::rotate_y(PI))
                .backface_hidden(true).on_press(|s: &mut State| s.hits.push("hidden")))
    }
    let mut rt = Runtime::new(State::default(), view, (W as f32, H as f32), Env::new(true, 1.0));
    rt.frame(0.0);
    let tap = |rt: &mut Runtime<State>, [x, y]: [f32; 2]| {
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.0);
    };
    // Inside the upright box but past the turned card's right edge: nothing takes it.
    let past = project(t, [210.0, 50.0]);
    assert!(past[0] < 300.0, "{past:?} sits inside the upright box");
    tap(&mut rt, past);
    // Inside the turned card, near its left edge.
    tap(&mut rt, project(t, [10.0, 50.0]));
    assert_eq!(rt.state.hits, ["card"]);
}

#[test]
fn a_shader_under_a_projection_runs_over_its_own_element_only() {
    // A near-flat projection keeps its first coefficient near 1, where a shader layer's record
    // keeps its shader's number: the projected parent must not take the child's shader.
    fn view(t: &Transform3d, _: &mut Cx<Transform3d>) -> El {
        let red = crate::ShaderLayer::new("fn effect(uv: vec2<f32>, px: vec2<f32>) -> vec4<f32> { return vec4<f32>(1.0, 0.0, 0.0, 1.0); }");
        el().w_full().h_full().child(el().absolute(100.0, 100.0).size(200.0, 100.0).transform_3d(*t)
            .child(el().absolute(50.0, 25.0).size(100.0, 50.0).fill(Color::WHITE).shader(&red, 0.0, &[])))
    }
    let mut p = Transform3d::IDENTITY.to_cols_array();
    p[11] = 0.001;
    let perspective = Transform3d::from_cols_array(p);
    for t in [perspective, perspective * Transform3d::rotate_y(-0.09) * Transform3d::rotate_x(0.09)] {
        let Some(gpu) = Gpu::test_headless() else { return };
        let mut rt = Runtime::new(t, view, (W as f32, H as f32), Env::new(true, 1.0));
        let mut renderer = Renderer::new(&gpu.device, crate::render::OFFSCREEN_FORMAT);
        let target = Offscreen::new(&gpu.device, W, H);
        rt.frame(0.0);
        renderer.render_runtime_to_offscreen(&gpu.device, &gpu.queue, &target, &mut rt);
        let img = target.read(&gpu.device);
        let red = img.as_chunks::<4>().0.iter().filter(|p| p[0] > 128 && p[1] < 64).count();
        assert!((4600..=5600).contains(&red), "{red} red pixels for a 100×50 element, turned slightly");
        assert_eq!(px(&img, 110.0, 110.0), [0, 0, 0], "the parent's own area stays clear");
    }
}
