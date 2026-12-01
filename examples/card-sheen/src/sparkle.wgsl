// Sparkle foil: three parallax glitter fields over a repeating rainbow, a cyan spot and two
// glare spots that follow the light, and a faint holographic wash, all revealed by the tilt and
// screened onto the card. After the CSS "cosmos holo" trading card effect.
//
// params, in points where they are lengths:
//   0, 1   light position (0..1 of the card), 2, 3 tilt offset
//   4      intensity, 5 blend factor, 6 rainbow scale, 7 glare intensity
//   8, 9   sparkle scale and density, 10 sparkle brightness
//   11, 12 reflection position, 13 its size, 14 its intensity

fn p(i: u32) -> f32 { return layer.params[i / 4u][i % 4u]; }

fn ss(e0: f32, e1: f32, x: f32) -> f32 { let t = clamp((x - e0) / (e1 - e0), 0.0, 1.0); return t * t * (3.0 - 2.0 * t); }

fn glsl_mod(a: f32, b: f32) -> f32 { return a - b * floor(a / b); }

fn hash21(q: vec2<f32>) -> f32 { return fract(sin(dot(q, vec2<f32>(12.9898, 78.233))) * 43758.5453); }

fn discs(q: vec2<f32>, scale: f32, density: f32, max_radius: f32, seed: f32) -> f32 {
    let cell = floor(q * scale);
    let local = fract(q * scale);
    if hash21(cell + seed) > density { return 0.0; }
    let jitter = vec2<f32>(hash21(cell + seed + 7.1), hash21(cell + seed + 13.7)) * 0.5 + 0.25;
    let radius = max_radius * (0.4 + 0.6 * hash21(cell + seed + 29.3));
    let bright = 0.4 + 0.6 * hash21(cell + seed + 41.9);
    return ss(radius, radius * 0.3, length(local - jitter)) * bright;
}

fn stars(q: vec2<f32>, scale: f32, density: f32, seed: f32) -> f32 {
    let cell = floor(q * scale);
    let local = fract(q * scale);
    if hash21(cell + seed) > density { return 0.0; }
    let jitter = vec2<f32>(hash21(cell + seed + 3.3), hash21(cell + seed + 17.2)) * 0.4 + 0.3;
    let bright = 0.5 + 0.5 * hash21(cell + seed + 53.7);
    let d = abs(local - jitter);
    let diamond = ss(0.22, 0.0, d.x + d.y);
    let arms = ss(0.02, 0.0, d.x) * ss(0.34, 0.0, d.y) + ss(0.02, 0.0, d.y) * ss(0.34, 0.0, d.x);
    return clamp(diamond + arms * 0.7, 0.0, 1.0) * bright;
}

fn glitter(q: vec2<f32>, seed: f32, density_mul: f32) -> f32 {
    let density = clamp(p(9u) * density_mul, 0.0, 1.0);
    let specks = discs(q, p(8u), density, 0.16, seed);
    let medium = discs(q, p(8u) * 0.32, density * 0.55, 0.24, seed + 101.0);
    let star = stars(q, p(8u) * 0.16, density * 0.3, seed + 211.0);
    return clamp((specks + medium * 0.9 + star) * p(10u) * 0.5, 0.0, 1.0);
}

fn hsl(h: f32, s: f32, l: f32) -> vec3<f32> {
    let c = (1.0 - abs(2.0 * l - 1.0)) * s;
    let x = c * (1.0 - abs(glsl_mod(h / 60.0, 2.0) - 1.0));
    let m = l - c * 0.5;
    var rgb: vec3<f32>;
    if h < 60.0 { rgb = vec3<f32>(c, x, 0.0); }
    else if h < 120.0 { rgb = vec3<f32>(x, c, 0.0); }
    else if h < 180.0 { rgb = vec3<f32>(0.0, c, x); }
    else if h < 240.0 { rgb = vec3<f32>(0.0, x, c); }
    else if h < 300.0 { rgb = vec3<f32>(x, 0.0, c); }
    else { rgb = vec3<f32>(c, 0.0, x); }
    return rgb + m;
}

fn stop(i: i32) -> vec3<f32> {
    var hue = array<f32, 6>(53.0, 93.0, 176.0, 228.0, 283.0, 326.0);
    var sat = array<f32, 6>(0.65, 0.56, 0.54, 0.59, 0.60, 0.59);
    var light = array<f32, 6>(0.60, 0.50, 0.49, 0.55, 0.55, 0.51);
    // The 12 stops are symmetric: 6..11 mirror 5..0.
    let k = select(i, 11 - i, i > 5);
    return hsl(hue[k], sat[k], light[k]);
}

fn rainbow(uv: vec2<f32>, scale: f32, shift: f32) -> vec3<f32> {
    let angle = radians(82.0);
    let t = fract(dot(uv, vec2<f32>(cos(angle), sin(angle))) * scale + shift);
    let segment = t * 11.0;
    let idx = i32(floor(segment));
    let f = fract(segment);
    let next = min(idx + 1, 11);
    return mix(stop(idx), stop(next), smoothstep(0.0, 1.0, f));
}

