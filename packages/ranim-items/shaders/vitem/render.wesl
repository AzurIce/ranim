import ranim_render::frame::{FragmentOutput, frame, output_color_or_oit};
import ranim_render::view::{cam_uniforms, ordered_depth};
import super::base::{
    DASH_CAP_BUTT, DASH_CAP_ROUND, DASH_CAP_SQUARE, ItemInfo, PlaneData, ScreenProj,
    basis_from_normal, cross_2d, item_dash_cap, item_is_dashed, item_is_zero_area,
    item_uses_even_odd_fill, item_uses_pixel_stroke, make_screen_proj, quad_bezier_arc_len_2d,
    segment_arc_len_px,
};

// === Merged VItem data (group 2) ===

@group(2) @binding(0) var<storage> item_infos: array<ItemInfo>;
@group(2) @binding(1) var<storage> planes: array<PlaneData>;
// clip_boxes: 5 i32 per item [min_x, max_x, min_y, max_y, max_w]
@group(2) @binding(2) var<storage> clip_boxes: array<i32>;
@group(2) @binding(3) var<storage> points: array<vec4<f32>>;
@group(2) @binding(4) var<storage> fill_rgbas: array<vec4<f32>>;
@group(2) @binding(5) var<storage> stroke_rgbas: array<vec4<f32>>;
@group(2) @binding(6) var<storage> stroke_widths: array<f32>;
@group(2) @binding(7) var<storage> transforms: array<mat4x4<f32>>;

// === Per-instance data passed from vertex to fragment ===

struct VertexOutput {
    @builtin(position) frag_pos: vec4<f32>,
    @location(0) pos: vec2<f32>,
    @location(1) @interpolate(flat) instance_id: u32,
}

// === Helper: access item's point/attr data ===

fn item_point(info: ItemInfo, local_idx: u32) -> vec2<f32> {
    return points[info.point_offset + local_idx].xy;
}

fn item_is_closed(info: ItemInfo, local_idx: u32) -> bool {
    return bool(points[info.point_offset + local_idx].z);
}

fn item_arc_len(info: ItemInfo, local_idx: u32) -> f32 {
    return points[info.point_offset + local_idx].w;
}

fn item_fill_rgba(info: ItemInfo, anchor_idx: u32) -> vec4<f32> {
    return fill_rgbas[info.attr_offset + anchor_idx];
}

fn item_stroke_rgba(info: ItemInfo, anchor_idx: u32) -> vec4<f32> {
    return stroke_rgbas[info.attr_offset + anchor_idx];
}

fn item_stroke_width(info: ItemInfo, anchor_idx: u32) -> f32 {
    return stroke_widths[info.attr_offset + anchor_idx];
}

// === SDF math ===

fn blend_color(f: vec4<f32>, b: vec4<f32>) -> vec4<f32> {
    let a = f.a + b.a * (1.0 - f.a);
    if (a <= 0.0) {
        return vec4<f32>(0.0);
    }
    let rgb = (f.rgb * f.a + b.rgb * b.a * (1.0 - f.a)) / a;
    return vec4<f32>(rgb, a);
}

fn solve_cubic(a: f32, b: f32, c: f32) -> vec3<f32> {
    let p = b - a * a / 3.0;
    let p3 = p * p * p;
    let q = a * (2.0 * a * a - 9.0 * b) / 27.0 + c;
    let d = q * q + 4.0 * p3 / 27.0;
    let offset = -a / 3.0;
    if (d >= 0.0) {
        let z = sqrt(d);
        let x = (vec2(z, -z) - q) / 2.0;
        let uv = sign(x) * pow(abs(x), vec2(1.0 / 3.0));
        return vec3(offset + uv.x + uv.y);
    }
    let v = acos(-sqrt(-27.0 / p3) * q / 2.0) / 3.0;
    let m = cos(v);
    let n = sin(v) * 1.732050808;
    return vec3(m + m, -n - m, n - m) * sqrt(-p / 3.0) + offset;
}

struct ClosestPoint {
    offset: vec2<f32>,
    t: f32,
}

