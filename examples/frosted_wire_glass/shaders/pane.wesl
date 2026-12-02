// Embossed wired frosted glass pane shader (`ViewPhase::Transmissive`).
//
// Faithful 3D recreation of the 5 optical stages:
// 1. Depth-aware 4-level blur pyramid via hardware depth + `world_pos_from_depth`
//    ("near-sharp, far-misty" optical scattering cone).
// 2. High-frequency dual-scale rotated Smooth Voronoi + Value noise embossed pebble normals.
// 3. Embossed UV refraction + RGB chromatic dispersion.
// 4. Interlayer fine square steel wire mesh (light attenuation + subtle metallic sheen,
//    with UVs refracted by the front surface embossed normal).
// 5. Dual-lobe GGX microfacet specular (broad luminous morning haze + fine twinkling
//    pebble glints) + Schlick Fresnel, plus BigWings Heartfelt-style raindrops with
//    finite-difference lens normals, pinpoint highlights, and frost-clearing wet trails.

import ranim_render::view::{cam_uniforms, camera_world_pos, world_pos_from_depth};
import super::lighting::lights;

struct GlassPaneUniform {
    // xyz = pane center in world space, w = half width
    center_half_w: vec4<f32>,
    // xyz = right unit vector, w = half height
    right_half_h: vec4<f32>,
    // xyz = up unit vector, w = corner radius (0.0 for full-bleed window)
    up_corner_r: vec4<f32>,
    // xyz = pane normal unit vector, w = aspect ratio (width / height)
    normal_aspect: vec4<f32>,
    // x = optical_depth_range, y = frost_strength, z = refract_strength, w = bump_strength
    optical_params: vec4<f32>,
    // x = wire_density (cells along height), y = wire_refract, z = wire_opacity, w = glare_strength
    wire_glare_params: vec4<f32>,
    // x = rain_amount [0, 1], y = time (seconds), z = edge_bevel_alpha, w = unused
    rain_time_params: vec4<f32>,
    // xyz = subtle glass body tint, w = overall opacity
    tint_opacity: vec4<f32>,
}

@group(0) @binding(0) var<uniform> pane: GlassPaneUniform;

@group(2) @binding(0) var lvl0_tex: texture_2d<f32>;
@group(2) @binding(1) var lvl1_tex: texture_2d<f32>;
@group(2) @binding(2) var lvl2_tex: texture_2d<f32>;
@group(2) @binding(3) var lvl3_tex: texture_2d<f32>;
@group(2) @binding(4) var lvl4_tex: texture_2d<f32>;
@group(2) @binding(5) var depth_tex: texture_depth_2d;
@group(2) @binding(6) var pebble_tex: texture_2d<f32>;
@group(2) @binding(7) var clamp_samp: sampler;
@group(2) @binding(8) var repeat_samp: sampler;

struct PaneVertOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) world_pos: vec3<f32>,
}

@vertex
fn vs_main(@builtin(vertex_index) vid: u32) -> PaneVertOut {
    var quad = array<vec2<f32>, 4>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>(1.0, -1.0),
        vec2<f32>(-1.0, 1.0),
        vec2<f32>(1.0, 1.0),
    );
    let p = quad[vid];
    let world_pos = pane.center_half_w.xyz
        + pane.right_half_h.xyz * (p.x * pane.center_half_w.w)
        + pane.up_corner_r.xyz * (p.y * pane.right_half_h.w);

    var out: PaneVertOut;
    out.clip_pos = cam_uniforms.proj_mat * cam_uniforms.view_mat * vec4<f32>(world_pos, 1.0);
    out.uv = p * 0.5 + vec2<f32>(0.5, 0.5);
    out.world_pos = world_pos;
    return out;
}

// ----------------------------------------------------------------------------
// Depth-aware 4-level Gaussian blur pyramid
// ----------------------------------------------------------------------------

