import ranim_render::frame::{FragmentOutput, frame, output_color_or_oit};
import ranim_render::view::{cam_uniforms, ordered_depth};
import super::base::{
    ItemInfo, PlaneData, basis_from_normal, item_is_zero_area, item_uses_even_odd_fill,
    item_uses_pixel_stroke,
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

fn cross_2d(a: vec2<f32>, b: vec2<f32>) -> f32 {
    return a.x * b.y - a.y * b.x;
}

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

fn offset_bezier(pos: vec2<f32>, A: vec2<f32>, _B: vec2<f32>, C: vec2<f32>) -> vec2<f32> {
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

    let off_y = pos - (A + (c + b * t.y) * t.y);
    let d2_y = dot(off_y, off_y);
    if (d2_y < best_d2) {
        best_off = off_y;
        best_d2 = d2_y;
    }

    let off_z = pos - (A + (c + b * t.z) * t.z);
    let d2_z = dot(off_z, off_z);
    if (d2_z < best_d2) {
        best_off = off_z;
    }
    return best_off;
}

fn offset_line(pos: vec2<f32>, A: vec2<f32>, B: vec2<f32>) -> vec2<f32> {
    let e = B - A;
    let w = pos - A;
    let ee = dot(e, e);
    let t = select(0.0, clamp(dot(w, e) / ee, 0.0, 1.0), ee > 1e-12);
    return w - e * t;
}

fn distance_bezier(pos: vec2<f32>, A: vec2<f32>, _B: vec2<f32>, C: vec2<f32>) -> f32 {
    return length(offset_bezier(pos, A, _B, C));
}

fn distance_line(pos: vec2<f32>, A: vec2<f32>, B: vec2<f32>) -> f32 {
    return length(offset_line(pos, A, B));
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
        let grad_screen = vec2<f32>(dot(jx, g), dot(jy, g));
        let dir_scale = length(grad_screen);
        return max(dir_scale, 1e-6);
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

// === SDF rendering (adapted for merged buffers) ===

struct SubpathAttr {
    end_idx: u32,
    nearest_idx: u32,
    d: f32,
    winding: i32,
    nearest_offset: vec2<f32>,
}

fn get_subpath_attr(
    pos: vec2<f32>,
    info: ItemInfo,
    start_local_idx: u32,
    use_pixel_metric: bool,
    inv_j: mat2x2<f32>,
) -> SubpathAttr {
    var attr: SubpathAttr;
    attr.end_idx = info.point_count;
    attr.nearest_idx = 0u;
    attr.d = 3.40282346638528859812e38;
    attr.winding = 0;
    attr.nearest_offset = vec2<f32>(0.0);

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

        var off: vec2<f32>;
        if (use_pixel_metric) {
            // Quadratic Beziers and lines are affine-invariant: mapping control points
            // relative to `pos` through `J^{-1}` yields the exact Euclidean distance in
            // screen pixels along edges, curves, corners, and round endpoint caps with
            // zero anisotropic ear/bow-tie distortion.
            let a_px = inv_j * (a - pos);
            let b_px = inv_j * (b - pos);
            let c_px = inv_j * (c - pos);
            off = select(
                offset_bezier(vec2<f32>(0.0), a_px, b_px, c_px),
                offset_line(vec2<f32>(0.0), a_px, c_px),
                is_line,
            );
        } else {
            off = select(offset_bezier(pos, a, b, c), offset_line(pos, a, c), is_line);
        }

        let dist = length(off);
        if dist < attr.d {
            attr.d = dist;
            attr.nearest_idx = i;
            attr.nearest_offset = off;
        }
        if item_is_closed(info, i) && !item_is_zero_area(info) {
            attr.winding += select(winding_bezier(pos, a, b, c), winding_line(pos, a, c), is_line);
        }
    }

    return attr;
}

fn render(pos: vec2<f32>, info: ItemInfo) -> vec4<f32> {
    // Evaluate smooth screen-space Jacobian of `pos` in uniform control flow
    // before the data-dependent subpath loop.
    let jx = dpdx(pos);
    let jy = dpdy(pos);
    let inv_j = invert_screen_jacobian(jx, jy);
    let use_pixels = item_uses_pixel_stroke(info);
    let use_pixel_metric = use_pixels && inv_j.valid;

    var idx = 0u;
    var d = 3.40282346638528859812e38;
    var winding = 0;
    var nearest_offset = vec2<f32>(0.0);

    var start_idx = 0u;
    while start_idx < info.point_count {
        let attr = get_subpath_attr(pos, info, start_idx, use_pixel_metric, inv_j.mat);
        if attr.d < d {
            idx = attr.nearest_idx;
            d = attr.d;
            nearest_offset = attr.nearest_offset;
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

    var stroke_width = mix(
        item_stroke_width(info, anchor_index),
        item_stroke_width(info, anchor_index + 1u),
        ratio
    );
    var stroke_rgba: vec4<f32> = mix(
        item_stroke_rgba(info, anchor_index),
        item_stroke_rgba(info, anchor_index + 1u),
        ratio
    );
    // World mode preserves legacy half-width semantics in local units;
    // Pixels mode interprets `stroke_width` as total thickness in screen pixels.
    let half_stroke_px = select(stroke_width / local_per_px, 0.5 * stroke_width, use_pixels);
    stroke_rgba.a *= compute_stroke_coverage_px(d_px, half_stroke_px);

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
    let color = render(pos, info);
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
    let color = render(pos, info);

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
    let local_pad = select(max_w, 0.0, use_pixels);
    let px_pad = select(QUAD_AA_MARGIN_PX, 0.5 * max_w + QUAD_AA_MARGIN_PX, use_pixels);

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
