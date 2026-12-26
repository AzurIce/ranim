// Per-item metadata and shared Bezier arc-length helpers used by vitem compute and render shaders.
const ITEM_FLAG_STROKE_WIDTH_PIXELS: u32 = 1u;
const ITEM_FLAG_FILL_RULE_EVEN_ODD: u32 = 2u;
const ITEM_FLAG_ZERO_AREA: u32 = 4u;
const ITEM_FLAG_STROKE_DASHED: u32 = 8u;
const ITEM_FLAG_DASH_CAP_SHIFT: u32 = 4u;
const ITEM_FLAG_DASH_CAP_MASK: u32 = 3u;

const DASH_CAP_BUTT: u32 = 0u;
const DASH_CAP_ROUND: u32 = 1u;
const DASH_CAP_SQUARE: u32 = 2u;

struct ItemInfo {
    point_offset: u32,
    point_count: u32,
    attr_offset: u32,
    attr_count: u32,
    flags: u32,
    dash_len: f32,
    dash_gap: f32,
    dash_offset: f32,
}

fn item_uses_pixel_stroke(info: ItemInfo) -> bool {
    return (info.flags & ITEM_FLAG_STROKE_WIDTH_PIXELS) != 0u;
}

fn item_uses_even_odd_fill(info: ItemInfo) -> bool {
    return (info.flags & ITEM_FLAG_FILL_RULE_EVEN_ODD) != 0u;
}

fn item_is_zero_area(info: ItemInfo) -> bool {
    return (info.flags & ITEM_FLAG_ZERO_AREA) != 0u;
}

fn item_is_dashed(info: ItemInfo) -> bool {
    return (info.flags & ITEM_FLAG_STROKE_DASHED) != 0u && info.dash_gap > 0.0;
}

fn item_dash_cap(info: ItemInfo) -> u32 {
    return (info.flags >> ITEM_FLAG_DASH_CAP_SHIFT) & ITEM_FLAG_DASH_CAP_MASK;
}

struct PlaneData {
    normal: vec4<f32>,
    origin: vec4<f32>,
}

struct Basis {
    u: vec3<f32>,
    v: vec3<f32>,
}

fn basis_from_normal(n: vec3<f32>) -> Basis {
    let arbitrary = select(vec3(1.0, 0.0, 0.0), vec3(0.0, 1.0, 0.0), abs(n.x) > 0.99);
    let basis_u = normalize(cross(n, arbitrary));
    let basis_v = cross(n, basis_u);
    return Basis(basis_u, basis_v);
}

fn cross_2d(a: vec2<f32>, b: vec2<f32>) -> f32 {
    return a.x * b.y - a.y * b.x;
}

fn is_segment_line(a: vec2<f32>, b: vec2<f32>, c: vec2<f32>) -> bool {
    let len_ab = length(b - a);
    let len_bc = length(c - b);
    if (len_bc == 0.0 || len_ab == 0.0) {
        return true;
    }
    let v1 = (b - a) / len_ab;
    let v2 = (c - b) / len_bc;
    return abs(cross_2d(v1, v2)) < 0.0001 && dot(v1, v2) > 0.0;
}

// Exact arc length of 2D quadratic Bezier B(u) = (1-u)^2*A + 2u(1-u)*B + u^2*C on [0, t].
// Uses 5-point Gauss-Legendre when speed is nearly constant (avoids cancellation near a -> 0 or t -> 0),
// and the closed-form analytical integral otherwise (exact even across hairpin cusps).
fn quad_bezier_arc_len_2d(a: vec2<f32>, b: vec2<f32>, c: vec2<f32>, t_in: f32) -> f32 {
    let t = clamp(t_in, 0.0, 1.0);
    if (t <= 0.0) {
        return 0.0;
    }
    let v0 = b - a;
    let v1 = a - 2.0 * b + c;
    let aa = dot(v1, v1);
    let cc = dot(v0, v0);
    if (aa <= 1e-12 && cc <= 1e-12) {
        return 0.0;
    }
    if (aa * t * t <= 0.01 * cc) {
        let u0 = 0.0469100770 * t;
        let u1 = 0.2307653449 * t;
        let u2 = 0.5000000000 * t;
        let u3 = 0.7692346551 * t;
        let u4 = 0.9530899230 * t;
        let sum = 0.1184634425 * (length(v0 + v1 * u0) + length(v0 + v1 * u4))
            + 0.2393143352 * (length(v0 + v1 * u1) + length(v0 + v1 * u3))
            + 0.2844444444 * length(v0 + v1 * u2);
        return 2.0 * t * sum;
    }
    let sqrt_a = sqrt(aa);
    let bb = dot(v0, v1);
    let w0 = bb / sqrt_a;
    let wt = (aa * t + bb) / sqrt_a;
    let s0 = sqrt(cc);
    let st = length(v0 + v1 * t);
    let cr = abs(cross_2d(v0, v1));
    let sqrt_k = cr / sqrt_a;
    let k = sqrt_k * sqrt_k;
    var log_term = 0.0;
    if (sqrt_k > 1e-6 * sqrt_a) {
        log_term = k * (asinh(wt / sqrt_k) - asinh(w0 / sqrt_k));
    }
    return max(0.0, (wt * st - w0 * s0 + log_term) / sqrt_a);
}

