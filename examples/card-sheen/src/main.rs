//! A card whose gloss, holographic foil or sparkle foil follows the pointer as a tilt. Click to
//! change the effect, drag sideways to turn the card. `-- --snap card.png --scene foil` renders
//! it headless.

#![forbid(unsafe_code)]

use card_sheen::{Effect, Light};
use rune::{AppSpec, Color, Cx, Drag, El, Phase, PointerEvent, Transform3d, Tx, el};

const W: f32 = 360.0;
const H: f32 = 504.0;
const MARGIN: f32 = 60.0;

struct State {
    effect: Effect,
    gravity: [f32; 2],
    flip: f32,
}

/// Linear light, as Rune's colours are.
const fn rgb(r: f32, g: f32, b: f32) -> Color {
    Color { r, g, b, a: 1.0 }
}

fn card_face() -> El {
    let stripe = |y: f32, c: Color| el().absolute(0.0, y).size(W, 72.0).fill(c);
    el().size(W, H).linear_gradient(std::f32::consts::PI, [(0.0, rgb(0.05, 0.08, 0.3)), (1.0, rgb(0.6, 0.1, 0.2))])
        .child(stripe(120.0, rgb(0.9, 0.75, 0.2)))
        .child(stripe(300.0, rgb(0.02, 0.02, 0.02)))
}

fn view(s: &State, _: &mut Cx<State>) -> El {
    let light = Light::at(s.gravity, s.flip);
    let mut m = Transform3d::IDENTITY.to_cols_array();
    m[11] = 0.001;
    let turn = Transform3d::from_cols_array(m) * Transform3d::rotate_y(s.flip - s.gravity[0] * 0.09)
        * Transform3d::rotate_x(s.gravity[1] * 0.09);
    let card = el().absolute(MARGIN, MARGIN).size(W, H).transform_3d(turn).clip_rounded(13.0)
        .child(s.effect.over(card_face(), &light, [W, H]));
    el().size(W + 2.0 * MARGIN, H + 2.0 * MARGIN).fill(Color::BLACK)
        .on_pointer_move_local(|s: &mut State, e: PointerEvent, _: &mut Tx| {
            s.gravity = [(e.x - MARGIN - W / 2.0) / (W / 2.0), (e.y - MARGIN - H / 2.0) / (H / 2.0)].map(|g| g.clamp(-1.0, 1.0));
        })
        .on_drag(|s: &mut State, d: &mut Drag, _: &mut Tx| match d.phase {
            Phase::Up => s.flip = 0.0,
            _ => s.flip = (-d.dx / W * std::f32::consts::PI).clamp(-1.4, 1.4),
        })
        .on_press(|s: &mut State| {
            s.effect = match s.effect { Effect::Gloss => Effect::Foil, Effect::Foil => Effect::Sparkle, Effect::Sparkle => Effect::Gloss };
        })
        .child(card)
}

fn main() {
    rune::run(AppSpec::<State> {
        scenes: &[
            ("gloss", |s| { s.gravity = [0.6, 0.3]; s.flip = 0.6 }),
            ("foil", |s| { s.effect = Effect::Foil; s.gravity = [0.6, 0.3] }),
            ("sparkle", |s| { s.effect = Effect::Sparkle; s.gravity = [0.6, 0.3] }),
        ],
        ..AppSpec::new("Card sheen", (W + 2.0 * MARGIN, H + 2.0 * MARGIN), || State { effect: Effect::Gloss, gravity: [0.0; 2], flip: 0.0 }, view)
    });
}
