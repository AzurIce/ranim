import ranim_render::frame::frame;
import ranim_render::view::cam_uniforms;
import super::base::{
    ItemInfo, PlaneData, basis_from_normal, is_segment_line, item_is_dashed,
    item_uses_pixel_stroke, make_screen_proj, quad_bezier_arc_len_2d, segment_arc_len_px,
};

@group(2) @binding(0) var<storage> item_infos: array<ItemInfo>;
@group(2) @binding(1) var<storage> planes: array<PlaneData>;
@group(2) @binding(2) var<storage> points3d: array<vec4<f32>>;
@group(2) @binding(3) var<storage> stroke_widths: array<f32>;
@group(2) @binding(4) var<storage, read_write> points2d: array<vec4<f32>>;
// clip_boxes: 5 i32 per item, laid out as [min_x, max_x, min_y, max_y, max_w, ...]
@group(2) @binding(5) var<storage, read_write> clip_boxes: array<atomic<i32>>;
@group(2) @binding(6) var<storage> transforms: array<mat4x4<f32>>;

@compute
@workgroup_size(256)
fn cs_main(
    @builtin(global_invocation_id) global_invocation_id: vec3<u32>,
) {
    let total_points = arrayLength(&points3d);
    let index = global_invocation_id.x;
    if index >= total_points {
        return;
    }

    // Binary search to find which item this point belongs to
    let item_count = arrayLength(&item_infos);
    var lo = 0u;
    var hi = item_count;
    while lo < hi {
        let mid = (lo + hi) / 2u;
        let info = item_infos[mid];
        if index < info.point_offset {
            hi = mid;
        } else if index >= info.point_offset + info.point_count {
            lo = mid + 1u;
        } else {
            lo = mid;
            break;
        }
    }
    let item_idx = lo;
    let info = item_infos[item_idx];
    let plane = planes[item_idx];
    let basis = basis_from_normal(plane.normal.xyz);
    let plane_origin = plane.origin.xyz;

    let p_vec = points3d[index];
    let p = p_vec.xyz;
    let is_closed = p_vec.w;
    let diff = p - plane_origin;

    let x = dot(diff, basis.u);
    let y = dot(diff, basis.v);

    // Local index within this item's points
    let local_idx = index - info.point_offset;
    let w = stroke_widths[info.attr_offset + local_idx / 2u];

    points2d[index] = vec4(x, y, is_closed, 0.0);

    let scale = 1000.0;
    let clip_base = item_idx * 5u;
    atomicMin(&clip_boxes[clip_base + 0u], i32(floor(x * scale)));
    atomicMax(&clip_boxes[clip_base + 1u], i32(ceil(x * scale)));
    atomicMin(&clip_boxes[clip_base + 2u], i32(floor(y * scale)));
    atomicMax(&clip_boxes[clip_base + 3u], i32(ceil(y * scale)));
    atomicMax(&clip_boxes[clip_base + 4u], i32(ceil(w * scale)));
}

// Compute per-subpath cumulative arc lengths (stored in anchor `.w`) and total
// subpath arc lengths (stored in handle `.w`) for dashed items.
@compute
@workgroup_size(64)
fn cs_arc_lengths(
    @builtin(global_invocation_id) global_invocation_id: vec3<u32>,
) {
    let item_idx = global_invocation_id.x;
    if (item_idx >= arrayLength(&item_infos)) {
        return;
    }
    let info = item_infos[item_idx];
    if (!item_is_dashed(info) || info.point_count < 3u) {
        return;
    }

    let use_pixels = item_uses_pixel_stroke(info);
    let mvp = cam_uniforms.proj_mat * cam_uniforms.view_mat * transforms[item_idx];
    let proj = make_screen_proj(mvp, planes[item_idx], frame.xy);

    let n = (info.point_count - 1u) / 2u * 2u;
    var sp_start = 0u;
    while (sp_start < n) {
        points2d[info.point_offset + sp_start].w = 0.0;
        var cum = 0.0;
        var sp_end = n;
        for (var i = sp_start; i < n; i += 2u) {
            let a = points2d[info.point_offset + i].xy;
            let b = points2d[info.point_offset + i + 1u].xy;
            let c = points2d[info.point_offset + i + 2u].xy;
            let len_ab = length(b - a);
            let len_bc = length(c - b);
            if (len_ab == 0.0) {
                if (len_bc == 0.0) {
                    points2d[info.point_offset + i + 2u].w = cum;
                    continue;
                }
                sp_end = i;
                break;
            }
            let is_line = is_segment_line(a, b, c);
            var seg_len = 0.0;
            if (use_pixels) {
                seg_len = segment_arc_len_px(proj, a, b, c, is_line, 1.0);
            } else {
                seg_len = select(
                    quad_bezier_arc_len_2d(a, b, c, 1.0),
                    length(c - a),
                    is_line,
                );
            }
            cum += seg_len;
            points2d[info.point_offset + i + 2u].w = cum;
        }
        for (var i = sp_start; i < sp_end; i += 2u) {
            points2d[info.point_offset + i + 1u].w = cum;
        }
        if (sp_end >= n) {
            break;
        }
        points2d[info.point_offset + sp_end + 1u].w = 0.0;
        sp_start = sp_end + 2u;
    }
}
