use rune::render::{Gpu, OFFSCREEN_FORMAT, Offscreen, Renderer};
use rune::{Color, Cx, El, Env, Runtime, el};

use super::*;

const W: f32 = 90.0;
const H: f32 = 126.0;
const SCALE: f32 = 2.0;

struct Pose {
    effect: Effect,
    light: Light,
}

fn decode(v: f32) -> f32 {
    if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
}

/// An sRGB-encoded grey, as Rune's linear `Color`.
fn grey(encoded: f32) -> Color {
    let v = decode(encoded);
    Color { r: v, g: v, b: v, a: 1.0 }
}

/// Black on the left half, encoded grey 0.6 (153) on the right.
fn face() -> El {
    el().size(W, H).fill(Color::BLACK).child(el().absolute(W / 2.0, 0.0).size(W / 2.0, H).fill(grey(0.6)))
}

fn view(p: &Pose, _: &mut Cx<Pose>) -> El {
    p.effect.over(face(), &p.light, [W, H])
}

fn render(effect: Effect, light: Light) -> Option<Vec<u8>> {
    let gpu = Gpu::test_headless()?;
    let (w, h) = ((W * SCALE) as u32, (H * SCALE) as u32);
    let mut rt = Runtime::new(Pose { effect, light }, view, (W, H), Env::new(true, SCALE));
    let mut renderer = Renderer::new(&gpu.device, OFFSCREEN_FORMAT);
    let target = Offscreen::new(&gpu.device, w, h);
    rt.frame(0.0);
    renderer.render_runtime_to_offscreen(&gpu.device, &gpu.queue, &target, &mut rt);
    Some(target.read(&gpu.device))
}

fn at(img: &[u8], x: u32, y: u32) -> [u8; 4] {
    let i = ((y * (W * SCALE) as u32 + x) * 4) as usize;
    [img[i], img[i + 1], img[i + 2], img[i + 3]]
}

/// The gloss shader's arithmetic on the CPU, for one device pixel over an opaque grey `under`.
fn gloss_reference(light: &Light, x: u32, y: u32, under: f32) -> [f32; 3] {
    let q = gloss_params(light, [W, H]);
    let frag = [(x as f32 + 0.5) / SCALE, (y as f32 + 0.5) / SCALE];
    let p = [(frag[0] / W - 0.5) * (W / H), frag[1] / H - 0.5];
    let n = [q[0] * 0.002, q[1] * 0.002];
    let ds = [(p[0] + n[0] * 6.0) * 0.7, p[1] + 0.18 + n[1] * 6.0];
    let d2 = (ds[0] * ds[0] + ds[1] * ds[1]) * q[2];
    let core = (-6.0 * d2).exp();
    let shoulder = 1.0 / (1.0 + 3.0 * d2);
    let dg = [p[0] - 0.16 + n[0] * 9.0, p[1] + 0.26 + n[1] * 9.0];
    let glint = (-15.0 * q[2] * (dg[0] * dg[0] + dg[1] * dg[1])).exp();
    let gr = [p[0] / 3.0 + n[0], p[1] / 3.0 + n[1]];
    let fresnel = gr[0] * gr[0] + gr[1] * gr[1];
    let lit = q[5].clamp(0.0, 1.0);
    let gate = (0.12 + (1.0 - 0.12) * lit) * q[3] * q[4];
    let dot = frag[0] * 0.06711056 + frag[1] * 0.00583715;
    let dither = (52.982_918_9_f64 as f32 * (dot - dot.floor())).fract() - 0.5;
    let light_v = (((0.62 * core + 0.16 * shoulder + 0.5 * glint + 0.5 * fresnel) * gate).clamp(0.0, 1.0) + dither / 255.0).clamp(0.0, 1.0);
    let hue = n[0] * 9.0 - n[1] * 9.0 + p[0] * 0.35 + p[1] * 0.55;
    let deepen = 0.06 * lit * (1.0 - (core * 2.0).min(1.0));
    let alpha = (light_v + deepen).clamp(0.0, 1.0);
    let d = [frag[0] * q[6] + q[8], frag[1] * q[7] + q[9]];
    let dd = d[0] * d[0] + d[1] * d[1];
    let band = 1.0 / (1.0 + 2.5 * dd);
    let core_g = 1.0 / (1.0 + 12.0 * dd);
    let g = (q[10] * band * band + q[11] * core_g * core_g).min(0.75);
    let sheen = [1.0, 0.985, 0.955];
    let glare = [1.0, 0.95, 0.84];
    let mut out = [0.0; 3];
    for c in 0..3 {
        let palette = 0.5 + 0.5 * (std::f32::consts::TAU * (hue + [0.0, 0.33, 0.67][c])).cos();
        let tint = sheen[c] + (palette - sheen[c]) * 0.3 * core;
        let dodged = if under < 0.0009765625 { 0.0 } else { (under / (1.0 - glare[c] * g)).min(1.0) };
        out[c] = tint * light_v + dodged * (1.0 - alpha);
    }
    out
}