fn closest_bezier(pos: vec2<f32>, A: vec2<f32>, _B: vec2<f32>, C: vec2<f32>) -> ClosestPoint {
    var B = mix(_B + vec2(1e-4), _B, abs(sign(_B * 2.0 - A - C)));
    let a = B - A;
    let b = A - B * 2.0 + C;
    let c = a * 2.0;
    let d = A - pos;
    let k = vec3(3.0 * dot(a, b), 2.0 * dot(a, a) + dot(d, b), dot(d, a)) / dot(b, b);
    let solved = solve_cubic(k.x, k.y, k.z);
    let t = vec3(
        clamp(solved.x, 0.0, 1.0),
        clamp(solved.y, 0.0, 1.0),
        clamp(solved.z, 0.0, 1.0),
    );
    var best_off = pos - (A + (c + b * t.x) * t.x);
    var best_d2 = dot(best_off, best_off);
    var best_t = t.x;

    let off_y = pos - (A + (c + b * t.y) * t.y);
    let d2_y = dot(off_y, off_y);
    if (d2_y < best_d2) {
        best_off = off_y;
        best_d2 = d2_y;
        best_t = t.y;
    }

    let off_z = pos - (A + (c + b * t.z) * t.z);
    let d2_z = dot(off_z, off_z);
    if (d2_z < best_d2) {
        best_off = off_z;
        best_t = t.z;
    }
    return ClosestPoint(best_off, best_t);
}

fn closest_line(pos: vec2<f32>, A: vec2<f32>, B: vec2<f32>) -> ClosestPoint {
    let e = B - A;
    let w = pos - A;
    let ee = dot(e, e);
    let t = select(0.0, clamp(dot(w, e) / ee, 0.0, 1.0), ee > 1e-12);
    return ClosestPoint(w - e * t, t);
}

fn winding_line(p: vec2<f32>, A: vec2<f32>, B: vec2<f32>) -> i32 {
    let cond: vec3<bool> = vec3(
        (p.y >= A.y),
        (p.y < B.y),
        (cross_2d(B - A, p - A) > 0.0)
    );
    if all(cond) {
        return 1;
    }
    if !any(cond) {
        return -1;
    }
    return 0;
}

fn winding_bezier(p: vec2<f32>, A: vec2<f32>, B: vec2<f32>, C: vec2<f32>) -> i32 {
    var w = winding_line(p, A, C);
    let a: vec2<f32> = C - A;
    let b: vec2<f32> = B - A;
    let denominator: f32 = cross_2d(a, b);
    if abs(denominator) < 1e-7 {
        return w;
    }
    let c: vec2<f32> = p - A;
    let bary: vec2<f32> = vec2<f32>(cross_2d(c, b), cross_2d(a, c)) / denominator;
    let d: vec2<f32> = vec2<f32>(bary.y * 0.5, 0.0) + 1.0 - bary.x - bary.y;
    let include_chord = select(B.y > A.y, denominator < 0.0, A.y != C.y);
    let in_lens = select(d.x > d.y, d.x >= d.y, include_chord) && (d.x * d.x - d.y) < 0.0;
    if in_lens {
        w += select(-1, 1, denominator < 0.0);
    }
    return w;
}

// === Screen-space derivatives & stroke width ===

const AA_HALF_PX: f32 = 0.5;
const QUAD_AA_MARGIN_PX: f32 = 2.0;

struct InvJacobian2D {
    valid: bool,
    // Columns of J^{-1} mapping local plane deltas (du, dv) -> screen pixel deltas (dx_s, dy_s).
    mat: mat2x2<f32>,
}

// Invert the smooth screen-space Jacobian `J = [dpdx(pos), dpdy(pos)]`
// (local plane units per screen pixel) to obtain `J^{-1} = d(screen)/d(local)`.
fn invert_screen_jacobian(jx: vec2<f32>, jy: vec2<f32>) -> InvJacobian2D {
    let det = jx.x * jy.y - jy.x * jx.y;
    let scale2 = max(dot(jx, jx), dot(jy, jy));
    if (abs(det) <= max(1e-12, 1e-8 * scale2)) {
        return InvJacobian2D(false, mat2x2<f32>(vec2(1.0, 0.0), vec2(0.0, 1.0)));
    }
    let inv_det = 1.0 / det;
    // J = [[jx.x, jy.x], [jx.y, jy.y]] => J^{-1} = inv_det * [[jy.y, -jy.x], [-jx.y, jx.x]]
    let col0 = vec2<f32>(jy.y, -jx.y) * inv_det;
    let col1 = vec2<f32>(-jy.x, jx.x) * inv_det;
    return InvJacobian2D(true, mat2x2<f32>(col0, col1));
}

// Computes local plane units per screen pixel along unit vector `dir`.
fn local_units_per_px_dir(jx: vec2<f32>, jy: vec2<f32>, dir: vec2<f32>) -> f32 {
    return max(length(vec2<f32>(dot(jx, dir), dot(jy, dir))), 1e-6);
}

// Computes local plane units per screen pixel along the local distance gradient `g`.
// Used in World stroke mode to convert the local SDF margin into a 1px screen-space
// anti-aliasing ramp without `dpdx(d)` centerline cancellation.
fn local_units_per_pixel(
    jx: vec2<f32>,
    jy: vec2<f32>,
    nearest_offset: vec2<f32>,
    d: f32,
) -> f32 {
    let iso_scale = sqrt(0.5 * (dot(jx, jx) + dot(jy, jy)));
    if (d > 1e-6) {
        let g = nearest_offset / d;
        return local_units_per_px_dir(jx, jy, g);
    }
    return max(iso_scale, 1e-6);
}

