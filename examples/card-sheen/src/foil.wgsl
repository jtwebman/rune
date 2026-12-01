// Holographic foil: sine-wave rainbow bands shifted by the tilt, a diamond checker and value
// noise raising their contrast, and a touch reflection spot, composited source-over onto the
// card. After the sticker shader in bpisano/Sticker.
//
// params, in points where they are lengths:
//   0, 1   tilt offset, 2 scale, 3 colour intensity, 4 contrast, 5 blend factor
//   6, 7   checker scale and intensity, 8, 9 noise scale and intensity
//   10, 11 reflection position (0..1 of the card), 12 its size, 13 its intensity

fn p(i: u32) -> f32 { return layer.params[i / 4u][i % 4u]; }

fn glsl_mod(a: f32, b: f32) -> f32 { return a - b * floor(a / b); }

/// GLSL's smoothstep, written out so a reversed edge pair is defined on every backend.
fn ss(e0: f32, e1: f32, x: f32) -> f32 { let t = clamp((x - e0) / (e1 - e0), 0.0, 1.0); return t * t * (3.0 - 2.0 * t); }

fn random(uv: vec2<f32>) -> f32 { return fract(sin(dot(uv, vec2<f32>(12.9898, 78.233))) * 43758.5453); }

fn brightness(c: vec3<f32>) -> f32 { return c.r * 0.299 + c.g * 0.587 + c.b * 0.114; }

fn noise_pattern(uv: vec2<f32>) -> f32 {
    let i = floor(uv);
    let f = fract(uv);
    let a = random(i);
    let b = random(i + vec2<f32>(1.0, 0.0));
    let c = random(i + vec2<f32>(0.0, 1.0));
    let d = random(i + vec2<f32>(1.0, 1.0));
    let u = smoothstep(vec2<f32>(0.0), vec2<f32>(1.0), f);
    return mix(a, b, u.x) + (c - a) * u.y * (1.0 - u.x) + (d - b) * u.x * u.y;
}

fn increase_contrast(source: vec3<f32>, pattern: f32, intensity: f32) -> vec3<f32> {
    let factor = mix(1.0, intensity, pattern * brightness(source));
    return (source - vec3<f32>(0.5)) * factor + vec3<f32>(0.5);
}

/// The diamond pattern: a checker turned 45 degrees.
fn diamond(uv_in: vec2<f32>, scale: f32) -> f32 {
    let angle = 45.0 * 3.14159265 / 180.0;
    let uv = uv_in * scale;
    let c = cos(angle);
    let s = sin(angle);
    let r = vec2<f32>(c * uv.x - s * uv.y, s * uv.x + c * uv.y);
    return select(1.0, 0.0, glsl_mod(floor(r.x) + floor(r.y), 2.0) == 0.0);
}

fn effect(uv: vec2<f32>, px: vec2<f32>) -> vec4<f32> {
    let frag = px / layer.scale;
    let size = layer.size / layer.scale;
    let offset_px = vec2<f32>(p(0u), p(1u));
    let under = content(uv);

    let tilt_factor = ss(0.0, 50.0, length(offset_px));
    let foil_alpha = clamp(p(5u) * p(3u) * tilt_factor, 0.0, 1.0);

    let reflection_distance = distance(frag / size, vec2<f32>(p(10u), p(11u)));
    let reflection_blur = ss(p(12u) * 0.7, 0.0, reflection_distance);
    let reflection_alpha = clamp(p(13u) * reflection_blur, 0.0, 1.0);

    let coverage = foil_alpha + reflection_alpha - foil_alpha * reflection_alpha;
    if coverage < 0.003 { return under; }

    let aspect = size.x / size.y;
    let offset = offset_px * 0.02;
    let normalized = vec2<f32>(frag.x * aspect, frag.y);
    let foil_uv = frag / size + offset;

    let gradient_noise = random(frag) * 0.1;
    let pattern = diamond(normalized / size * p(6u), p(6u));
    let noise = noise_pattern(frag / size * p(8u));

    let frequency = 6.0 / p(2u);
    let contrast = p(4u);
    let foil = vec3<f32>(
        contrast + 0.3 * sin(foil_uv.x * frequency + foil_uv.y * frequency * 0.5 + gradient_noise),
        contrast + 0.3 * cos(foil_uv.y * frequency - foil_uv.x * frequency * 0.3 + gradient_noise),
        contrast + 0.3 * sin((foil_uv.x + foil_uv.y) * frequency * 0.7 - gradient_noise));

    let checker = increase_contrast(foil, pattern, p(7u));
    let noisy = clamp(increase_contrast(checker, noise, p(9u)), vec3<f32>(0.0), vec3<f32>(1.0));

    let over = vec4<f32>(noisy * (foil_alpha * (1.0 - reflection_alpha)) + vec3<f32>(reflection_alpha), coverage);
    return over + under * (1.0 - over.a);
}
