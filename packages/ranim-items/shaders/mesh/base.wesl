import ranim_render::view::cam_uniforms;

@group(2) @binding(0) var<storage> transforms: array<mat4x4<f32>>;
// Per-mesh global scene order, consumed by the depth-order bias.
@group(2) @binding(1) var<storage> orders: array<f32>;

struct MeshVertexOutput {
    @builtin(position) frag_pos: vec4<f32>,
    @location(0) @interpolate(flat) mesh_id: u32,
    @location(1) world_pos: vec3<f32>,
    @location(2) vertex_color: vec4<f32>,
    @location(3) world_normal: vec3<f32>,
    @location(4) uv: vec2<f32>,
}

struct MeshSurface {
    world_pos: vec3<f32>,
    world_normal: vec3<f32>,
    base_color: vec4<f32>,
    uv: vec2<f32>,
    mesh_id: u32,
}

fn mesh_vertex(
    position: vec3<f32>,
    mesh_id: u32,
    vertex_color: vec4<f32>,
    vertex_normal: vec3<f32>,
    vertex_uv: vec2<f32>,
) -> MeshVertexOutput {
    var out: MeshVertexOutput;

    let transform = transforms[mesh_id];
    let pos_world = transform * vec4<f32>(position, 1.0);

    // Normals are covectors: use the inverse transpose of the linear part.
    let axis_x = transform[0].xyz;
    let axis_y = transform[1].xyz;
    let axis_z = transform[2].xyz;
    let cofactor_x = cross(axis_y, axis_z);
    let cofactor_y = cross(axis_z, axis_x);
    let cofactor_z = cross(axis_x, axis_y);
    let inverse_determinant = 1.0 / dot(axis_x, cofactor_x);
    let normal_transform = mat3x3<f32>(cofactor_x, cofactor_y, cofactor_z) * inverse_determinant;

    out.frag_pos = cam_uniforms.proj_mat * cam_uniforms.view_mat * pos_world;
    out.mesh_id = mesh_id;
    out.world_pos = pos_world.xyz;
    out.vertex_color = vertex_color;
    out.world_normal = normal_transform * vertex_normal;
    out.uv = vertex_uv;

    return out;
}

fn resolve_normal(world_pos: vec3<f32>, world_normal: vec3<f32>) -> vec3<f32> {
    // Compute both normals unconditionally (derivatives require uniform control flow)
    let flat_normal = normalize(cross(dpdx(world_pos), dpdy(world_pos)));
    let smooth_normal = normalize(world_normal);

    // Select which normal to use based on whether world_normal is near-zero
    let use_flat = dot(world_normal, world_normal) < 0.0001;
    return select(smooth_normal, flat_normal, use_flat);
}