fn compute_stroke_coverage_px(d_px: f32, half_stroke_px: f32) -> f32 {
    let total_px = max(2.0 * half_stroke_px, 0.0);
    if (total_px <= 0.0) {
        return 0.0;
    }
    // 1px partition-of-unity AA ramp around the stroke edge, with linear
    // optical-coverage attenuation for sub-pixel (< 1px) hairlines.
    let eff_half_px = max(half_stroke_px, AA_HALF_PX);
    let subpixel_fade = clamp(total_px, 0.0, 1.0);
    return smoothstep(AA_HALF_PX, -AA_HALF_PX, d_px - eff_half_px) * subpixel_fade;
}

// === Dashed stroke SDF ===

fn euclid_mod(x: f32, m: f32) -> f32 {
    let r = x - floor(x / m) * m;
    return select(r, 0.0, r >= m || r < 0.0);
}

fn safe_normalize(v: vec2<f32>, fallback: vec2<f32>) -> vec2<f32> {
    let len = length(v);
    if (len > 1e-6) {
        return v / len;
    }
    let fb_len = length(fallback);
    if (fb_len > 1e-6) {
        return fallback / fb_len;
    }
    return vec2<f32>(1.0, 0.0);
}

struct DashEvalResult {
    sd_px: f32,
    subpixel_fade: f32,
}

fn eval_cap_sdf_px(
    d_perp: f32,
    s_signed: f32,
    half_w_px: f32,
    cap: u32,
) -> DashEvalResult {
    let total_px = max(2.0 * half_w_px, 0.0);
    if (total_px <= 0.0) {
        return DashEvalResult(1e30, 0.0);
    }
    let eff_half = max(half_w_px, AA_HALF_PX);
    let fade = clamp(total_px, 0.0, 1.0);
    var sd = 1e30;
    if (cap == DASH_CAP_BUTT) {
        sd = max(d_perp - eff_half, s_signed);
    } else if (cap == DASH_CAP_SQUARE) {
        sd = max(d_perp - eff_half, s_signed - eff_half);
    } else {
        // DASH_CAP_ROUND
        if (s_signed <= 0.0) {
            sd = d_perp - eff_half;
        } else {
            sd = length(vec2<f32>(d_perp, s_signed)) - eff_half;
        }
    }
    return DashEvalResult(sd, fade);
}

fn eval_cap_sdf_world(
    d_perp: f32,
    s_signed: f32,
    half_w_local: f32,
    cap: u32,
    jx: vec2<f32>,
    jy: vec2<f32>,
    t_dir: vec2<f32>,
    n_dir: vec2<f32>,
) -> DashEvalResult {
    if (half_w_local <= 0.0) {
        return DashEvalResult(1e30, 0.0);
    }
    let perp_scale = local_units_per_px_dir(jx, jy, n_dir);
    let tang_scale = local_units_per_px_dir(jx, jy, t_dir);
    let half_perp_px = half_w_local / perp_scale;
    let total_px = max(2.0 * half_perp_px, 0.0);
    let eff_half_perp_px = max(half_perp_px, AA_HALF_PX);
    let fade = clamp(total_px, 0.0, 1.0);
    let d_perp_px = d_perp / perp_scale;

    var sd = 1e30;
    if (cap == DASH_CAP_BUTT) {
        let sd_along_px = s_signed / tang_scale;
        sd = max(d_perp_px - eff_half_perp_px, sd_along_px);
    } else if (cap == DASH_CAP_SQUARE) {
        let eff_half_tang_px = max(half_w_local / tang_scale, AA_HALF_PX);
        let sd_along_px = s_signed / tang_scale - eff_half_tang_px;
        sd = max(d_perp_px - eff_half_perp_px, sd_along_px);
    } else {
        // DASH_CAP_ROUND
        if (s_signed <= 0.0) {
            sd = d_perp_px - eff_half_perp_px;
        } else {
            let r_local = length(vec2<f32>(d_perp, s_signed));
            var r_scale = perp_scale;
            if (r_local > 1e-6) {
                let grad_dir = (d_perp * n_dir + s_signed * t_dir) / r_local;
                r_scale = local_units_per_px_dir(jx, jy, grad_dir);
            }
            let eff_half_r_px = max(half_w_local / r_scale, AA_HALF_PX);
            sd = r_local / r_scale - eff_half_r_px;
        }
    }
    return DashEvalResult(sd, fade);
}

