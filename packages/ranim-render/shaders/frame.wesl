@group(0) @binding(0) var<uniform> frame: vec3<u32>;
@group(0) @binding(1) var<storage, read_write> pixel_count: array<atomic<u32>>;
@group(0) @binding(2) var<storage, read_write> oit_colors: array<u32>;
@group(0) @binding(3) var<storage, read_write> oit_depths: array<f32>;

struct FragmentOutput {
    @location(0) color: vec4<f32>,
    @builtin(frag_depth) depth: f32,
}

fn linear_to_srgb(linear: vec3<f32>) -> vec3<f32> {
    let c = clamp(linear, vec3<f32>(0.0), vec3<f32>(1.0));
    let lo = 12.92 * c;
    let hi = 1.055 * pow(max(c, vec3<f32>(0.0)), vec3<f32>(1.0 / 2.4)) - 0.055;
    return select(hi, lo, c <= vec3<f32>(0.0031308));
}

fn srgb_to_linear(srgb: vec3<f32>) -> vec3<f32> {
    let c = clamp(srgb, vec3<f32>(0.0), vec3<f32>(1.0));
    let lo = c / 12.92;
    let hi = pow((c + 0.055) / 1.055, vec3<f32>(2.4));
    return select(hi, lo, c <= vec3<f32>(0.04045));
}

fn pack_color(color: vec4<f32>) -> u32 {
    let encoded = vec4<f32>(linear_to_srgb(color.rgb), clamp(color.a, 0.0, 1.0));
    return pack4x8unorm(encoded);
}

fn unpack_color(packed: u32) -> vec4<f32> {
    let decoded = unpack4x8unorm(packed);
    return vec4<f32>(srgb_to_linear(decoded.rgb), decoded.a);
}

fn output_color_or_oit(frag_pos: vec4<f32>, color: vec4<f32>, depth: f32) -> FragmentOutput {
    // Opaque: output directly
    if (color.a >= 0.99) {
        return FragmentOutput(color, depth);
    }

    // Transparent: write to OIT buffer, then discard
    let coords = vec2<u32>(floor(frag_pos.xy));
    let pixel_idx = coords.y * frame.x + coords.x;
    let layer_idx = atomicAdd(&pixel_count[pixel_idx], 1u);

    if (layer_idx < frame.z) {
        let buffer_idx = pixel_idx * frame.z + layer_idx;
        oit_colors[buffer_idx] = pack_color(color);
        oit_depths[buffer_idx] = depth;
    }

    discard;
    return FragmentOutput(vec4<f32>(0.0), 1.0); // To make wasm happy
}
