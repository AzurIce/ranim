import ranim_render::view::ordered_depth;
import super::base::{MeshVertexOutput, mesh_metas, mesh_vertex};

@vertex
fn vs_main(
    @location(0) position: vec3<f32>,
    @location(1) mesh_id: u32,
    @location(2) vertex_color: vec4<f32>,
    @location(3) vertex_normal: vec3<f32>,
    @location(4) vertex_uv: vec2<f32>,
) -> MeshVertexOutput {
    return mesh_vertex(position, mesh_id, vertex_color, vertex_normal, vertex_uv);
}

@fragment
fn fs_depth(
    @builtin(position) frag_pos: vec4<f32>,
    @location(0) @interpolate(flat) mesh_id: u32,
    @location(1) world_pos: vec3<f32>,
    @location(2) vertex_color: vec4<f32>,
    @location(3) world_normal: vec3<f32>,
    @location(4) uv: vec2<f32>,
) -> @builtin(frag_depth) f32 {
    // Only write depth for opaque objects
    if (vertex_color.a < 0.99) {
        discard;
    }

    return ordered_depth(frag_pos.z, mesh_metas[mesh_id].order);
}