fn screen(a: vec3<f32>, b: vec3<f32>) -> vec3<f32> { return 1.0 - (1.0 - a) * (1.0 - b); }

fn css_filter(c_in: vec3<f32>, bright: f32, contrast: f32, saturation: f32) -> vec3<f32> {
    var c = c_in * bright;
    c = (c - 0.5) * contrast + 0.5;
    let lum = dot(c, vec3<f32>(0.299, 0.587, 0.114));
    c = mix(vec3<f32>(lum), c, saturation);
    return clamp(c, vec3<f32>(0.0), vec3<f32>(1.0));
}

fn effect(uv: vec2<f32>, px: vec2<f32>) -> vec4<f32> {
    let frag = px / layer.scale;
    let size = layer.size / layer.scale;
    let under = content(uv);
    let card = frag / size;
    let offset = vec2<f32>(p(2u), p(3u));

    let reveal = ss(0.0, 40.0, length(offset));
    if reveal < 0.001 { return under; }

    let shift = (offset.x + offset.y) * 0.03 * 0.5;
    let pointer = vec2<f32>(p(0u), p(1u));
    let strength = p(4u) * reveal;

    let q = vec2<f32>(card.x * size.x / size.y, card.y);
    let mask1 = glitter(q, 0.0, 1.0);
    let mask2 = glitter(q * 1.07 + 0.31, 23.0, 0.7);
    let mask3 = glitter(q * 0.93 + 0.77, 47.0, 0.45);

    let window = vec2<f32>(1.0 / 4.0, 1.0 / 9.0);
    let rainbow1 = rainbow(card * window + (0.1 + pointer * 0.8) * window, p(6u), shift);
    let rainbow2 = rainbow(card * window + (0.15 + pointer * 0.7) * window, p(6u), shift);
    let rainbow3 = rainbow(card * window + (0.2 + pointer * 0.6) * window, p(6u), shift);

    let spot_dist = length(card - pointer);
    let cyan = mix(vec3<f32>(0.78, 1.0, 1.0), vec3<f32>(0.43, 0.55, 0.57), smoothstep(0.0, 0.4, spot_dist));
    let cyan_alpha = mix(0.5, 0.0, smoothstep(0.0, 1.3, spot_dist));

    let layer1 = css_filter(rainbow1 * mask1 + cyan * cyan_alpha * mask1, 1.0, 1.0, 0.8);
    let layer2 = css_filter(rainbow2 * mask2, 1.25, 1.75, 0.8);
    let layer3 = css_filter(rainbow3 * mask3, 1.25, 1.75, 0.8);
    var comp = screen(screen(layer1, layer2 * 0.8), layer3 * 0.5) * strength;

    let foil_uv = card + offset * 0.02;
    let noise = hash21(frag) * 0.1;
    let wash = vec3<f32>(
        0.9 + 0.3 * sin(foil_uv.x * 3.0 + foil_uv.y * 3.0 * 0.5 + noise),
        0.9 + 0.3 * cos(foil_uv.y * 3.0 - foil_uv.x * 3.0 * 0.3 + noise),
        0.9 + 0.3 * sin((foil_uv.x + foil_uv.y) * 3.0 * 0.7 - noise));
    comp += clamp(wash, vec3<f32>(0.0), vec3<f32>(1.2)) * (strength * 0.12);

    let glare_dist = length(card - pointer);
    let glare1 = css_filter(mix(vec3<f32>(0.88, 0.97, 1.0), vec3<f32>(0.08, 0.08, 0.12), smoothstep(0.0, 1.5, glare_dist)), 0.75, 2.0, 2.0);
    comp += glare1 * (p(7u) * reveal * (0.25 + length(card - vec2<f32>(0.5)))) * 0.5;
    let glare2 = css_filter(mix(vec3<f32>(0.93, 0.84, 1.0), vec3<f32>(0.04), smoothstep(0.0, 0.6, glare_dist)), 0.75, 2.5, 2.0);
    comp += glare2 * ((1.0 - pointer.y * 0.75) * p(7u) * reveal * 0.3) * 0.5;
    comp = clamp(comp, vec3<f32>(0.0), vec3<f32>(1.0));

    var src = comp * (p(5u) * reveal);
    if p(14u) > 0.001 {
        let blur = ss(p(13u) * 0.7, 0.0, distance(card, vec2<f32>(p(11u), p(12u))));
        src = mix(src, vec3<f32>(1.0), p(14u) * blur);
    }
    // A premultiplied screen source over premultiplied content: s + d - s d per channel, with
    // the source's alpha its brightest channel.
    let src_a = max(max(src.r, src.g), src.b);
    return vec4<f32>(src + under.rgb - src * under.rgb, src_a + under.a - src_a * under.a);
}
