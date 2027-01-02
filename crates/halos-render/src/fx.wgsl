// Every Halos picture operation as one fragment shader. `OP` is set per pipeline, so
// each pipeline only holds the code of its own operation. The CPU versions in
// `halos-effects` are the reference the tests compare against.
//
// Pictures are premultiplied, sRGB-encoded, in pixels from the top-left.

override OP: i32 = 0;

struct U {
    size: vec2f,      // output size in pixels
    scale: f32,       // output pixels per pixel of a 1080-line frame
    frame: f32,
    seconds: f32,
    pad0: f32,
    pad1: vec2f,
    box0: vec4f,      // the layer's box: center, and half its width as a vector
    box1: vec4f,      // half its height as a vector
    p: array<vec4f, 6>,
}

@group(0) @binding(0) var<uniform> u: U;
@group(0) @binding(1) var a: texture_2d<f32>;
@group(0) @binding(2) var b: texture_2d<f32>;
@group(0) @binding(3) var c: texture_2d<f32>;
@group(0) @binding(4) var lut: texture_3d<f32>;
@group(0) @binding(5) var smp: sampler;

const PI = 3.14159265;

@vertex
fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f {
    let q = vec2f(f32((i << 1u) & 2u), f32(i & 2u));
    return vec4f(q * 2.0 - 1.0, 0.0, 1.0);
}

fn P(i: i32) -> f32 { return u.p[i / 4][i % 4]; }

fn sa(p: vec2f) -> vec4f { return textureSampleLevel(a, smp, p / u.size, 0.0); }
fn sb(p: vec2f) -> vec4f { return textureSampleLevel(b, smp, p / u.size, 0.0); }
fn sc(p: vec2f) -> vec4f { return textureSampleLevel(c, smp, p / u.size, 0.0); }
// Transparent outside the picture, with a smooth one-pixel edge.
fn inside(p: vec2f) -> f32 {
    let d = clamp(min(p, u.size - p) + 0.5, vec2f(0.0), vec2f(1.0));
    return d.x * d.y;
}
fn sa0(p: vec2f) -> vec4f { return sa(p) * inside(p); }
fn sb0(p: vec2f) -> vec4f { return sb(p) * inside(p); }

fn luma(v: vec3f) -> f32 { return dot(v, vec3f(0.2126, 0.7152, 0.0722)); }
fn sstep(e0: f32, e1: f32, x: f32) -> f32 {
    if (e1 <= e0) { return select(1.0, 0.0, x < e0); }
    let t = clamp((x - e0) / (e1 - e0), 0.0, 1.0);
    return t * t * (3.0 - 2.0 * t);
}
fn rem(x: f32, m: f32) -> f32 { return x - m * floor(x / m); }

fn rgb2hsv(v: vec3f) -> vec3f {
    let mx = max(v.r, max(v.g, v.b));
    let mn = min(v.r, min(v.g, v.b));
    let d = mx - mn;
    var h = 0.0;
    if (d > 1e-6) {
        if (mx == v.r) { h = 60.0 * rem((v.g - v.b) / d, 6.0); }
        else if (mx == v.g) { h = 60.0 * ((v.b - v.r) / d + 2.0); }
        else { h = 60.0 * ((v.r - v.g) / d + 4.0); }
    }
    var s = 0.0;
    if (mx > 1e-6) { s = d / mx; }
    return vec3f(h, s, mx);
}
fn hsv2rgb(v: vec3f) -> vec3f {
    let h = rem(v.x, 360.0) / 60.0;
    let k = clamp(abs(rem(h, 6.0) - 3.0) - 1.0, 0.0, 1.0);
    let g = clamp(2.0 - abs(h - 2.0), 0.0, 1.0);
    let bl = clamp(2.0 - abs(h - 4.0), 0.0, 1.0);
    return v.z * mix(vec3f(1.0), vec3f(k, g, bl), v.y);
}
fn lgg(v: vec3f, lift: vec3f, gamma: vec3f, gain: vec3f) -> vec3f {
    let x = v * (1.0 + gain) + lift * (1.0 - v);
    return pow(max(x, vec3f(0.0)), 1.0 / max(1.0 + gamma, vec3f(0.05)));
}
fn temp_tint(v: vec3f, temp: f32, tint: f32) -> vec3f {
    let t = temp / 100.0 * 0.12;
    let n = tint / 100.0 * 0.10;
    return v * vec3f(1.0 + t + n * 0.5, 1.0 - n, 1.0 - t + n * 0.5);
}
fn saturate_by(v: vec3f, sat: f32, vib: f32) -> vec3f {
    let l = luma(v);
    let k = sat / 100.0 * (1.0 + vib / 100.0 * (1.0 - rgb2hsv(v).y));
    return vec3f(l) + (v - l) * k;
}

fn hash(v: u32) -> u32 {
    var x = v;
    x ^= x >> 16u; x *= 0x7feb352du;
    x ^= x >> 15u; x *= 0x846ca68bu;
    x ^= x >> 16u;
    return x;
}
fn rand01(x: u32, y: u32, z: u32) -> f32 {
    let h = hash((x * 73856093u) ^ hash((y * 19349663u) ^ hash(z + 83492791u)));
    return f32(h & 0xFFFFFFu) / 16777216.0;
}

