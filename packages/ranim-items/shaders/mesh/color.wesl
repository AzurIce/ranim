import ranim_render::frame::{FragmentOutput, output_color_or_oit};
import ranim_render::view::ordered_depth;
import super::base::{MeshSurface, MeshVertexOutput, mesh_vertex, orders};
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
    let surface = MeshSurface(world_pos, world_normal, vertex_color, uv, mesh_id);
    let color = shade(surface);
    let depth = ordered_depth(frag_pos.z, orders[mesh_id]);
    return output_color_or_oit(frag_pos, color, depth);
}
