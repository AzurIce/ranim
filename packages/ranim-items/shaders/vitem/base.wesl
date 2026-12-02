// Per-item metadata shared by vitem compute and render shaders.
struct ItemInfo {
    point_offset: u32,
    point_count: u32,
    attr_offset: u32,
    attr_count: u32,
}

struct PlaneData {
    normal: vec4<f32>,
    origin: vec4<f32>,
}

struct Basis {
    u: vec3<f32>,
    v: vec3<f32>,
}

fn basis_from_normal(n: vec3<f32>) -> Basis {
    let arbitrary = select(vec3(1.0, 0.0, 0.0), vec3(0.0, 1.0, 0.0), abs(n.x) > 0.99);
    let basis_u = normalize(cross(n, arbitrary));
    let basis_v = cross(n, basis_u);
    return Basis(basis_u, basis_v);
}