// Evaluates a single candidate dash interval `[c0, c1]` against the closest point
// on a segment spanning `[s_seg_start, s_seg_end]`.
fn eval_candidate_dash_on_segment(
    c0: f32,
    c1: f32,
    s: f32,
    s_seg_start: f32,
    s_seg_end: f32,
    t: f32,
    off: vec2<f32>,
    dist: f32,
    a_m: vec2<f32>,
    b_m: vec2<f32>,
    c_m: vec2<f32>,
    is_line: bool,
    w: f32,
    cap: u32,
    use_pixel_metric: bool,
    jx: vec2<f32>,
    jy: vec2<f32>,
) -> DashEvalResult {
    // Endpoint t == 0 (start of segment)
    if (t <= 1e-6) {
        // Dash strictly crosses this junction -> smooth round join matching solid stroke.
        if (c0 < s_seg_start - 1e-5 && s_seg_start + 1e-5 < c1) {
            if (use_pixel_metric) {
                let half_px = 0.5 * w;
                let eff_half = max(half_px, AA_HALF_PX);
                return DashEvalResult(dist - eff_half, clamp(2.0 * half_px, 0.0, 1.0));
            }
            let scale = local_units_per_pixel(jx, jy, off, dist);
            let half_px = w / scale;
            let eff_half = max(half_px, AA_HALF_PX);
            return DashEvalResult(dist / scale - eff_half, clamp(2.0 * half_px, 0.0, 1.0));
        }
        // Dash starts at or after s_seg_start (or dotted at s_seg_start).
        let t_out = safe_normalize(select(a_m - b_m, a_m - c_m, is_line), a_m - c_m);
        let along_out = dot(off, t_out);
        let perp_vec = off - along_out * t_out;
        let d_perp = select(dist, length(perp_vec), along_out > 0.0);
        let d_along = max(c0 - s_seg_start, 0.0) + max(along_out, 0.0);
        if (use_pixel_metric) {
            return eval_cap_sdf_px(d_perp, d_along, 0.5 * w, cap);
        }
        let n_dir = safe_normalize(
            select(off, perp_vec, along_out > 0.0),
            vec2<f32>(-t_out.y, t_out.x),
        );
        return eval_cap_sdf_world(d_perp, d_along, w, cap, jx, jy, t_out, n_dir);
    }

    // Endpoint t == 1 (end of segment)
    if (t >= 1.0 - 1e-6) {
        // Dash strictly crosses this junction -> smooth round join matching solid stroke.
        if (c0 < s_seg_end - 1e-5 && s_seg_end + 1e-5 < c1) {
            if (use_pixel_metric) {
                let half_px = 0.5 * w;
                let eff_half = max(half_px, AA_HALF_PX);
                return DashEvalResult(dist - eff_half, clamp(2.0 * half_px, 0.0, 1.0));
            }
            let scale = local_units_per_pixel(jx, jy, off, dist);
            let half_px = w / scale;
            let eff_half = max(half_px, AA_HALF_PX);
            return DashEvalResult(dist / scale - eff_half, clamp(2.0 * half_px, 0.0, 1.0));
        }
        // Dash ends at or before s_seg_end (or dotted at s_seg_end).
        let t_out = safe_normalize(select(c_m - b_m, c_m - a_m, is_line), c_m - a_m);
        let along_out = dot(off, t_out);
        let perp_vec = off - along_out * t_out;
        let d_perp = select(dist, length(perp_vec), along_out > 0.0);
        let d_along = max(s_seg_end - c1, 0.0) + max(along_out, 0.0);
        if (use_pixel_metric) {
            return eval_cap_sdf_px(d_perp, d_along, 0.5 * w, cap);
        }
        let n_dir = safe_normalize(
            select(off, perp_vec, along_out > 0.0),
            vec2<f32>(-t_out.y, t_out.x),
        );
        return eval_cap_sdf_world(d_perp, d_along, w, cap, jx, jy, t_out, n_dir);
    }

    // Interior of segment: `off` is perpendicular to the curve tangent at `t`.
    let s_signed = max(c0 - s, s - c1);
    if (use_pixel_metric) {
        return eval_cap_sdf_px(dist, s_signed, 0.5 * w, cap);
    }
    let tang = select(2.0 * ((b_m - a_m) + (a_m - 2.0 * b_m + c_m) * t), c_m - a_m, is_line);
    let t_dir = safe_normalize(tang, c_m - a_m);
    let n_dir = safe_normalize(off, vec2<f32>(-t_dir.y, t_dir.x));
    return eval_cap_sdf_world(dist, s_signed, w, cap, jx, jy, t_dir, n_dir);
}

