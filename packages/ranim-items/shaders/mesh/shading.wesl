import super::base::{MeshSurface, resolve_normal};

fn shade(surface: MeshSurface) -> vec4<f32> {
    let normal = resolve_normal(surface.world_pos, surface.world_normal);
    let light_dir = normalize(vec3<f32>(0.3, 1.0, 0.5));
    let ambient = 0.35;
    let diffuse = abs(dot(normal, light_dir));
    let lit = ambient + (1.0 - ambient) * diffuse;
    return vec4<f32>(surface.base_color.rgb * lit, surface.base_color.a);
}