fn grain(g: vec2u, f: u32, ch: u32) -> f32 {
    return rand01(g.x, g.y, f * 3u + ch) + rand01(g.x, g.y, f * 7u + ch + 11u) - 1.0;
}

// Color operations on straight RGB.
fn color_op(v: vec3f) -> vec3f {
    switch (OP) {
        case 20: { return (v - 0.5) * (1.0 + P(1) / 100.0) + 0.5 + P(0) / 100.0 * 0.5; }
        case 21: { return pow(max(v * exp2(P(0)) + P(1), vec3f(0.0)), vec3f(1.0 / max(P(2), 0.01))); }
        case 22: { return saturate_by(v, P(0), P(1)); }
        case 23: { let h = rgb2hsv(v); return hsv2rgb(vec3f(h.x + P(0), h.y, h.z)); }
        case 24: { return temp_tint(v, P(0), P(1)); }
        case 25: {
            let ib = P(0) / 255.0;
            let iw = max(P(1) / 255.0, ib + 1e-3);
            let x = pow(clamp((v - ib) / (iw - ib), vec3f(0.0), vec3f(1.0)), vec3f(1.0 / max(P(2), 0.01)));
            return P(3) / 255.0 + x * (P(4) - P(3)) / 255.0;
        }
        case 26: {
            // A 256-entry curve kept in the look-up texture.
            let q = (clamp(v, vec3f(0.0), vec3f(1.0)) * 255.0 + 0.5) / 256.0;
            let r = vec3f(textureSampleLevel(lut, smp, vec3f(q.r, 0.5, 0.5), 0.0).r, textureSampleLevel(lut, smp, vec3f(q.g, 0.5, 0.5), 0.0).r, textureSampleLevel(lut, smp, vec3f(q.b, 0.5, 0.5), 0.0).r);
            let ch = i32(P(0));
            if (ch == 1) { return vec3f(r.r, v.g, v.b); }
            if (ch == 2) { return vec3f(v.r, r.g, v.b); }
            if (ch == 3) { return vec3f(v.r, v.g, r.b); }
            return r;
        }
        case 27: { return lgg(v, vec3f(P(0), P(1), P(2)), vec3f(P(3), P(4), P(5)), vec3f(P(6), P(7), P(8))); }
        case 28: {
            let n = f32(textureDimensions(lut).x);
            let q = (clamp(v, vec3f(0.0), vec3f(1.0)) * (n - 1.0) + 0.5) / n;
            return mix(v, textureSampleLevel(lut, smp, q, 0.0).rgb, P(0) / 100.0);
        }
        case 29: { return mix(v, vec3f(luma(v)), P(0) / 100.0); }
        case 30: { return v + (1.0 - 2.0 * v) * P(0) / 100.0; }
        case 31: { let n = max(P(0), 2.0) - 1.0; return floor(v * n + 0.5) / n; }
        case 32: {
            // The clip's own color correction (same math as color::color_correct).
            var x = temp_tint(v * exp2(P(0)), P(6), P(7));
            let l = luma(x);
            let sh = P(3) / 100.0 * 0.35 * (1.0 - sstep(0.0, 0.5, l));
            let hi = P(2) / 100.0 * 0.35 * sstep(0.5, 1.0, l);
            x = (x + sh + hi - 0.5) * (1.0 + P(1) / 100.0) + 0.5;
            x = lgg(clamp(x, vec3f(0.0), vec3f(1.5)), vec3f(P(8), P(9), P(10)), vec3f(P(11), P(12), P(13)), vec3f(P(14), P(15), P(16)));
            return saturate_by(x, P(4), P(5));
        }
        default: { return v; }
    }
}

fn blend1(m: i32, bk: f32, s: f32) -> f32 {
    switch (m) {
        case 1: { return min(bk + s, 1.0); }
        case 2: { return bk * s; }
        case 3: { return bk + s - bk * s; }
        case 4: { return select(1.0 - 2.0 * (1.0 - bk) * (1.0 - s), 2.0 * bk * s, bk < 0.5); }
        case 5: {
            if (s < 0.5) { return bk - (1.0 - 2.0 * s) * bk * (1.0 - bk); }
            var d = sqrt(max(bk, 0.0));
            if (bk < 0.25) { d = ((16.0 * bk - 12.0) * bk + 4.0) * bk; }
            return bk + (2.0 * s - 1.0) * (d - bk);
        }
        case 6: { return min(bk, s); }
        case 7: { return max(bk, s); }
        case 8: { return abs(bk - s); }
        default: { return s; }
    }
}

fn masked(px: vec4f, k: f32, invert: f32) -> vec4f {
    return px * clamp(select(k, 1.0 - k, invert > 0.5), 0.0, 1.0);
}
// Where a pixel sits in the layer's box: -1..1 across it, both ways.
fn to_box(p: vec2f) -> vec2f {
    let d = p - u.box0.xy;
    let x = u.box0.zw;
    let y = u.box1.xy;
    return vec2f(dot(d, x) / max(dot(x, x), 1e-6), dot(d, y) / max(dot(y, y), 1e-6));
}
fn from_box(q: vec2f) -> vec2f { return u.box0.xy + u.box0.zw * q.x + u.box1.xy * q.y; }