fn eval_dashed_segment(
    info: ItemInfo,
    s: f32,
    s_seg_start: f32,
    s_seg_end: f32,
    subpath_len: f32,
    subpath_closed: bool,
    t: f32,
    off: vec2<f32>,
    dist: f32,
    a_m: vec2<f32>,
    b_m: vec2<f32>,
    c_m: vec2<f32>,
    is_line: bool,
    w: f32,
    use_pixel_metric: bool,
    jx: vec2<f32>,
    jy: vec2<f32>,
) -> DashEvalResult {
    let dash_len = max(info.dash_len, 0.0);
    let gap_len = info.dash_gap;
    let period = dash_len + gap_len;
    let cap = item_dash_cap(info);
    if (period <= 0.0 || subpath_len <= 0.0 || w <= 0.0) {
        return DashEvalResult(1e30, 0.0);
    }
    if (cap == DASH_CAP_BUTT && dash_len <= 0.0) {
        return DashEvalResult(1e30, 0.0);
    }

    let phase_0 = euclid_mod(info.dash_offset, period);
    let phase_l = euclid_mod(subpath_len + info.dash_offset, period);
    let phase_l_minus = select(phase_l, period, phase_l <= 1e-6);
    let start_in_dash = (dash_len > 0.0) && (phase_0 < dash_len - 1e-6);
    let end_in_dash = (dash_len > 0.0) && (phase_l_minus <= dash_len + 1e-6) && (phase_l_minus > 1e-6);
    let seam_connected = subpath_closed && start_in_dash && end_in_dash;
    let head_len = max(dash_len - phase_0, 0.0);
    let tail_len = phase_l_minus;

    let n = floor((s + info.dash_offset) / period);
    var best = DashEvalResult(1e30, 0.0);

    for (var step = 0; step < 2; step += 1) {
        let d0 = (n + f32(step)) * period - info.dash_offset;
        let d1 = d0 + dash_len;

        var c0 = max(d0, 0.0);
        var c1 = min(d1, subpath_len);
        var valid = false;
        if (dash_len > 0.0) {
            valid = c1 > c0 + 1e-6;
        } else {
            valid = d0 >= -1e-6 && d0 <= subpath_len + 1e-6;
            c0 = clamp(d0, 0.0, subpath_len);
            c1 = c0;
        }
        if (!valid) {
            continue;
        }

        if (seam_connected) {
            if (c0 <= 1e-5) {
                c0 = -tail_len;
            }
            if (c1 >= subpath_len - 1e-5) {
                c1 = subpath_len + head_len;
            }
        }

        // Skip dashes that lie strictly on an adjacent segment: each segment
        // already renders its own caps past its endpoints, preventing a dash
        // ending right at a sharp corner from bleeding a 1px AA sliver onto the
        // perpendicular edge.
        if (c1 <= s_seg_start + 1e-5 && c0 < s_seg_start - 1e-5) {
            continue;
        }
        if (c0 >= s_seg_end - 1e-5 && c1 > s_seg_end + 1e-5) {
            continue;
        }

        let res = eval_candidate_dash_on_segment(
            c0, c1, s, s_seg_start, s_seg_end, t, off, dist,
            a_m, b_m, c_m, is_line, w, cap, use_pixel_metric, jx, jy,
        );
        if (res.sd_px < best.sd_px) {
            best = res;
        }
    }

    return best;
}

// === SDF rendering (adapted for merged buffers) ===

struct SubpathAttr {
    end_idx: u32,
    nearest_idx: u32,
    d: f32,
    winding: i32,
    nearest_offset: vec2<f32>,
    dash_sd_px: f32,
    dash_fade: f32,
    dash_rgba: vec4<f32>,
}

