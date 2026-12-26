import ranim_render::frame::{FragmentOutput, output_color_or_oit};
import ranim_render::view::ordered_depth;
import super::base::{MeshSurface, MeshVertexOutput, mesh_metas, mesh_vertex, resolve_normal};
import super::shading::shade;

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
fn fs_color(
    @builtin(position) frag_pos: vec4<f32>,
    @location(0) @interpolate(flat) mesh_id: u32,
    @location(1) world_pos: vec3<f32>,
    @location(2) vertex_color: vec4<f32>,
    @location(3) world_normal: vec3<f32>,
    @location(4) uv: vec2<f32>,
) -> FragmentOutput {
    let mesh_meta = mesh_metas[mesh_id];
    let resolved_normal = resolve_normal(world_pos, world_normal, mesh_meta.flags);
    let surface = MeshSurface(world_pos, resolved_normal, vertex_color, uv, mesh_id);
    let color = shade(surface);
    let depth = ordered_depth(frag_pos.z, mesh_meta.order);
    return output_color_or_oit(frag_pos, color, depth);
}
