// One-shot procedural bake pass generating a seamless tileable 512x512
// Smooth Voronoi + Value-noise embossed ("rolled orange-peel") glass normal map.
// Encodes tangent-space normal (nx, ny) in RG [0, 1] and height in B.

import ranim_render::fullscreen::{FullscreenVertexOutput, fullscreen_vertex};

@vertex
fn vs_main(@builtin(vertex_index) vertex_index: u32) -> FullscreenVertexOutput {
    return fullscreen_vertex(vertex_index);
}

fn hash22(p: vec2<f32>) -> vec2<f32> {
    var p3 = fract(vec3<f32>(p.xyx) * vec3<f32>(0.1031, 0.1030, 0.0973));
    p3 = p3 + dot(p3, p3.yzx + 33.33);
    return fract((p3.xx + p3.yz) * p3.zy);
}

fn hash21(p: vec2<f32>) -> f32 {
    var p3 = fract(vec3<f32>(p.xyx) * 0.1031);
    p3 = p3 + dot(p3, p3.yzx + 33.33);
    return fract((p3.x + p3.y) * p3.z);
}

fn wrap_cell(c: vec2<f32>, period: f32) -> vec2<f32> {
    let p = vec2<f32>(period);
    return ((c % p) + p) % p;
}

// Seamless periodic value noise for subtle rolled-glass waviness & fine micro-grain.
fn value_noise_periodic(uv: vec2<f32>, period: f32) -> f32 {
    let p = uv * period;
    let i = floor(p);
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);

    let a = hash21(wrap_cell(i, period));
    let b = hash21(wrap_cell(i + vec2<f32>(1.0, 0.0), period));
    let c = hash21(wrap_cell(i + vec2<f32>(0.0, 1.0), period));
    let d = hash21(wrap_cell(i + vec2<f32>(1.0, 1.0), period));
    return mix(mix(a, b, u.x), mix(c, d, u.x), u.y);
}

// Seamless periodic Smooth Voronoi using order-independent exponential smooth-min.
// Produces crisp, rounded orange-peel pebble domes matching rolled architectural glass.
fn smooth_voronoi_periodic(uv: vec2<f32>, period: f32, smooth_k: f32) -> f32 {
    let p = uv * period;
    let cell = floor(p);
    let f = fract(p);

    var exp_sum = 0.0;
    for (var j = -1; j <= 1; j = j + 1) {
        for (var i = -1; i <= 1; i = i + 1) {
            let g = vec2<f32>(f32(i), f32(j));
            let wrapped = wrap_cell(cell + g, period);
            let rnd = hash22(wrapped);
            let site = g + 0.14 + 0.72 * rnd;
            let d = length(site - f);
            exp_sum = exp_sum + exp(-smooth_k * d);
        }
    }
    let smin_d = -log(max(exp_sum, 1e-6)) / smooth_k;
    return clamp(1.0 - smin_d * 1.15, 0.0, 1.0);
}

// Fine multi-scale embossed pebble height field with subtle value-noise domain warp.
fn pebble_height(uv: vec2<f32>) -> f32 {
    let warp_x = value_noise_periodic(uv + vec2<f32>(0.13, 0.41), 12.0) - 0.5;
    let warp_y = value_noise_periodic(uv + vec2<f32>(0.77, 0.29), 12.0) - 0.5;
    let warped = uv + vec2<f32>(warp_x, warp_y) * 0.012;

    let v_main = smooth_voronoi_periodic(warped, 34.0, 10.5);
    let v_sub = smooth_voronoi_periodic(warped + vec2<f32>(0.31, 0.67), 60.0, 9.5);
    let ripple = value_noise_periodic(uv, 96.0);
    let macro_wave = value_noise_periodic(uv, 14.0);

    return v_main * 0.58 + v_sub * 0.26 + ripple * 0.08 + macro_wave * 0.08;
}

@fragment
fn fs_main(in: FullscreenVertexOutput) -> @location(0) vec4<f32> {
    let eps = 1.15 / 512.0;
    let h_c = pebble_height(in.uv);
    let gx = pebble_height(in.uv - vec2<f32>(eps, 0.0))
           - pebble_height(in.uv + vec2<f32>(eps, 0.0));
    let gy = pebble_height(in.uv - vec2<f32>(0.0, eps))
           - pebble_height(in.uv + vec2<f32>(0.0, eps));

    let nx = clamp(gx * 4.4, -1.0, 1.0);
    let ny = clamp(gy * 4.4, -1.0, 1.0);
    return vec4<f32>(nx * 0.5 + 0.5, ny * 0.5 + 0.5, h_c, 1.0);
}