fn get_subpath_attr(
    pos: vec2<f32>,
    info: ItemInfo,
    start_local_idx: u32,
    use_pixels: bool,
    use_pixel_metric: bool,
    inv_j: mat2x2<f32>,
    jx: vec2<f32>,
    jy: vec2<f32>,
    is_dashed: bool,
    proj: ScreenProj,
) -> SubpathAttr {
    var attr: SubpathAttr;
    attr.end_idx = info.point_count;
    attr.nearest_idx = 0u;
    attr.d = 3.40282346638528859812e38;
    attr.winding = 0;
    attr.nearest_offset = vec2<f32>(0.0);
    attr.dash_sd_px = 1e30;
    attr.dash_fade = 0.0;
    attr.dash_rgba = vec4<f32>(0.0);

    if (info.point_count < 3u) {
        return attr;
    }

    let cap_bound = select(1.0, 1.42, item_dash_cap(info) == DASH_CAP_SQUARE);
    let max_local_per_px = max(max(length(jx), length(jy)), 1e-6);

    let n = (info.point_count - 1u) / 2u * 2u;
    for (var i = start_local_idx; i < n; i += 2u) {
        let a = item_point(info, i);
        let b = item_point(info, i + 1u);
        let c = item_point(info, i + 2u);
        let len_ab = length(b - a);
        let len_bc = length(c - b);
        if len_ab == 0.0 {
            if len_bc == 0.0 {
                continue;
            }
            attr.end_idx = i;
            break;
        }

        var is_line = len_bc == 0.0;
        if !is_line {
            let v1 = (b - a) / len_ab;
            let v2 = (c - b) / len_bc;
            is_line = abs(cross_2d(v1, v2)) < 0.0001 && dot(v1, v2) > 0.0;
        }

        var cp: ClosestPoint;
        var a_m = a;
        var b_m = b;
        var c_m = c;
        if (use_pixel_metric) {
            // Quadratic Beziers and lines are affine-invariant: mapping control points
            // relative to `pos` through `J^{-1}` yields the exact Euclidean distance in
            // screen pixels along edges, curves, corners, and round endpoint caps with
            // zero anisotropic ear/bow-tie distortion.
            a_m = inv_j * (a - pos);
            b_m = inv_j * (b - pos);
            c_m = inv_j * (c - pos);
            if (is_line) {
                cp = closest_line(vec2<f32>(0.0), a_m, c_m);
            } else {
                cp = closest_bezier(vec2<f32>(0.0), a_m, b_m, c_m);
            }
        } else {
            if (is_line) {
                cp = closest_line(pos, a, c);
            } else {
                cp = closest_bezier(pos, a, b, c);
            }
        }

        let dist = length(cp.offset);
        if dist < attr.d {
            attr.d = dist;
            attr.nearest_idx = i;
            attr.nearest_offset = cp.offset;
        }
        let closed = item_is_closed(info, i);
        if closed && !item_is_zero_area(info) {
            attr.winding += select(winding_bezier(pos, a, b, c), winding_line(pos, a, c), is_line);
        }

        if (is_dashed && (!use_pixels || use_pixel_metric)) {
            let anchor_idx = i / 2u;
            let w0 = item_stroke_width(info, anchor_idx);
            let w1 = item_stroke_width(info, anchor_idx + 1u);
            let max_w = max(w0, w1);
            var within_bound = false;
            if (use_pixel_metric) {
                let eff_half = max(0.5 * max_w, AA_HALF_PX);
                within_bound = dist <= eff_half * cap_bound + AA_HALF_PX + 1.0;
            } else {
                let eff_half_local = max(max_w, AA_HALF_PX * max_local_per_px);
                within_bound = dist <= eff_half_local * cap_bound + 2.0 * max_local_per_px;
            }
            if (within_bound && max_w > 0.0) {
                let s_seg_start = item_arc_len(info, i);
                let s_seg_end = item_arc_len(info, i + 2u);
                let subpath_len = item_arc_len(info, i + 1u);
                var s_partial = 0.0;
                if (use_pixels) {
                    s_partial = segment_arc_len_px(proj, a, b, c, is_line, cp.t);
                } else {
                    s_partial = select(
                        quad_bezier_arc_len_2d(a, b, c, cp.t),
                        cp.t * length(c - a),
                        is_line,
                    );
                }
                let s = clamp(s_seg_start + s_partial, s_seg_start, s_seg_end);
                let w = mix(w0, w1, cp.t);
                let res = eval_dashed_segment(
                    info, s, s_seg_start, s_seg_end, subpath_len, closed,
                    cp.t, cp.offset, dist, a_m, b_m, c_m, is_line, w,
                    use_pixel_metric, jx, jy,
                );
                if (res.sd_px < attr.dash_sd_px) {
                    attr.dash_sd_px = res.sd_px;
                    attr.dash_fade = res.subpixel_fade;
                    attr.dash_rgba = mix(
                        item_stroke_rgba(info, anchor_idx),
                        item_stroke_rgba(info, anchor_idx + 1u),
                        cp.t,
                    );
                }
            }
        }
    }

    return attr;
}