// Advance Lighting: how high the surface made from the picture is at p. b is the picture
// blurred by Roundness (its outline swells like a pillow), c the picture blurred a little
// (brighter parts stand out).
fn light_height(p: vec2f) -> f32 {
    let t = min(2.0 * sb(p).a - 1.0, 1.0);
    // Outside the outline it drops away, so an edge's soft fringe faces outwards.
    var rise = t * 8.0;
    if (t >= 0.0) { rise = sqrt(t * (2.0 - t)); }
    let d = sc(p);
    var l = 0.0;
    if (d.a > 1e-6) { l = luma(d.rgb / d.a); }
    return rise * P(12) * u.scale + l * P(13) / 100.0 * 8.0 * u.scale;
}

// Optical Flare (same math as halos_effects::flare::light_at; P0.. are its `setup`).
fn around(i: f32, m: f32) -> u32 { return u32(i - m * floor((i + 0.5) / m)); }
fn ring_noise(x: f32, m: f32, seed: u32) -> f32 {
    let i = floor(x);
    let f = x - i;
    return mix(rand01(around(i, m), seed, 5u), rand01(around(i + 1.0, m), seed, 5u), f * f * (3.0 - 2.0 * f));
}
fn flare_ghost(d: vec2f, a: vec2f, px: f32, t: f32, size: f32, strength: f32, rim: f32, tint: vec3f) -> vec3f {
    let e = d - a * t;
    let r = length(e);
    let radius = size * sqrt(P(3));
    if (r > radius * 1.25 + 3.0 * px) { return vec3f(0.0); }
    let lean = 1.0 + 0.45 * dot(e, a) / (radius * max(length(a), 0.05));
    let sector = 2.0 * PI / P(15);
    // (Nothing has an angle of its own in the very middle.)
    let ang = atan2(e.y, select(e.x, 1e-9, r < 1e-9)) - P(12) + PI;
    let fold = rem(ang, sector) - sector / 2.0;
    let flat_ = r * cos(fold) / (radius * cos(sector / 2.0));
    let dist = mix(flat_, r / radius, 0.3);
    let soft = 0.05 + 1.5 * px / radius;
    let f = P(16) * 0.05;
    let x = vec3f(dist) / vec3f(1.0 + f, 1.0, 1.0 - f);
    let even = 0.55 + 0.45 * x * x;
    let edge = 0.16 + 0.84 * smoothstep(vec3f(0.7), vec3f(1.0), x);
    let body = (1.0 - smoothstep(vec3f(1.0 - soft), vec3f(1.0 + soft), x)) * mix(even, edge, rim);
    return body * tint * (0.45 + 0.55 * vec3f(P(4), P(5), P(6))) * strength * max(lean, 0.0);
}
fn flare_line(y: f32, w0: f32, w: f32) -> f32 {
    let q = y / w;
    return w0 / w / (1.0 + q * q);
}
fn flare_ray(i: f32, off: f32, r: f32, px: f32, fr: vec3f) -> vec3f {
    let h = rand01(around(i, P(13)), u32(P(13)), 3u);
    let side = abs(r * sin(off * 2.0 * PI / P(13)));
    let long = (0.55 + 0.45 * h) * P(3);
    let w0 = 0.0045 * P(3) / (1.0 + r / (0.16 * long));
    let w = sqrt(w0 * w0 + px * px);
    let near = 1.0 - abs(off);
    return exp(-side / w) * w0 / w * near * near * (0.5 + 0.5 * h) * exp(-r / (0.17 * long * (1.0 + 0.45 * fr)));
}
fn flare_light(p: vec2f) -> vec3f {
    let reach = P(2);
    let s = P(3);
    let col = vec3f(P(4), P(5), P(6));
    let pale = mix(col, vec3f(1.0), 0.3);
    let deep = mix(col, col * col, 0.8);
    let px = 0.6 / reach;
    let d = (p - vec2f(P(0), P(1))) / reach;
    let r = length(d);
    let angle = atan2(d.y, select(d.x, 1e-9, r < 1e-9));
    let fr = vec3f(P(16), 0.0, -P(16));
    var e = vec3f(0.0);
    if (P(7) > 0.0) {
        let q = r * r / (0.0004 * s * s + px * px);
        let b = r / (0.042 * s);
        e += P(7) * (9.0 * exp(-q) + pale * 2.2 / (1.0 + b * b) * exp(-r / (0.5 * s)) + deep * 0.5 * exp(-r / (0.26 * s)));
    }
    if (P(8) > 0.0) {
        let turn = (angle - P(12)) / (2.0 * PI);
        let f = turn * P(13);
        let i = floor(f);
        e += P(8) * 3.0 * pale * (flare_ray(i, f - i, r, px, fr) + flare_ray(i + 1.0, f - i - 1.0, r, px, fr));
        let n = 0.6 * ring_noise(turn * 233.0 + P(18) * 23.0, 233.0, 1u) + 0.4 * ring_noise(turn * 97.0 - P(18) * 11.0, 97.0, 2u);
        e += min(P(8), 0.7) * 1.3 * n * n * n * n * exp(-r / (0.14 * s)) * pale;
    }
    if (P(9) > 0.0) {
        let k = vec2f(cos(P(12)), sin(P(12)));
        let x = abs(dot(d, k));
        let y = d.y * k.x - d.x * k.y;
        let long = 0.34 * s * P(14);
        let w0 = 0.0042 * sqrt(s) / (1.0 + x / (1.6 * long));
        let w = sqrt(w0 * w0 + px * px);
        let haze = 0.1 * exp(-abs(y) / (0.02 * s));
        let side = 0.16 * flare_line(y - 0.013 * s, w0, w) + 0.1 * flare_line(y + 0.019 * s, w0, w);
        let way = long * (1.0 - 0.35 * fr);
        let fall = exp(-x / way);
        e += P(9) * (mix(pale, deep, sstep(0.0, long, x)) * flare_line(y, w0, w) * 2.0 * fall + deep * (haze * fall + side * exp(-x / (0.5 * way))));
    }
    let a = (vec2f(P(0), P(1)) - u.size * 0.5) / reach;
    if (P(10) > 0.0) {
        let away = length(a);
        let face = dot(d, a) / max(r * away, 1e-4);
        let arc = mix(1.0, 0.5 + 0.5 * face, min(away * 1.6, 1.0));
        let worn = 0.55 + 0.45 * ring_noise(angle / (2.0 * PI) * 53.0 + P(18) * 7.0, 53.0, 4u);
        let ring = 0.36 * s * (1.0 + 0.055 * fr);
        let q = (r - ring) / (select(vec3f(0.02 * s), vec3f(0.05 * s), vec3f(r) < ring) + px);
        e += P(10) * 0.2 * arc * worn * exp(-q * q) * (0.4 + 0.6 * col);
    }
    if (P(11) > 0.0) {
        let c = (p - u.size * 0.5) / reach;
        var g = flare_ghost(c, a, px, 0.66, 0.030, 0.30, 0.0, vec3f(1.0, 0.72, 0.40));
        g += flare_ghost(c, a, px, 0.43, 0.014, 0.60, 0.0, vec3f(0.65, 1.0, 0.85));
        g += flare_ghost(c, a, px, 0.24, 0.052, 0.16, 1.0, vec3f(0.55, 0.75, 1.0));
        g += flare_ghost(c, a, px, -0.20, 0.022, 0.42, 0.0, vec3f(1.0, 0.62, 0.35));
        g += flare_ghost(c, a, px, -0.36, 0.062, 0.17, 0.0, vec3f(0.50, 1.0, 0.70));
        g += flare_ghost(c, a, px, -0.52, 0.034, 0.30, 0.3, vec3f(0.60, 0.70, 1.0));
        g += flare_ghost(c, a, px, -0.74, 0.098, 0.13, 0.4, vec3f(1.0, 0.58, 0.42));
        g += flare_ghost(c, a, px, -0.90, 0.018, 0.50, 0.0, vec3f(0.55, 0.95, 1.0));
        g += flare_ghost(c, a, px, -1.12, 0.130, 0.15, 0.8, vec3f(0.55, 1.0, 0.75));
        g += flare_ghost(c, a, px, -1.45, 0.210, 0.12, 1.0, vec3f(0.80, 0.55, 1.0));
        e += g * P(11);
    }
    return 1.0 - exp(-e * P(17));
}

