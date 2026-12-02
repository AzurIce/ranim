struct CameraUniforms {
    proj_mat: mat4x4<f32>,
    view_mat: mat4x4<f32>,
    half_frame_size: vec2<f32>,
    // Per-order depth bias epsilon: later items are pulled toward the camera
    // so coplanar surfaces resolve by scene insertion order.
    bias_epsilon: f32,
    _pad: u32,
}

@group(1) @binding(0) var<uniform> cam_uniforms: CameraUniforms;

// Pulls a fragment's depth toward the camera by its item's scene order.
// Within DEPTH_ORDER_SPAN (normalized depth) this makes insertion order the
// tie-breaker for coplanar surfaces; farther items keep true depth ordering.
fn ordered_depth(frag_z: f32, order: f32) -> f32 {
    return frag_z - cam_uniforms.bias_epsilon * order;
}