fn sample_pyramid(uv: vec2<f32>, frost: f32) -> vec3<f32> {
    let lv = clamp(frost, 0.0, 1.0) * 4.0;
    let c0 = textureSampleLevel(lvl0_tex, clamp_samp, uv, 0.0).rgb;
    let c1 = textureSampleLevel(lvl1_tex, clamp_samp, uv, 0.0).rgb;
    let c2 = textureSampleLevel(lvl2_tex, clamp_samp, uv, 0.0).rgb;
    let c3 = textureSampleLevel(lvl3_tex, clamp_samp, uv, 0.0).rgb;
    let c4 = textureSampleLevel(lvl4_tex, clamp_samp, uv, 0.0).rgb;
    if lv < 1.0 {
        return mix(c0, c1, lv);
    } else if lv < 2.0 {
        return mix(c1, c2, lv - 1.0);
    } else if lv < 3.0 {
        return mix(c2, c3, lv - 2.0);
    }
    return mix(c3, c4, lv - 3.0);
}

fn optical_depth_tap(uv: vec2<f32>, pane_world_pos: vec3<f32>, pane_z: f32) -> f32 {
    let c_uv = clamp(uv, vec2<f32>(0.001), vec2<f32>(0.999));
    let d_dims = vec2<i32>(textureDimensions(depth_tex));
    let px = clamp(vec2<i32>(c_uv * vec2<f32>(d_dims)), vec2<i32>(0), d_dims - vec2<i32>(1));
    let bg_depth = textureLoad(depth_tex, px, 0);
    if bg_depth < pane_z - 0.0002 {
        return 0.0;
    }
    if bg_depth >= 0.9999 {
        return 1.0;
    }
    let bg_world = world_pos_from_depth(c_uv, bg_depth);
    // Offset by minimum clearance so leaves right behind the glass sit at optical depth ~0.
    let dist = max(0.0, length(bg_world - pane_world_pos) - 0.16);
    return clamp(dist / pane.optical_params.x, 0.0, 1.0);
}

// Soft 5-tap optical depth sampling produces smooth scattering halos at near/far boundaries.
fn sample_depth_glass(
    uv: vec2<f32>,
    pane_world_pos: vec3<f32>,
    pane_z: f32,
    rain_clear: f32,
) -> vec3<f32> {
    let c_uv = clamp(uv, vec2<f32>(0.001), vec2<f32>(0.999));
    let r = 0.004;
    let d0 = optical_depth_tap(c_uv, pane_world_pos, pane_z);
    let d1 = optical_depth_tap(c_uv + vec2<f32>(r, r), pane_world_pos, pane_z);
    let d2 = optical_depth_tap(c_uv + vec2<f32>(-r, r), pane_world_pos, pane_z);
    let d3 = optical_depth_tap(c_uv + vec2<f32>(r, -r), pane_world_pos, pane_z);
    let d4 = optical_depth_tap(c_uv + vec2<f32>(-r, -r), pane_world_pos, pane_z);
    let opt_d = d0 * 0.44 + (d1 + d2 + d3 + d4) * 0.14;

    // Strong "near-sharp, far-misty" optical scattering curve:
    // near leaves stay crisp (`frost ~0.04`) while far canopy melts into creamy lvl4 wash.
    let dry_frost = mix(0.035, 1.0, pow(opt_d, 0.72)) * pane.optical_params.y;
    let frost = dry_frost * (1.0 - rain_clear * 0.82);
    return sample_pyramid(c_uv, frost);
}

// ----------------------------------------------------------------------------
// Dual-lobe GGX + Schlick Fresnel
// ----------------------------------------------------------------------------

fn d_ggx(ndh: f32, roughness: f32) -> f32 {
    let a = roughness * roughness;
    let a2 = a * a;
    let denom = ndh * ndh * (a2 - 1.0) + 1.0;
    return a2 / (3.14159265 * denom * denom + 1e-6);
}

fn f_schlick(vdot_h: f32, f0: f32) -> f32 {
    return f0 + (1.0 - f0) * pow(clamp(1.0 - vdot_h, 0.0, 1.0), 5.0);
}

// ----------------------------------------------------------------------------
// Heartfelt-inspired procedural raindrop height field & frost-clearing trails
// (BigWings / Martijn Steinrucken formulation adapted to WGSL)
// ----------------------------------------------------------------------------

