import ranim_render::frame::{frame, oit_colors, oit_depths, pixel_count, unpack_color};
import ranim_render::fullscreen::{FullscreenVertexOutput, fullscreen_vertex};

@group(1) @binding(0) var depth_texture: texture_depth_2d;

@vertex
fn vs_main(@builtin(vertex_index) vertex_index: u32) -> FullscreenVertexOutput {
    return fullscreen_vertex(vertex_index);
}

struct Node {
    color: vec4<f32>,
    depth: f32,
}

// Simple blend function (standard alpha blending: src OVER dst)
fn blend(src: vec4<f32>, dst: vec4<f32>) -> vec4<f32> {
    let out_a = src.a + dst.a * (1.0 - src.a);
    if (out_a <= 0.0) { return vec4(0.0); }
    let out_rgb = (src.rgb * src.a + dst.rgb * dst.a * (1.0 - src.a)) / out_a;
    return vec4(out_rgb, out_a);
}

const MAX_LAYERS: u32 = 16u;

@fragment
fn fs_main(@builtin(position) frag_pos: vec4<f32>) -> @location(0) vec4<f32> {
    let coords = vec2<i32>(floor(frag_pos.xy));

    // Start with fully transparent
    var final_color = vec4<f32>(0.0);

    let pixel_idx = u32(coords.y) * frame.x + u32(coords.x);
    let count_atomic = atomicLoad(&pixel_count[pixel_idx]);
    let count = min(count_atomic, frame.z);

    if (count == 0u) {
        discard;
    }

    // Sample opaque depth
    let opaque_depth = textureLoad(depth_texture, vec2<u32>(coords), 0);

    var nodes: array<Node, 16>;

    let loops = min(count, MAX_LAYERS);

    // Load layers and filter by depth
    var valid_count = 0u;
    for (var i = 0u; i < loops; i++) {
        let buffer_idx = pixel_idx * frame.z + i;
        let layer_depth = oit_depths[buffer_idx];

        // Skip layers behind opaque surfaces
        if (layer_depth > opaque_depth) {
            continue;
        }

        nodes[valid_count].color = unpack_color(oit_colors[buffer_idx]);
        nodes[valid_count].depth = layer_depth;
        valid_count++;
    }

    if (valid_count == 0u) {
        discard;
    }

    // Sort valid layers by depth (back to front)
    for (var i = 0u; i < valid_count; i++) {
        for (var j = i + 1u; j < valid_count; j++) {
            if (nodes[i].depth < nodes[j].depth) {
                let temp = nodes[i];
                nodes[i] = nodes[j];
                nodes[j] = temp;
            }
        }
    }

    // Blend valid layers
    for (var i = 0u; i < valid_count; i++) {
        let src = nodes[i].color;
        let dst = final_color;
        final_color = blend(src, dst);
    }

    return final_color;
}
