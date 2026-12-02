import super::base::resolve_normal;

fn shade(world_pos: vec3<f32>, world_normal: vec3<f32>, base_color: vec4<f32>) -> vec4<f32> {
    let normal = resolve_normal(world_pos, world_normal);
    let light_dir = normalize(vec3<f32>(0.3, 1.0, 0.5));
    let ambient = 0.35;
    let diffuse = abs(dot(normal, light_dir));
    let lit = ambient + (1.0 - ambient) * diffuse;
    return vec4<f32>(base_color.rgb * lit, base_color.a);
}