fn n13(p: f32) -> vec3<f32> {
    var p3 = fract(vec3<f32>(p) * vec3<f32>(0.1031, 0.11369, 0.13787));
    p3 = p3 + dot(p3, p3.yzx + 19.19);
    return fract(vec3<f32>(
        (p3.x + p3.y) * p3.z,
        (p3.x + p3.z) * p3.y,
        (p3.y + p3.z) * p3.x,
    ));
}

fn n11(t: f32) -> f32 {
    return fract(sin(t * 12345.564) * 7658.76);
}

fn saw(b: f32, t: f32) -> f32 {
    return smoothstep(0.0, b, t) * smoothstep(1.0, b, t);
}

// Returns vec2(drop_lens_height, frost_clear_trail) for one sliding raindrop layer.
fn drop_layer(uv_in: vec2<f32>, t: f32) -> vec2<f32> {
    let uv0 = uv_in;
    var uv = uv_in;
    uv.y = uv.y + t * 0.62;

    let a = vec2<f32>(6.0, 1.0);
    let grid = a * 2.0;
    var id = floor(uv * grid);

    let col_shift = n11(id.x);
    uv.y = uv.y + col_shift;
    id = floor(uv * grid);

    let n = n13(id.x * 35.2 + id.y * 2376.1);
    var st = fract(uv * grid) - vec2<f32>(0.5, 0.0);

    // Organic horizontal wiggle along each drop's glide path
    var x = n.x - 0.5;
    let y_w = uv0.y * 18.0;
    let wiggle = sin(y_w + sin(y_w));
    x = x + wiggle * (0.5 - abs(x)) * (n.z - 0.5);
    x = x * 0.72;

    let ti = fract(t + n.z);
    let y = (saw(0.85, ti) - 0.5) * 0.88 + 0.5;
    let p = vec2<f32>(x, y);

    // Main sliding bead (delicate, compact teardrop compensated for cell aspect)
    let d = length((st - p) * a.yx);
    let main_drop = smoothstep(0.30, 0.0, d);

    // Slim, organic wet wake trailing above the drop (only ~50% of columns form long trails)
    let has_trail = smoothstep(0.42, 0.58, n.y);
    let r = sqrt(smoothstep(1.0, y, st.y));
    let cd = abs(st.x - x);
    var trail = smoothstep(0.20 * r, 0.02, cd);
    let trail_front = smoothstep(-0.02, 0.02, st.y - y);
    trail = trail * trail_front * r * r * 0.72 * has_trail;

    // Tiny glistening micro-droplets left behind inside the wet trail
    let y_sub = uv0.y;
    let trail2 = smoothstep(0.14 * r, 0.0, cd);
    var droplets = max(0.0, (sin(y_sub * (1.0 - y_sub) * 120.0) - st.y)) * trail2 * trail_front * n.z;
    let y_d = fract(y_sub * 14.0) + (st.y - 0.5);
    let dd = length(st - vec2<f32>(x, y_d));
    droplets = smoothstep(0.22, 0.0, dd);

    let m = main_drop + droplets * r * trail_front;
    return vec2<f32>(m, trail);
}

// Fine static condensation droplets clinging to the glass.
fn static_drops(uv_in: vec2<f32>, t: f32) -> f32 {
    let uv = uv_in * 44.0;
    let id = floor(uv);
    let st = fract(uv) - 0.5;
    let n = n13(id.x * 107.45 + id.y * 3543.654);
    let p = (n.xy - 0.5) * 0.72;
    let d = length(st - p);
    let fade = saw(0.025, fract(t + n.z));
    return smoothstep(0.22, 0.0, d) * fract(n.z * 10.0) * fade;
}

