// A laminated card under a ceiling light: a soft reflection of the panel with a sharp core, a
// glint, a fresnel lift toward the far edge and a faint iridescence, laid over the card with
// source-over. Beneath it, a glare band the card catches as it turns, colour-dodged into the
// card's own colours so its light parts bloom and its dark parts stay dark.
//
// Both were generative overlays composited by the GPU's blend unit; here the layer reads the
// card with `content` and does the same two blends itself, in the same sRGB-encoded space.
//
// params, in points where they are lengths:
//   0, 1   tilt offset (about +-75 from a touch, +-90 from the device, 150 sin(flip) from a turn)
//   2      scale, 3 intensity, 4 blend factor
//   5      how lit the sheen is, 0 to 1
//   6..9   the glare band's affine map from the point position to its scaled offset
//   10, 11 the glare band's and core's weights, already scaled by its strength; both 0 skip it

const TILT_TO_RADIANS: f32 = 0.002;
const SHEEN_TRAVEL: f32 = 6.0;
const GLINT_TRAVEL: f32 = 9.0;
const SHEEN_REST: vec2<f32> = vec2<f32>(0.0, -0.18);
const GLINT_REST: vec2<f32> = vec2<f32>(0.16, -0.26);
const SHEEN_SHAPE: vec2<f32> = vec2<f32>(0.7, 1.0);
const SHEEN_FALLOFF: f32 = 6.0;
const SHOULDER_FALLOFF: f32 = 3.0;
const GLINT_FALLOFF: f32 = 15.0;
const CORE_WEIGHT: f32 = 0.62;
const SHOULDER_WEIGHT: f32 = 0.16;
const GLINT_WEIGHT: f32 = 0.5;
const FRESNEL_WEIGHT: f32 = 0.5;
const DEEPEN: f32 = 0.06;
const REST_FRACTION: f32 = 0.12;
const SHEEN_COLOR: vec3<f32> = vec3<f32>(1.0, 0.985, 0.955);
const HUE_PER_RADIAN: f32 = 9.0;
const HUE_PER_CARD: vec2<f32> = vec2<f32>(0.35, 0.55);
const IRIDESCENCE: f32 = 0.3;
const PALETTE_PHASE: vec3<f32> = vec3<f32>(0.0, 0.33, 0.67);
const TWO_PI: f32 = 6.2831853;

const BAND_FALLOFF: f32 = 2.5;
const CORE_FALLOFF: f32 = 12.0;
const MAX_DODGE: f32 = 0.75;
const GLARE_COLOR: vec3<f32> = vec3<f32>(1.0, 0.95, 0.84);
// Below this a destination channel dodges to 0, as the half-float blend does.
const DODGE_FLOOR: f32 = 0.0009765625;

fn sheen(frag: vec2<f32>, size: vec2<f32>) -> vec4<f32> {
    let offset = layer.params[0].xy;
    let scale = layer.params[0].z;
    let intensity = layer.params[0].w;
    let blend = layer.params[1].x;
    let lit = clamp(layer.params[1].y, 0.0, 1.0);

    let p = (frag / size - 0.5) * vec2<f32>(size.x / size.y, 1.0);
    let n = offset * TILT_TO_RADIANS;

    let d_sheen = (p - SHEEN_REST + n * SHEEN_TRAVEL) * SHEEN_SHAPE;
    let sheen_d2 = dot(d_sheen, d_sheen) * scale;
    let core = exp(-SHEEN_FALLOFF * sheen_d2);
    let shoulder = 1.0 / (1.0 + SHOULDER_FALLOFF * sheen_d2);

    let d_glint = p - GLINT_REST + n * GLINT_TRAVEL;
    let glint = exp(-GLINT_FALLOFF * scale * dot(d_glint, d_glint));

    let grazing = p * (1.0 / 3.0) + n;
    let fresnel = dot(grazing, grazing);

    let gate = mix(REST_FRACTION, 1.0, lit) * intensity * blend;
    var light = clamp((CORE_WEIGHT * core + SHOULDER_WEIGHT * shoulder + GLINT_WEIGHT * glint
        + FRESNEL_WEIGHT * fresnel) * gate, 0.0, 1.0);

    let hue = dot(n, vec2<f32>(HUE_PER_RADIAN, -HUE_PER_RADIAN)) + dot(p, HUE_PER_CARD);
    let palette = 0.5 + 0.5 * cos(TWO_PI * (hue + PALETTE_PHASE));
    let tint = mix(SHEEN_COLOR, palette, IRIDESCENCE * core);

    let deepen = DEEPEN * lit * (1.0 - min(core * 2.0, 1.0));

    let dither = fract(52.9829189 * fract(dot(frag, vec2<f32>(0.06711056, 0.00583715)))) - 0.5;
    light = clamp(light + dither * (1.0 / 255.0), 0.0, 1.0);

    return vec4<f32>(tint * light, clamp(light + deepen, 0.0, 1.0));
}

fn glare(frag: vec2<f32>) -> vec3<f32> {
    let d = frag * layer.params[1].zw + layer.params[2].xy;
    let d2 = dot(d, d);
    let band = 1.0 / (1.0 + BAND_FALLOFF * d2);
    let core = 1.0 / (1.0 + CORE_FALLOFF * d2);
    let g = layer.params[2].z * band * band + layer.params[2].w * core * core;
    return GLARE_COLOR * min(g, MAX_DODGE);
}

/// Colour dodge of an opaque source over premultiplied `dst`, as the W3C separable blend.
fn dodge(dst: vec4<f32>, src: vec3<f32>) -> vec4<f32> {
    if dst.a <= 0.0 { return vec4<f32>(src, 1.0); }
    let d = dst.rgb / dst.a;
    var b = min(vec3<f32>(1.0), d / (1.0 - src));
    b = select(b, vec3<f32>(0.0), d < vec3<f32>(DODGE_FLOOR));
    return vec4<f32>(b * dst.a + src * (1.0 - dst.a), 1.0);
}

fn effect(uv: vec2<f32>, px: vec2<f32>) -> vec4<f32> {
    let frag = px / layer.scale;
    let size = layer.size / layer.scale;
    var under = content(uv);
    if layer.params[2].z != 0.0 || layer.params[2].w != 0.0 {
        under = dodge(under, glare(frag));
    }
    let over = sheen(frag, size);
    return over + under * (1.0 - over.a);
}
