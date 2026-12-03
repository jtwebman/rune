use super::*;
use super::tests::{near, rgba};
use crate::{Color, Cx, El, Env, Runtime, el};

fn snap<S: 'static>(gpu: &Gpu, renderer: &mut Renderer, rt: &mut Runtime<S>, (w, h): (u32, u32)) -> Vec<u8> {
    let target = Offscreen::new(&gpu.device, w, h);
    rt.frame(1.0 / 60.0);
    renderer.render_runtime_to_offscreen(&gpu.device, &gpu.queue, &target, rt);
    target.read(&gpu.device)
}

fn at(out: &[u8], w: u32, x: u32, y: u32) -> &[u8] {
    let i = ((y * w + x) * 4) as usize;
    &out[i..i + 4]
}

const RED: Color = Color { r: 1.0, g: 0.0, b: 0.0, a: 1.0 };
const BLUE: Color = Color { r: 0.0, g: 0.0, b: 1.0, a: 1.0 };

fn fill(w: f32, color: Color) -> El { el().absolute(0.0, 0.0).size(w, 16.0).fill(color) }

fn cut() -> El { el().absolute(0.0, 0.0).size(32.0, 16.0).destination_out() }

/// Draws `view` with and without a blue backdrop behind it, on each test GPU, and hands
/// `check` the frame and whether the backdrop was there.
fn each_frame(view: fn(&bool, &mut Cx<bool>) -> El, check: impl Fn(&[u8], bool)) {
    for gpu in [Gpu::test_headless(), Gpu::test_headless_wgpu()].into_iter().flatten() {
        for backdrop in [true, false] {
            let mut renderer = Renderer::new(&gpu.device, OFFSCREEN_FORMAT);
            let mut rt = Runtime::new(backdrop, view, (32.0, 16.0), Env::new(true, 1.0));
            rt.transparent = true;
            // The second frame copies what paint can keep.
            for _ in 0..2 { check(&snap(&gpu, &mut renderer, &mut rt, (32, 16)), backdrop); }
        }
    }
}

#[test]
fn a_cut_erases_its_parent_and_not_what_is_behind_it() {
    // A red group with a white cut over its left half: the left half of the group is gone and
    // the blue behind the group shows there, untouched.
    fn view(backdrop: &bool, _: &mut Cx<bool>) -> El {
        let group = el().size(32.0, 16.0).child(fill(32.0, RED)).child(cut().child(fill(16.0, Color::WHITE)));
        el().size(32.0, 16.0).fill(if *backdrop { BLUE } else { Color::TRANSPARENT }).child(group)
    }
    each_frame(view, |out, backdrop| {
        near(at(out, 32, 4, 8), if backdrop { rgba([0.0, 0.0, 1.0, 1.0]) } else { [0; 4] });
        near(at(out, 32, 28, 8), rgba([1.0, 0.0, 0.0, 1.0]));
    });
}

#[test]
fn two_cuts_keep_a_picture_only_inside_the_mask() {
    // The outer cut erases a black cover from which the inner cut erased the mask (the left
    // half): red stays inside the mask, the group is clear outside it, and blue behind the
    // group shows there.
    fn view(backdrop: &bool, _: &mut Cx<bool>) -> El {
        let mask = cut().child(fill(32.0, Color::BLACK)).child(cut().child(fill(16.0, Color::WHITE)));
        let group = el().size(32.0, 16.0).child(fill(32.0, RED)).child(mask);
        el().size(32.0, 16.0).fill(if *backdrop { BLUE } else { Color::TRANSPARENT }).child(group)
    }
    each_frame(view, |out, backdrop| {
        near(at(out, 32, 4, 8), rgba([1.0, 0.0, 0.0, 1.0]));
        near(at(out, 32, 28, 8), if backdrop { rgba([0.0, 0.0, 1.0, 1.0]) } else { [0; 4] });
    });
}