// Combines fine static condensation + 2 delicate sliding rain layers into vec2(height, clear_mask).
fn rain_field(uv: vec2<f32>, t: f32, rain_amt: f32) -> vec2<f32> {
    let s = static_drops(uv, t * 0.08) * rain_amt;
    let m1 = drop_layer(uv * 1.10, t * 0.16) * rain_amt;
    let m2 = drop_layer(uv * 1.75 + vec2<f32>(0.37, 0.19), t * 0.13) * rain_amt;

    var c = s + m1.x + m2.x;
    c = smoothstep(0.32, 1.0, c);
    let trail = clamp(max(m1.y, m2.y * 0.80) + c * 0.85, 0.0, 1.0);
    return vec2<f32>(c, trail);
}

@fragment
fn fs_main(in: PaneVertOut) -> @location(0) vec4<f32> {
    let aspect = pane.normal_aspect.w;
    let pane_n = normalize(pane.normal_aspect.xyz);
    let pane_t = normalize(pane.right_half_h.xyz);
    let pane_b = normalize(pane.up_corner_r.xyz);
    let v = normalize(camera_world_pos() - in.world_pos);

    // 1. High-frequency dual-scale rotated Smooth Voronoi embossed normal
    //    ("双尺度旋转叠加压花法线": ~4-5 fine pebbles across each wire cell)
    let glass_uv = vec2<f32>(in.uv.x * aspect, in.uv.y);
    let p1 = textureSample(pebble_tex, repeat_samp, glass_uv * 4.35).xy * 2.0 - 1.0;
    let rot37 = mat2x2<f32>(0.798635, -0.601815, 0.601815, 0.798635);
    let p2 = textureSample(
        pebble_tex,
        repeat_samp,
        (rot37 * glass_uv) * 7.45 + vec2<f32>(0.37, 0.61),
    ).xy * 2.0 - 1.0;
    let pebble_n = p1 * 0.64 + p2 * 0.36;
    var refract_n = pebble_n;

    // 2. Heartfelt-style raindrops: finite-difference water-lens normal + wet-trail frost clearing
    let rain_amt = pane.rain_time_params.x;
    var rain_clear = 0.0;
    var rain_drop = 0.0;
    var water_n = vec2<f32>(0.0);
    if rain_amt > 0.001 {
        let t = pane.rain_time_params.y;
        // Fine architectural window raindrop scale (~0.5-0.9 wire cells per bead)
        let r_uv = glass_uv * 1.75;
        let eps_r = 0.0022;
        let c_r = rain_field(r_uv, t, rain_amt);
        let cx_r = rain_field(r_uv + vec2<f32>(eps_r, 0.0), t, rain_amt).x;
        let cy_r = rain_field(r_uv + vec2<f32>(0.0, eps_r), t, rain_amt).x;
        let grad = vec2<f32>(cx_r - c_r.x, cy_r - c_r.x) / eps_r;
        // Light, crystal-thin water bead lensing without heavy dark edges
        water_n = clamp(grad * 0.0075, vec2<f32>(-1.05), vec2<f32>(1.05));
        rain_drop = smoothstep(0.06, 0.60, c_r.x);
        rain_clear = c_r.y;
        // Wet film fills in the rough etched pits, then delicate beads refract cleanly
        refract_n = mix(pebble_n * (1.0 - rain_clear * 0.80), water_n, rain_drop);
    }

    // 3. Depth-aware blur pyramid + embossed UV refraction + RGB chromatic dispersion
    let tex_dims = vec2<f32>(textureDimensions(lvl0_tex));
    let screen_uv = in.clip_pos.xy / tex_dims;
    let screen_aspect = tex_dims.x / max(tex_dims.y, 1.0);

    // Subtle, airy convex lensing inside thin raindrops
    let r_scale = pane.optical_params.z * mix(1.0, 1.42, rain_drop);
    let off = vec2<f32>(refract_n.x / screen_aspect, -refract_n.y) * r_scale;

    let r = sample_depth_glass(screen_uv + off * 1.07, in.world_pos, in.clip_pos.z, rain_clear).r;
    let g = sample_depth_glass(screen_uv + off,        in.world_pos, in.clip_pos.z, rain_clear).g;
    let b = sample_depth_glass(screen_uv + off * 0.93, in.world_pos, in.clip_pos.z, rain_clear).b;
    var color = vec3<f32>(r, g, b) * pane.tint_opacity.rgb;

    // Gentle luminous crescent inside thin water beads (avoids heavy dark outlines)
    if rain_drop > 0.01 {
        let belly = clamp(-water_n.y * 0.12 - water_n.x * 0.05, -0.07, 0.18);
        color = color * (1.0 + belly * rain_drop);
    }

    // 4. Interlayer fine square steel wire mesh refracted by the front surface normal
    //    Physically blocks a portion of transmitted light + reflects subtle silver sheen
    //    so wires stay naturally muted over dark shadows instead of glowing white.
    let wire_uv = glass_uv * pane.wire_glare_params.x + refract_n * pane.wire_glare_params.y;
    let cell = abs(fract(wire_uv - 0.5) - 0.5);
    let wire_d = min(cell.x, cell.y);
    let fw = max(fwidth(wire_d), 0.0045);
    let wire_mask = 1.0 - smoothstep(0.016 - fw, 0.030 + fw, wire_d);

    let bg_luma = dot(color, vec3<f32>(0.299, 0.587, 0.114));
    // Subtle light blocking by opaque metal wire + soft cool-silver reflection scaled by scene light
    let wire_base = color * (1.0 - wire_mask * 0.30);
    let wire_silver = mix(
        vec3<f32>(0.20, 0.25, 0.22),
        vec3<f32>(0.78, 0.83, 0.79),
        clamp(bg_luma * 0.95 + 0.08, 0.0, 1.0),
    );
    color = mix(wire_base, wire_silver, wire_mask * pane.wire_glare_params.z);

    // 5. Dual-lobe GGX microfacet specular ("宽泛柔光 + 细密颗粒流光") + Schlick Fresnel
    let n_bump = pane.optical_params.w * (1.0 - rain_clear * 0.72);
    let n_pebble = normalize(
        pane_n
        + pane_t * (pebble_n.x * n_bump)
        + pane_b * (pebble_n.y * n_bump)
    );
    let l_sun = normalize(lights.sun_dir_ambient.xyz);
    let h = normalize(l_sun + v);
    let ndh = max(dot(n_pebble, h), 0.0);
    let ndh_macro = max(dot(pane_n, h), 0.0);
    let vdh = max(dot(v, h), 0.0);
    let fres_h = f_schlick(vdh, 0.045);

    // Creamy luminous morning glare (broad) + crisp twinkling embossed micro-facets (crisp)
    let broad = mix(d_ggx(ndh_macro, 0.30), d_ggx(ndh, 0.245), 0.52);
    let crisp = d_ggx(ndh, 0.128);
    let glare = (broad * 0.62 + crisp * 0.24) * fres_h * pane.wire_glare_params.w;

    // Gentle secondary zenith sky reflection so pebbles stay tactile even over dark foliage
    let l_sky = normalize(vec3<f32>(0.15, 0.62, 0.77));
    let h_sky = normalize(l_sky + v);
    let sky_sparkle = d_ggx(max(dot(n_pebble, h_sky), 0.0), 0.18) * 0.018;

    // Crisp pinpoint specular catchlight on delicate convex raindrops
    let n_drop = normalize(pane_n + pane_t * (water_n.x * 0.45) + pane_b * (water_n.y * 0.45));
    let drop_glint = d_ggx(max(dot(n_drop, h), 0.0), 0.060) * fres_h * rain_drop * 0.44;

    // Subtle cool-neutral daylight tint on the specular veil (avoids muddy green glare)
    let glare_color = vec3<f32>(0.97, 0.99, 0.94);
    let ndv = max(dot(n_pebble, v), 0.0);
    let fres_view = f_schlick(ndv, 0.030);

    color = color
        + glare_color * (glare + drop_glint)
        + vec3<f32>(0.76, 0.84, 0.78) * (sky_sparkle + fres_view * 0.08);

    // Gentle ACES-like soft-knee rolloff preserving deep forest shadows & creamy highlights.
    color = (color * (2.51 * color + 0.03)) / (color * (2.43 * color + 0.59) + 0.14);

    return vec4<f32>(color, pane.tint_opacity.w);
}
