//! A trading card's gloss, holographic foil and sparkle foil as element shader layers
//! (`El::shader`), lit by the card's tilt and flip.

#![forbid(unsafe_code)]

use std::sync::OnceLock;

use rune::{El, ShaderLayer};

pub const GLOSS_WGSL: &str = include_str!("gloss.wgsl");
pub const FOIL_WGSL: &str = include_str!("foil.wgsl");
pub const SPARKLE_WGSL: &str = include_str!("sparkle.wgsl");

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Effect {
    Gloss,
    Foil,
    Sparkle,
}

/// What lights the card, the same for every pixel.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Light {
    /// How far the pattern and highlights travel, in points.
    pub offset: [f32; 2],
    /// How lit the gloss is, 0 to 1.
    pub sheen: f32,
    /// How strong the gloss's turning glare is, 0 to 1.
    pub glare: f32,
    /// Where the reflection spot sits, 0..1 across the card.
    pub spot: [f32; 2],
    /// How bright the foils' reflection spot is.
    pub reflection: f32,
}

/// Points of travel per unit of normalised gravity: 75 at an intensity of 1.2.
const DEVICE_TRAVEL: f32 = 90.0;
/// Points of travel across a full edge-on turn.
const FLIP_TRAVEL: f32 = 150.0;
/// Device travel at which the gloss is fully lit.
const DEVICE_FULL_LIGHT: f32 = 50.0;
/// The share of a turn's full glare that a fully lit tilt catches.
const TILT_GLARE: f32 = 0.3;
const LIGHT_INTENSITY: f32 = 0.2;

impl Light {
    /// A card held at `gravity` (normalised, about -1..1 per axis) and turned `flip` radians
    /// about its vertical axis, at rest, with no finger on it.
    pub fn at(gravity: [f32; 2], flip: f32) -> Self {
        let device = gravity.map(|g| g * DEVICE_TRAVEL);
        let ramp = (device[0].hypot(device[1]) / DEVICE_FULL_LIGHT).clamp(0.0, 1.0);
        let device_light = ramp * ramp * (3.0 - 2.0 * ramp);
        let sweep = flip.sin();
        let turn_light = sweep * sweep;
        Self {
            offset: [device[0] + sweep * FLIP_TRAVEL, device[1]],
            sheen: turn_light.max(device_light),
            glare: (turn_light * turn_light).max(TILT_GLARE * device_light),
            // The highlight travels against the receding edge.
            spot: [0.5 - sweep * 0.5, 0.5],
            reflection: LIGHT_INTENSITY * turn_light,
        }
    }
}

const SCALE: f32 = 2.0;
const INTENSITY: f32 = 0.8;
const BLEND: f32 = 0.5;
/// Below this the glare lifts a highlight by under one 8-bit level, so it is skipped.
const GLARE_FLOOR: f32 = 0.005;

/// The gloss's params for a card of `size` points.
pub fn gloss_params(light: &Light, size: [f32; 2]) -> [f32; 12] {
    let [w, h] = size;
    let mut glare = [0.0; 6];
    if light.glare > GLARE_FLOOR {
        // The glare band, folded into an affine map from the point position to its scaled
        // offset: it rests 0.06 card heights above centre and slides 0.0016 card heights per
        // point of offset, and reads tall and narrow.
        let reach = SCALE.sqrt();
        let (sx, sy) = (reach, 0.42 * reach);
        let ox = light.offset[0] * 0.0016 - 0.5 * w / h;
        let oy = light.offset[1] * 0.0016 - 0.5 + 0.06;
        let strength = light.glare * INTENSITY * BLEND;
        glare = [sx / h, sy / h, ox * sx, oy * sy, strength * 1.1, strength * 0.9];
    }
    let [a, b, c, d, e, f] = glare;
    [light.offset[0], light.offset[1], SCALE, INTENSITY, BLEND, light.sheen, a, b, c, d, e, f]
}

pub fn foil_params(light: &Light) -> [f32; 14] {
    [light.offset[0], light.offset[1], SCALE, INTENSITY, 0.9, BLEND, 6.0, 1.1, 400.0, 0.8,
        light.spot[0], light.spot[1], 0.4, light.reflection]
}

pub fn sparkle_params(light: &Light) -> [f32; 15] {
    [light.spot[0], light.spot[1], light.offset[0], light.offset[1], 0.9, 0.85, 4.0, 0.6,
        35.0, 0.5, 2.0, light.spot[0], light.spot[1], 0.4, light.reflection]
}

impl Effect {
    /// The effect's layer. One per effect for the process, since pipelines are kept per layer.
    pub fn layer(self) -> &'static ShaderLayer {
        static LAYERS: OnceLock<[ShaderLayer; 3]> = OnceLock::new();
        let layers = LAYERS.get_or_init(|| [GLOSS_WGSL, FOIL_WGSL, SPARKLE_WGSL].map(ShaderLayer::new));
        &layers[self as usize]
    }

    /// `card`, `size` points, under this effect lit by `light`.
    pub fn over(self, card: El, light: &Light, size: [f32; 2]) -> El {
        match self {
            Self::Gloss => card.shader(self.layer(), 0.0, &gloss_params(light, size)),
            Self::Foil => card.shader(self.layer(), 0.0, &foil_params(light)),
            Self::Sparkle => card.shader(self.layer(), 0.0, &sparkle_params(light)),
        }
    }
}

#[cfg(test)]
mod tests;
