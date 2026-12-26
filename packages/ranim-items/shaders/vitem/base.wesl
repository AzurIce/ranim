// Per-item metadata shared by vitem compute and render shaders.
const ITEM_FLAG_STROKE_WIDTH_PIXELS: u32 = 1u;
const ITEM_FLAG_FILL_RULE_EVEN_ODD: u32 = 2u;
const ITEM_FLAG_ZERO_AREA: u32 = 4u;

struct ItemInfo {
    point_offset: u32,
    point_count: u32,
    attr_offset: u32,
    attr_count: u32,
    flags: u32,
}

fn item_uses_pixel_stroke(info: ItemInfo) -> bool {
    return (info.flags & ITEM_FLAG_STROKE_WIDTH_PIXELS) != 0u;
}

fn item_uses_even_odd_fill(info: ItemInfo) -> bool {
    return (info.flags & ITEM_FLAG_FILL_RULE_EVEN_ODD) != 0u;
}

fn item_is_zero_area(info: ItemInfo) -> bool {
    return (info.flags & ITEM_FLAG_ZERO_AREA) != 0u;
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
