struct CameraUniforms {
    proj_mat: mat4x4<f32>,
    view_mat: mat4x4<f32>,
    inv_view_proj: mat4x4<f32>,
    cam_pos: vec4<f32>,
    half_frame_size: vec2<f32>,
    // Per-order depth bias epsilon: later items are pulled toward the camera
    // so coplanar surfaces resolve by scene insertion order.
    bias_epsilon: f32,
    _pad: u32,
}

@group(1) @binding(0) var<uniform> cam_uniforms: CameraUniforms;

// World-space position of the active camera.
fn camera_world_pos() -> vec3<f32> {
    return cam_uniforms.cam_pos.xyz;
}

// Reconstructs a world-space position from screen UV in [0, 1] (top-left origin)
// and a sampled hardware depth value in [0, 1].
fn world_pos_from_depth(uv: vec2<f32>, depth: f32) -> vec3<f32> {
    let ndc = vec4<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, depth, 1.0);
    let world = cam_uniforms.inv_view_proj * ndc;
    return world.xyz / world.w;
}

// Pulls a fragment's depth toward the camera by its item's scene order.
// Within DEPTH_ORDER_SPAN (normalized depth) this makes insertion order the
// tie-breaker for coplanar surfaces; farther items keep true depth ordering.
fn ordered_depth(frag_z: f32, order: f32) -> f32 {
    return frag_z - cam_uniforms.bias_epsilon * order;
}
