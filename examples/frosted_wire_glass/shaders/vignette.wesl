// Subtle photographic vignette + gentle filmic contrast polish (`ViewPhase::PostProcess`).

import ranim_render::fullscreen::{FullscreenVertexOutput, fullscreen_vertex};

@vertex
fn vs_main(@builtin(vertex_index) vertex_index: u32) -> FullscreenVertexOutput {
    return fullscreen_vertex(vertex_index);
}

struct VignetteUniform {
    // x = vignette strength, y = vignette softness, z = subtle S-curve contrast, w = unused
    params: vec4<f32>,
}

@group(0) @binding(0) var src_tex: texture_2d<f32>;
@group(0) @binding(1) var src_samp: sampler;
@group(0) @binding(2) var<uniform> vignette: VignetteUniform;

@fragment
fn fs_main(in: FullscreenVertexOutput) -> @location(0) vec4<f32> {
    let sample = textureSample(src_tex, src_samp, in.uv);
    let d = length((in.uv - vec2<f32>(0.5, 0.5)) * vec2<f32>(1.35, 1.0));
    let vig = 1.0 - vignette.params.x * smoothstep(0.42, 0.42 + vignette.params.y, d);
    let col = sample.rgb * vig;
    // Gentle warm-filmic contrast boost without crushing shadow detail
    let curved = mix(col, col * col * (3.0 - 2.0 * col), vignette.params.z);
    return vec4<f32>(curved, sample.a);
}
