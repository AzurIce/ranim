@group(0) @binding(0) var<uniform> frame: vec3<u32>;
@group(0) @binding(1) var<storage, read_write> pixel_count: array<atomic<u32>>;
@group(0) @binding(2) var<storage, read_write> oit_colors: array<u32>;
@group(0) @binding(3) var<storage, read_write> oit_depths: array<f32>;

struct FragmentOutput {
    @location(0) color: vec4<f32>,
    @builtin(frag_depth) depth: f32,
}

fn pack_color(color: vec4<f32>) -> u32 {
    let c = vec4<u32>(color * 255.0);
    return (c.r) | (c.g << 8u) | (c.b << 16u) | (c.a << 24u);
}

fn unpack_color(packed: u32) -> vec4<f32> {
    let r = f32(packed & 0xFFu) / 255.0;
    let g = f32((packed >> 8u) & 0xFFu) / 255.0;
    let b = f32((packed >> 16u) & 0xFFu) / 255.0;
    let a = f32((packed >> 24u) & 0xFFu) / 255.0;
    return vec4<f32>(r, g, b, a);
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
