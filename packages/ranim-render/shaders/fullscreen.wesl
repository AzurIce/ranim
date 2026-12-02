struct FullscreenVertexOutput {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
}

fn fullscreen_vertex(vertex_index: u32) -> FullscreenVertexOutput {
    var out: FullscreenVertexOutput;
    // Generate a full-screen triangle:
    // (0, 0), (2, 0), (0, 2) covers (-1, -1) to (3, 3) in clip space
    // effectively covering the [-1, 1] range.
    let uv = vec2<f32>(f32((vertex_index << 1u) & 2u), f32(vertex_index & 2u));
    out.uv = uv;
    out.position = vec4<f32>(uv * 2.0 - 1.0, 0.0, 1.0);
    out.position.y = -out.position.y;
    return out;
}