fn render(pos: vec2<f32>, info: ItemInfo, instance_id: u32) -> vec4<f32> {
    // Evaluate smooth screen-space Jacobian of `pos` in uniform control flow
    // before the data-dependent subpath loop.
    let jx = dpdx(pos);
    let jy = dpdy(pos);
    let inv_j = invert_screen_jacobian(jx, jy);
    let use_pixels = item_uses_pixel_stroke(info);
    let use_pixel_metric = use_pixels && inv_j.valid;
    let is_dashed = item_is_dashed(info);

    var proj: ScreenProj;
    if (is_dashed && use_pixels) {
        let mvp = cam_uniforms.proj_mat * cam_uniforms.view_mat * transforms[instance_id];
        proj = make_screen_proj(mvp, planes[instance_id], frame.xy);
    }

    var idx = 0u;
    var d = 3.40282346638528859812e38;
    var winding = 0;
    var nearest_offset = vec2<f32>(0.0);
    var best_dash_sd_px = 1e30;
    var best_dash_fade = 0.0;
    var best_dash_rgba = vec4<f32>(0.0);

    var start_idx = 0u;
    while start_idx < info.point_count {
        let attr = get_subpath_attr(
            pos, info, start_idx, use_pixels, use_pixel_metric,
            inv_j.mat, jx, jy, is_dashed, proj,
        );
        if attr.d < d {
            idx = attr.nearest_idx;
            d = attr.d;
            nearest_offset = attr.nearest_offset;
        }
        if attr.dash_sd_px < best_dash_sd_px {
            best_dash_sd_px = attr.dash_sd_px;
            best_dash_fade = attr.dash_fade;
            best_dash_rgba = attr.dash_rgba;
        }
        winding += attr.winding;
        start_idx = attr.end_idx + 2u;
    }

    let is_even_odd = item_uses_even_odd_fill(info);
    let is_inside = select(winding != 0, (winding & 1) != 0, is_even_odd);
    let sgn = select(1.0, -1.0, is_inside);

    let local_per_px = select(
        local_units_per_pixel(jx, jy, nearest_offset, d),
        1.0,
        use_pixel_metric,
    );
    let d_px = select(d / local_per_px, d, use_pixel_metric);
    let sgn_d_px = sgn * d_px;

    let e = item_point(info, idx + 1u) - item_point(info, idx);
    let w = pos - item_point(info, idx);
    let ee = dot(e, e);
    let ratio = select(0.0, clamp(dot(w, e) / max(ee, 1e-12), 0.0, 1.0), ee > 1e-12);
    let anchor_index = idx / 2u;
    let has_fill = item_is_closed(info, idx) && !item_is_zero_area(info);
    var fill_rgba: vec4<f32> = select(
        vec4(0.0),
        mix(item_fill_rgba(info, anchor_index), item_fill_rgba(info, anchor_index + 1u), ratio),
        has_fill
    );
    fill_rgba.a *= smoothstep(AA_HALF_PX, -AA_HALF_PX, sgn_d_px);

    var stroke_rgba: vec4<f32>;
    if (is_dashed) {
        stroke_rgba = best_dash_rgba;
        let dash_cov = smoothstep(AA_HALF_PX, -AA_HALF_PX, best_dash_sd_px) * best_dash_fade;
        stroke_rgba.a *= dash_cov;
    } else {
        let stroke_width = mix(
            item_stroke_width(info, anchor_index),
            item_stroke_width(info, anchor_index + 1u),
            ratio
        );
        stroke_rgba = mix(
            item_stroke_rgba(info, anchor_index),
            item_stroke_rgba(info, anchor_index + 1u),
            ratio
        );
        // World mode preserves legacy half-width semantics in local units;
        // Pixels mode interprets `stroke_width` as total thickness in screen pixels.
        let half_stroke_px = select(stroke_width / local_per_px, 0.5 * stroke_width, use_pixels);
        stroke_rgba.a *= compute_stroke_coverage_px(d_px, half_stroke_px);
    }

    var f_color = blend_color(stroke_rgba, fill_rgba);

    if (f_color.a < 0.01) {
        discard;
    }

    return f_color;
}

// === Fragment shaders ===

@fragment
fn fs_main(
    @builtin(position) frag_pos: vec4<f32>,
    @location(0) pos: vec2<f32>,
    @location(1) @interpolate(flat) instance_id: u32,
) -> FragmentOutput {
    let info = item_infos[instance_id];
    let color = render(pos, info, instance_id);
    let depth = ordered_depth(frag_pos.z, planes[instance_id].origin.w);
    return output_color_or_oit(frag_pos, color, depth);
}

@fragment
fn fs_depth_only(
    @builtin(position) frag_pos: vec4<f32>,
    @location(0) pos: vec2<f32>,
    @location(1) @interpolate(flat) instance_id: u32,
) -> @builtin(frag_depth) f32 {
    let info = item_infos[instance_id];
    let color = render(pos, info, instance_id);

    if (color.a < 0.99) {
        discard;
    }

    return ordered_depth(frag_pos.z, planes[instance_id].origin.w);
}

// === Vertex shader ===