#[test]
fn gloss_matches_its_arithmetic_with_the_glare_dodged_beneath_it() {
    // Turned 0.6 rad and tipped: the sheen and the glare are both up.
    let light = Light::at([0.6, 0.3], 0.6);
    assert!(light.glare > 0.1 && light.sheen > 0.9, "{light:?}");
    let Some(img) = render(Effect::Gloss, light) else { return };
    for (x, y) in [(20, 40), (60, 200), (100, 60), (150, 80), (170, 230), (130, 140)] {
        let under = if (x as f32) < W * SCALE / 2.0 { 0.0 } else { 0.6 };
        let want = gloss_reference(&light, x, y, under).map(|v| (v * 255.0).round());
        let got = at(&img, x, y);
        for c in 0..3 {
            assert!((got[c] as f32 - want[c]).abs() <= 2.0, "at ({x}, {y}) got {got:?}, want {want:?}");
        }
        assert_eq!(got[3], 255);
    }
}

#[test]
fn the_glare_lifts_mid_tones_and_leaves_black_alone() {
    // Nearly edge-on the glare is near full; the same pose with it switched off isolates it.
    let light = Light::at([0.0, 0.0], 1.4);
    let Some(with) = render(Effect::Gloss, light) else { return };
    let Some(without) = render(Effect::Gloss, Light { glare: 0.0, ..light }) else { return };
    let (black, mid) = ((40, 120), (140, 120));
    assert_eq!(at(&with, black.0, black.1), at(&without, black.0, black.1));
    let lift = at(&with, mid.0, mid.1)[0] as i32 - at(&without, mid.0, mid.1)[0] as i32;
    assert!(lift >= 8, "the glare lifted mid grey by {lift} levels");
}

#[test]
fn foil_at_rest_draws_the_card_untouched_and_tilted_draws_its_pattern() {
    let Some(rest) = render(Effect::Foil, Light::at([0.0, 0.0], 0.0)) else { return };
    assert_eq!(at(&rest, 40, 120), [0, 0, 0, 255]);
    assert_eq!(at(&rest, 140, 120), [153, 153, 153, 255]);

    let Some(tilted) = render(Effect::Foil, Light::at([1.0, 0.5], 0.0)) else { return };
    // Over black the foil shows its own colour at its blend, at most 0.4 of white.
    let px = at(&tilted, 40, 120);
    assert!(px[..3].iter().all(|&c| c <= 103) && px[..3].iter().any(|&c| c > 0), "foil over black {px:?}");
    let changed = (0..W as u32 * 2).filter(|&x| at(&tilted, x, 60) != at(&rest, x, 60)).count();
    assert_eq!(changed, (W * SCALE) as usize, "every pixel of a row changes under the foil");
}

#[test]
fn foil_reflection_follows_the_turn() {
    // Turned 0.6 rad, the reflection spot sits at x = 0.5 - sin(0.6) / 2 of the card.
    let light = Light::at([0.0, 0.0], 0.6);
    assert!((light.spot[0] - (0.5 - 0.6f32.sin() / 2.0)).abs() < 1e-6);
    let Some(img) = render(Effect::Foil, light) else { return };
    let Some(no_spot) = render(Effect::Foil, Light { reflection: 0.0, ..light }) else { return };
    let spot = ((light.spot[0] * W * SCALE) as u32, (H * SCALE / 2.0) as u32);
    let far = (170, 20);
    let lift = |p: (u32, u32)| at(&img, p.0, p.1)[1] as i32 - at(&no_spot, p.0, p.1)[1] as i32;
    assert!(lift(spot) >= 6, "the spot lifted its centre by {}", lift(spot));
    assert_eq!(lift(far), 0);
}

#[test]
fn sparkle_screens_so_it_only_brightens() {
    let Some(rest) = render(Effect::Sparkle, Light::at([0.0, 0.0], 0.0)) else { return };
    assert_eq!(at(&rest, 140, 120), [153, 153, 153, 255]);
    let Some(tilted) = render(Effect::Sparkle, Light::at([1.0, 0.5], 0.0)) else { return };
    let mut brighter = 0;
    for y in (0..(H * SCALE) as u32).step_by(7) {
        for x in (0..(W * SCALE) as u32).step_by(5) {
            let (a, b) = (at(&rest, x, y), at(&tilted, x, y));
            assert!((0..3).all(|c| b[c] as i32 + 1 >= a[c] as i32), "darker at ({x}, {y}): {a:?} to {b:?}");
            brighter += usize::from(b[..3] != a[..3]);
        }
    }
    assert!(brighter > 500, "{brighter} sampled pixels brightened");
}