// Projection helper mapping item-local 2D plane coordinates to screen pixels.
struct ScreenProj {
    c0: vec4<f32>,
    cu: vec4<f32>,
    cv: vec4<f32>,
    half_vp: vec2<f32>,
    has_perspective: bool,
}

fn make_screen_proj(
    mvp: mat4x4<f32>,
    plane: PlaneData,
    frame_xy: vec2<u32>,
) -> ScreenProj {
    let basis = basis_from_normal(plane.normal.xyz);
    let c0 = mvp * vec4<f32>(plane.origin.xyz, 1.0);
    let cu = mvp * vec4<f32>(basis.u, 0.0);
    let cv = mvp * vec4<f32>(basis.v, 0.0);
    let half_vp = 0.5 * vec2<f32>(f32(frame_xy.x), f32(frame_xy.y));
    let has_perspective = max(abs(cu.w), abs(cv.w)) > 1e-6 * max(abs(c0.w), 1.0);
    return ScreenProj(c0, cu, cv, half_vp, has_perspective);
}

fn project_plane_to_px(proj: ScreenProj, p: vec2<f32>) -> vec2<f32> {
    let clip = proj.c0 + p.x * proj.cu + p.y * proj.cv;
    let w = max(clip.w, 1e-4);
    return (clip.xy / w) * proj.half_vp;
}

fn screen_speed_px(proj: ScreenProj, p: vec2<f32>, dp: vec2<f32>) -> f32 {
    let clip = proj.c0 + p.x * proj.cu + p.y * proj.cv;
    let dclip = dp.x * proj.cu + dp.y * proj.cv;
    let w = max(clip.w, 1e-4);
    let ds = proj.half_vp * (dclip.xy * w - clip.xy * dclip.w) / (w * w);
    return length(ds);
}

fn segment_arc_len_px(
    proj: ScreenProj,
    a: vec2<f32>,
    b: vec2<f32>,
    c: vec2<f32>,
    is_line: bool,
    t_in: f32,
) -> f32 {
    let t = clamp(t_in, 0.0, 1.0);
    if (t <= 0.0) {
        return 0.0;
    }
    if (is_line) {
        let pa = project_plane_to_px(proj, a);
        let pq = project_plane_to_px(proj, mix(a, c, t));
        return length(pq - pa);
    }
    if (!proj.has_perspective) {
        let pa = project_plane_to_px(proj, a);
        let pb = project_plane_to_px(proj, b);
        let pc = project_plane_to_px(proj, c);
        return quad_bezier_arc_len_2d(pa, pb, pc, t);
    }
    let v0 = b - a;
    let v1 = a - 2.0 * b + c;
    let u0 = 0.0469100770 * t;
    let u1 = 0.2307653449 * t;
    let u2 = 0.5000000000 * t;
    let u3 = 0.7692346551 * t;
    let u4 = 0.9530899230 * t;

    let p0 = a + (2.0 * v0 + v1 * u0) * u0;
    let p1 = a + (2.0 * v0 + v1 * u1) * u1;
    let p2 = a + (2.0 * v0 + v1 * u2) * u2;
    let p3 = a + (2.0 * v0 + v1 * u3) * u3;
    let p4 = a + (2.0 * v0 + v1 * u4) * u4;

    let dp0 = 2.0 * (v0 + v1 * u0);
    let dp1 = 2.0 * (v0 + v1 * u1);
    let dp2 = 2.0 * (v0 + v1 * u2);
    let dp3 = 2.0 * (v0 + v1 * u3);
    let dp4 = 2.0 * (v0 + v1 * u4);

    let sum = 0.1184634425 * (screen_speed_px(proj, p0, dp0) + screen_speed_px(proj, p4, dp4))
        + 0.2393143352 * (screen_speed_px(proj, p1, dp1) + screen_speed_px(proj, p3, dp3))
        + 0.2844444444 * screen_speed_px(proj, p2, dp2);
    return t * sum;
}