fn catmull(p0: vec2f, p1: vec2f, p2: vec2f, p3: vec2f, t: f32, smooth_: f32) -> vec2f {
    let t2 = t * t; let t3 = t2 * t;
    let k = 0.5 * (2.0 * p1 + (p2 - p0) * t + (2.0 * p0 - 5.0 * p1 + 4.0 * p2 - p3) * t2 + (3.0 * p1 - p0 - 3.0 * p2 + p3) * t3);
    return mix(mix(p1, p2, t), k, smooth_);
}

fn move_dir(i: f32) -> vec2f {
    let k = i32(i);
    if (k == 0) { return vec2f(-1.0, 0.0); }
    if (k == 1) { return vec2f(1.0, 0.0); }
    if (k == 2) { return vec2f(0.0, -1.0); }
    return vec2f(0.0, 1.0);
}

@fragment
fn fs(@builtin(position) pos: vec4f) -> @location(0) vec4f {
    let p = pos.xy;
    let half = u.size * 0.5;
    switch (OP) {
        // ---- Plumbing
        case 0: { return sa(p); }
        case 1: { return textureLoad(a, vec2i(p), 0) + textureLoad(b, vec2i(p), 0) * P(0); }
        case 2: {
            // b over a, with blend mode P0 at opacity P1.
            let d = textureLoad(a, vec2i(p), 0);
            let s = textureLoad(b, vec2i(p), 0) * P(1);
            if (s.a <= 0.0) { return d + vec4f(s.rgb, 0.0); }
            let m = i32(P(0));
            if (m == 0) { return s + d * (1.0 - s.a); }
            let sc = s.rgb / s.a;
            var dc = vec3f(0.0);
            if (d.a > 1e-6) { dc = d.rgb / d.a; }
            let mixed = vec3f(blend1(m, dc.r, sc.r), blend1(m, dc.g, sc.g), blend1(m, dc.b, sc.b));
            return vec4f(s.a * (1.0 - d.a) * sc + s.a * d.a * mixed + (1.0 - s.a) * d.a * dc, s.a + d.a * (1.0 - s.a));
        }
        case 3, 5: {
            // One blur pass along an axis: Gaussian (sigma P1) or box (radius P1).
            let axis = select(vec2f(0.0, 1.0), vec2f(1.0, 0.0), P(0) < 0.5);
            let r = select(i32(ceil(P(1) * 3.0)), i32(ceil(P(1))), OP == 5);
            var sum = vec4f(0.0);
            var w = 0.0;
            for (var i = -r; i <= r; i++) {
                let x = f32(i);
                var k = exp(-x * x / max(2.0 * P(1) * P(1), 1e-4));
                if (OP == 5) { k = clamp(P(1) + 0.5 - abs(x) + 0.5, 0.0, 1.0); }
                let q = p + axis * x;
                if (P(2) > 0.5) { sum += sa(q) * k; } else { sum += sa0(q) * k; }
                w += k;
            }
            return sum / w;
        }
        case 6: {
            // An adjustment layer: the changed picture b over a where the matte c covers.
            let k = textureLoad(c, vec2i(p), 0).a * P(0);
            return mix(textureLoad(a, vec2i(p), 0), textureLoad(b, vec2i(p), 0), k);
        }
        // ---- Blurs
        case 10: {
            let len = P(1) * u.scale;
            let d = vec2f(cos(radians(P(0))), sin(radians(P(0))));
            let n = i32(clamp(len / 1.5, 3.0, 64.0));
            var s = vec4f(0.0);
            for (var i = 0; i < n; i++) { s += sa(p + d * (f32(i) / f32(n - 1) - 0.5) * len); }
            return s / f32(n);
        }
        case 11: {
            let k = P(2) / 100.0;
            let o = vec2f(P(0), P(1)) / 100.0 * u.size;
            let n = i32(clamp(k * 60.0, 6.0, 48.0));
            var s = vec4f(0.0);
            for (var i = 0; i < n; i++) { s += sa(o + (p - o) * (1.0 - k * 0.4 * f32(i) / f32(n - 1))); }
            return s / f32(n);
        }
        case 12: {
            let ang = radians(P(2));
            let o = vec2f(P(0), P(1)) / 100.0 * u.size;
            let n = i32(clamp(ang * 60.0, 6.0, 48.0));
            let d = p - o;
            var s = vec4f(0.0);
            for (var i = 0; i < n; i++) {
                let t = (f32(i) / f32(n - 1) - 0.5) * ang;
                s += sa(o + vec2f(d.x * cos(t) - d.y * sin(t), d.x * sin(t) + d.y * cos(t)));
            }
            return s / f32(n);
        }
        case 13: {
            // Sharpen: a is the picture, b its blur.
            let x = textureLoad(a, vec2i(p), 0);
            let d = x.rgb - textureLoad(b, vec2i(p), 0).rgb;
            let on = step(vec3f(P(1)), abs(d));
            return vec4f(clamp(x.rgb + d * P(0) * on, vec3f(0.0), vec3f(x.a)), x.a);
        }
        // ---- Placement (in the layer's own box, so they follow its rotation)
        case 14: {
            // Edges cut in percent: left, right, top, bottom, feather in px.
            let q = to_box(p);
            let hw = length(u.box0.zw);
            let hh = length(u.box1.xy);
            let d = min(min((q.x + 1.0 - P(0) / 50.0) * hw, (1.0 - P(1) / 50.0 - q.x) * hw), min((q.y + 1.0 - P(2) / 50.0) * hh, (1.0 - P(3) / 50.0 - q.y) * hh));
            var k = clamp(d + 0.5, 0.0, 1.0);
            // An uncut edge keeps what sticks out of the box (outlines, shadows).
            if (P(4) > 0.0) { k = sstep(0.0, max(P(4) * u.scale, 1.0), d); }
            return textureLoad(a, vec2i(p), 0) * k;
        }
        case 15: {
            var q = to_box(p);
            if (P(0) > 0.5) { q.x = -q.x; }
            if (P(1) > 0.5) { q.y = -q.y; }
            return sa0(from_box(q));
        }
        // ---- Color
        case 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31, 32: {
            let x = textureLoad(a, vec2i(p), 0);
            if (x.a <= 1e-6) { return x; }
            return vec4f(clamp(color_op(x.rgb / x.a), vec3f(0.0), vec3f(1.0)) * x.a, x.a);
        }
        // ---- Stylize
        case 40: {
            let x = textureLoad(a, vec2i(p), 0);
            let k = P(0) / 100.0;
            let inner = P(1) / 100.0 * 0.9;
            let f = sstep(inner, inner + P(2) / 100.0 * 0.8 + 0.02, length(p / u.size * 2.0 - 1.0) / sqrt(2.0));
            if (k >= 0.0) { return vec4f(x.rgb * (1.0 - f * k), x.a); }
            return vec4f(x.rgb + (x.a - x.rgb) * f * -k, x.a);
        }
        case 41: {
            // Glow, first pass: keep the bright parts.
            let x = textureLoad(a, vec2i(p), 0);
            if (x.a <= 1e-6) { return vec4f(0.0); }
            let t = P(0) / 100.0;
            return x * clamp((luma(x.rgb / x.a) - t) / max(1.0 - t, 0.02), 0.0, 1.0);
        }
        case 42: { return min(textureLoad(a, vec2i(p), 0) + textureLoad(b, vec2i(p), 0) * P(2) / 100.0, vec4f(1.0)); }
        case 43: {
            let x = textureLoad(a, vec2i(p), 0);
            let g = vec2u(floor(p) / max(P(1) * u.scale, 1.0));
            let f = u32(max(u.frame, 0.0));
            // Written out: the DirectX compiler crashes on this as a loop.
            var n = vec3f(grain(g, f, 0u));
            if (P(2) > 0.5) { n = vec3f(grain(g, f, 1u), grain(g, f, 2u), grain(g, f, 3u)); }
            return vec4f(clamp(x.rgb + n * P(0) / 100.0 * 0.35 * x.a, vec3f(0.0), vec3f(x.a)), x.a);
        }
        case 44: {
            let k = P(0) * u.scale;
            var o = vec2f(k, 0.0);
            if (P(1) > 0.5) { o = (p - half) / length(half) * k; }
            let r = sa(p + o); let g = sa(p); let l = sa(p - o);
            return vec4f(r.r, g.g, l.b, max(g.a, max(r.a, l.a)));
        }
        case 45: {
            let s = max(round(P(0) * u.scale), 1.0);
            let o = floor(p / s) * s;
            let e = min(vec2f(s), u.size - o);
            var t = vec4f(0.0);
            for (var i = 0; i < 64; i++) { t += sa(o + e * (vec2f(f32(i % 8), f32(i / 8)) + 0.5) / 8.0); }
            return t / 64.0;
        }
        case 46: {
            var v: array<f32, 9>;
            for (var i = 0; i < 9; i++) { v[i] = luma(sa(p + vec2f(f32(i % 3 - 1), f32(i / 3 - 1))).rgb); }
            let gx = v[2] + 2.0 * v[5] + v[8] - v[0] - 2.0 * v[3] - v[6];
            let gy = v[6] + 2.0 * v[7] + v[8] - v[0] - 2.0 * v[1] - v[2];
            var e = min(length(vec2f(gx, gy)) * P(0) / 100.0, 1.0);
            if (P(1) > 0.5) { e = 1.0 - e; }
            let x = textureLoad(a, vec2i(p), 0);
            return mix(vec4f(vec3f(e * x.a), x.a), x, P(2) / 100.0);
        }
        case 47: {
            // Shadow, first pass: the layer's outline moved and colored (blurred next).
            let t = radians(P(1));
            let k = sa0(p - vec2f(sin(t), -cos(t)) * P(0) * u.scale).a * P(3) / 100.0;
            return vec4f(vec3f(P(4), P(5), P(6)) / 255.0 * k, k);
        }
        // ---- Keys and masks
        case 50: {
            let x = textureLoad(a, vec2i(p), 0);
            if (x.a <= 1e-6) { return x; }
            let v = x.rgb / x.a;
            let h = rgb2hsv(v);
            let tol = P(1) * 0.9;
            let soft = P(2) * 0.9 + 0.5;
            let ms = P(3) / 100.0;
            var d = rem(h.x - P(0), 360.0);
            d = min(d, 360.0 - d);
            let colorful = sstep(ms * 0.6, max(ms, 0.01), h.y) * sstep(0.04, 0.12, h.z);
            let keep = 1.0 - (1.0 - sstep(tol, tol + soft, d)) * colorful;
            let near = (1.0 - sstep(0.0, tol + soft + 40.0, d)) * P(4) / 100.0 * min(h.y, 1.0);
            return vec4f(mix(v, vec3f(luma(v)), near), 1.0) * x.a * keep;
        }
        case 51: {
            let x = textureLoad(a, vec2i(p), 0);
            if (x.a <= 1e-6) { return x; }
            let l = luma(x.rgb / x.a);
            let t = P(0) / 100.0;
            let s = max(P(1) / 100.0, 0.005) * 0.5;
            if (P(2) > 0.5) { return x * (1.0 - sstep(1.0 - t - s, 1.0 - t + s, l)); }
            return x * sstep(t - s, t + s, l);
        }
        case 52: {
            let h = vec2f(P(2), P(3)) / 200.0 * u.size;
            let r = min(P(4) / 100.0 * min(h.x, h.y) * 2.0, min(h.x, h.y));
            let q = abs(p - vec2f(P(0), P(1)) / 100.0 * u.size) - (h - r);
            let d = length(max(q, vec2f(0.0))) + min(max(q.x, q.y), 0.0) - r;
            let f = max(P(5) * u.scale, 1.0) * 0.5;
            return masked(textureLoad(a, vec2i(p), 0), 1.0 - sstep(-f, f, d), P(6));
        }
        case 53: {
            let r = max(vec2f(P(2), P(3)) / 200.0 * u.size, vec2f(0.5));
            let d = (length((p - vec2f(P(0), P(1)) / 100.0 * u.size) / r) - 1.0) * min(r.x, r.y);
            let f = max(P(4) * u.scale, 1.0) * 0.5;
            return masked(textureLoad(a, vec2i(p), 0), 1.0 - sstep(-f, f, d), P(5));
        }
        case 54: {
            var v: array<vec2f, 4>;
            for (var i = 0; i < 4; i++) { v[i] = vec2f(P(i * 2), P(i * 2 + 1)) / 100.0 * u.size; }
            var d2 = 1e12;
            var ins = false;
            var q0 = v[0];
            for (var i = 0; i < 96; i++) {
                let s = i / 24;
                let q1 = catmull(v[(s + 3) % 4], v[s], v[(s + 1) % 4], v[(s + 2) % 4], f32(i % 24 + 1) / 24.0, P(8) / 100.0);
                let e = q1 - q0;
                let w = p - q0;
                let t = clamp(dot(w, e) / max(dot(e, e), 1e-9), 0.0, 1.0);
                let g = w - e * t;
                d2 = min(d2, dot(g, g));
                if ((q0.y > p.y) != (q1.y > p.y)) {
                    if (p.x < q0.x + (p.y - q0.y) / (q1.y - q0.y) * e.x) { ins = !ins; }
                }
                q0 = q1;
            }
            let d = select(sqrt(d2), -sqrt(d2), ins);
            let f = max(P(9) * u.scale, 1.0) * 0.5;
            return masked(textureLoad(a, vec2i(p), 0), 1.0 - sstep(-f, f, d), P(10));
        }
        // ---- Distort
        case 55: {
            let k = P(0) * u.scale;
            let wl = max(P(1) * u.scale, 1.0);
            let ph = u.seconds * P(2) * 2.0 * PI;
            if (P(3) > 0.5) { return sa(p + vec2f(0.0, k * sin(p.x / wl * 2.0 * PI + ph))); }
            return sa(p + vec2f(k * sin(p.y / wl * 2.0 * PI + ph), 0.0));
        }
        case 56: {
            let d = (p - half) / length(half);
            return sa0(half + d * (1.0 + P(0) / 200.0 * dot(d, d)) / max(P(1) / 100.0, 0.05) * length(half));
        }
        case 57: {
            let m = i32(P(0));
            var q = p;
            let o = u.size - p;
            if ((m == 0 || m == 4) && p.x > half.x) { q.x = o.x; }
            if (m == 1 && p.x < half.x) { q.x = o.x; }
            if ((m == 2 || m == 4) && p.y > half.y) { q.y = o.y; }
            if (m == 3 && p.y < half.y) { q.y = o.y; }
            return sa(q);
        }
        case 58: {
            // Blurred background, first pass: the layer's box stretched to cover the frame.
            let hw = max(length(u.box0.zw), 1.0);
            let hh = max(length(u.box1.xy), 1.0);
            let k = max(half.x / hw, half.y / hh);
            // Stay a pixel inside, so the clip's edge doesn't bleed in.
            let q = clamp((p - half) / k / vec2f(hw, hh), vec2f(-1.0 + 1.5 / hw, -1.0 + 1.5 / hh), vec2f(1.0 - 1.5 / hw, 1.0 - 1.5 / hh));
            return sa(from_box(q));
        }
        case 59: {
            // ...then the picture a over its blurred, dimmed background b.
            let x = textureLoad(a, vec2i(p), 0);
            let y = textureLoad(b, vec2i(p), 0);
            return x + vec4f(y.rgb * P(1) / 100.0, y.a) * (1.0 - x.a);
        }
        case 60: {
            // Advance Lighting (same math as halos_effects::light::relight). P16: the
            // surface comes from the normal map in c instead of from the picture.
            let x = textureLoad(a, vec2i(p), 0);
            if (x.a <= 1e-6) { return x; }
            let depth = P(11) / 100.0;
            var n = vec3f(0.0, 0.0, 1.0);
            if (P(16) > 0.5) {
                let m = textureLoad(c, vec2i(p), 0);
                if (m.a > 1e-3) {
                    let d = m.rgb / m.a * 2.0 - 1.0;
                    n = vec3f(d.x * depth, select(-d.y, d.y, P(15) > 0.5) * depth, max(d.z, 0.05));
                }
            } else {
                let e = max(u.scale, 1.0);
                let gx = (light_height(p + vec2f(e, 0.0)) - light_height(p - vec2f(e, 0.0))) / (2.0 * e);
                let gy = (light_height(p + vec2f(0.0, e)) - light_height(p - vec2f(0.0, e))) / (2.0 * e);
                n = vec3f(-gx * depth, -gy * depth, 1.0);
            }
            n = normalize(n);
            let reach = max(sqrt(dot(u.box0.zw, u.box0.zw) + dot(u.box1.xy, u.box1.xy)), 1.0);
            let d = vec3f(from_box(vec2f(P(1), P(2)) / 50.0 - 1.0) - p, P(3) / 100.0 * reach);
            let dist = max(length(d), 1e-3);
            let l = d / dist;
            let f = P(8) / 100.0;
            let r = dist / reach;
            let att = P(4) / 100.0 / (1.0 + f * f * 6.0 * r * r);
            var diff = max(dot(n, l), 0.0);
            let k = P(9) / 100.0;
            let w = 0.5 * (1.0 - k) + 0.02;
            diff += (sstep(0.45 - w, 0.45 + w, diff) - diff) * k;
            let spec = pow(max(dot(n, normalize(l + vec3f(0.0, 0.0, 1.0))), 0.0), 32.0) * P(14) / 100.0;
            let col = vec3f(P(5), P(6), P(7)) / 255.0;
            return vec4f(clamp(x.rgb * (P(10) / 100.0 + col * att * diff) + x.a * col * att * spec, vec3f(0.0), vec3f(x.a)), x.a);
        }
        case 61: {
            // Optical Flare: light over the picture, its opacity untouched, so where the
            // picture is see-through the light is added to what is below.
            let x = textureLoad(a, vec2i(p), 0);
            let l = flare_light(p);
            let n = (rand01(u32(p.x), u32(p.y), 9u) - 0.5) / 255.0;
            return vec4f(x.rgb + clamp(l + n * min(l * 40.0, vec3f(1.0)), vec3f(0.0), vec3f(1.0)) * max(1.0 - x.rgb, vec3f(0.0)), x.a);
        }
        // ---- Transitions from a to b at P7
        case 70: { return mix(textureLoad(a, vec2i(p), 0), textureLoad(b, vec2i(p), 0), P(7)); }
        case 71: {
            let k = vec4f(P(0), P(0), P(0), 1.0);
            if (P(7) < 0.5) { return mix(textureLoad(a, vec2i(p), 0), k, sstep(0.0, 1.0, P(7) * 2.0)); }
            return mix(k, textureLoad(b, vec2i(p), 0), sstep(0.0, 1.0, P(7) * 2.0 - 1.0));
        }
        case 72: {
            let d = move_dir(P(0));
            let soft = max(P(1) / 100.0, 1.5 / max(u.size.x, u.size.y));
            let e = P(7) * (1.0 + soft);
            let q = p / u.size - 0.5;
            let k = 1.0 - sstep(e - soft, e, dot(q, d) + 0.5);
            return mix(textureLoad(a, vec2i(p), 0), textureLoad(b, vec2i(p), 0), k);
        }
        case 73: {
            let soft = max(P(0) / 360.0, 0.002);
            let e = P(7) * (1.0 + soft);
            let d = p - half;
            let k = 1.0 - sstep(e - soft, e, fract(atan2(d.x, -d.y) / (2.0 * PI) + 1.0));
            return mix(textureLoad(a, vec2i(p), 0), textureLoad(b, vec2i(p), 0), k);
        }
        case 74, 75: {
            // Slide, push.
            let d = move_dir(P(0));
            let e = sstep(0.0, 1.0, P(7));
            let t = sb0(p + d * (1.0 - e) * u.size);
            var o = vec2f(0.0);
            if (OP == 75) { o = d * e * u.size; }
            return t + sa0(p - o) * (1.0 - t.a);
        }
        case 76: {
            let k = P(0) / 100.0;
            let e = sstep(0.0, 1.0, P(7));
            return mix(sa0(half + (p - half) / (1.0 + k * e)), sb0(half + (p - half) * (1.0 + k * (1.0 - e))), sstep(0.3, 0.7, P(7)));
        }
        case 77: { return mix(textureLoad(a, vec2i(p), 0), textureLoad(b, vec2i(p), 0), sstep(0.2, 0.8, P(7))); }
        case 78: {
            let k = P(0) / 100.0 * (1.0 - abs(2.0 * P(7) - 1.0));
            let seed = u32(max(u.frame, 0.0)) * 2654435761u;
            let band = u32(floor(p.y) / max(u.size.y / 18.0, 2.0));
            var o = 0.0;
            if (rand01(band, seed, 1u) < k) { o = (rand01(band, seed, 2u) - 0.5) * u.size.x * 0.25 * k; }
            let useb = (P(7) > 0.5) != (rand01(band, seed, 3u) < k * 0.5);
            let s = vec2f(k * 12.0 * u.scale, 0.0);
            let q = p + vec2f(o, 0.0);
            var r = sa(q + s); var g = sa(q); var l = sa(q - s);
            if (useb) { r = sb(q + s); g = sb(q); l = sb(q - s); }
            return vec4f(r.r, g.g, l.b, max(g.a, max(r.a, l.a)));
        }
        default: { return sa(p); }
    }
}