// Expands a quad corner `(base_u, base_v)` outward in the item's local 2D plane
// by the exact local amounts `(du, dv)` needed to cover at least `px_pad` screen
// pixels perpendicular to each quad edge. Expanding in local `(u, v)` and then
// projecting `c0 + u * cu + v * cv` keeps `out.pos` and `out.frag_pos` strictly
// consistent for perspective-correct fragment interpolation.
fn expand_quad_corner_local(
    c0: vec4<f32>,
    cu: vec4<f32>,
    cv: vec4<f32>,
    base_uv: vec2<f32>,
    sign_uv: vec2<f32>,
    px_pad: f32,
) -> vec2<f32> {
    let c = c0 + base_uv.x * cu + base_uv.y * cv;
    if (c.w <= 1e-4 || px_pad <= 0.0) {
        return base_uv;
    }

    let ndc = c.xy / c.w;
    let half_vp = 0.5 * vec2<f32>(f32(frame.x), f32(frame.y));
    // Screen-space derivatives `S = [ds/du, ds/dv]` at this corner.
    let eu = half_vp * (cu.xy - ndc * cu.w) / c.w;
    let ev = half_vp * (cv.xy - ndc * cv.w) / c.w;
    let det = abs(cross_2d(eu, ev));
    let len_eu = length(eu);
    let len_ev = length(ev);
    let det_floor = max(1e-4 * len_eu * len_ev, 1e-6);

    if (len_eu <= 1e-6 || len_ev <= 1e-6 || det <= det_floor) {
        return base_uv;
    }

    var du = px_pad * len_ev / det;
    var dv = px_pad * len_eu / det;

    // Finite perspective correction along the outward direction:
    // - If expanding deeper into the scene (`total_dw > 0`), `c_w` grows so the
    //   linear step falls short by `(1 + total_dw / c.w)`; compensate with
    //   `1 / max(1 - total_dw / c.w, 0.25)` (capped at 4x near the horizon).
    // - If expanding toward the camera (`total_dw < 0`), clamp so the vertex
    //   never crosses behind the camera plane (`c.w' >= 0.25 * c.w`).
    let total_dw = sign_uv.x * du * cu.w + sign_uv.y * dv * cv.w;
    if (total_dw > 0.0) {
        let boost = 1.0 / max(1.0 - total_dw / c.w, 0.25);
        du *= boost;
        dv *= boost;
    } else if (c.w + total_dw < 0.25 * c.w) {
        let allowed = 0.75 * c.w / max(-total_dw, 1e-6);
        du *= allowed;
        dv *= allowed;
    }

    return base_uv + sign_uv * vec2<f32>(du, dv);
}

@vertex
fn vs_main(
    @builtin(vertex_index) vertex_index: u32,
    @builtin(instance_index) instance_index: u32,
) -> VertexOutput {
    var out: VertexOutput;

    let info = item_infos[instance_index];
    let clip_base = instance_index * 5u;

    let scale = 1000.0;
    let min_x = f32(clip_boxes[clip_base + 0u]) / scale;
    let max_x = f32(clip_boxes[clip_base + 1u]) / scale;
    let min_y = f32(clip_boxes[clip_base + 2u]) / scale;
    let max_y = f32(clip_boxes[clip_base + 3u]) / scale;
    let max_w = f32(clip_boxes[clip_base + 4u]) / scale;

    let use_pixels = item_uses_pixel_stroke(info);
    let cap_factor = select(1.0, 1.42, item_is_dashed(info) && item_dash_cap(info) == DASH_CAP_SQUARE);
    let local_pad = select(max_w * cap_factor, 0.0, use_pixels);
    let px_pad = select(QUAD_AA_MARGIN_PX, 0.5 * max_w * cap_factor + QUAD_AA_MARGIN_PX, use_pixels);

    let is_min_x = (vertex_index & 2u) == 0u;
    let is_min_y = (vertex_index & 1u) == 0u;
    let sign_uv = vec2<f32>(select(1.0, -1.0, is_min_x), select(1.0, -1.0, is_min_y));
    let base_uv = vec2<f32>(
        select(max_x + local_pad, min_x - local_pad, is_min_x),
        select(max_y + local_pad, min_y - local_pad, is_min_y),
    );

    let plane_normal = planes[instance_index].normal.xyz;
    let basis = basis_from_normal(plane_normal);
    let plane_origin = planes[instance_index].origin.xyz;

    // Combine camera view-projection with the per-item local-to-world transform
    // so both clip-space derivatives and final vertex positions stay exact.
    let mvp = cam_uniforms.proj_mat * cam_uniforms.view_mat * transforms[instance_index];
    let c0 = mvp * vec4(plane_origin, 1.0);
    let cu = mvp * vec4(basis.u, 0.0);
    let cv = mvp * vec4(basis.v, 0.0);

    let uv = expand_quad_corner_local(c0, cu, cv, base_uv, sign_uv, px_pad);

    out.frag_pos = c0 + uv.x * cu + uv.y * cv;
    out.pos = uv;
    out.instance_id = instance_index;
    return out;
}
