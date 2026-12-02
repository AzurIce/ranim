// Separable 9-tap Gaussian blur pass used to construct the 4-level
// depth-aware blur pyramid (`lvl1` .. `lvl4`).

import ranim_render::fullscreen::{FullscreenVertexOutput, fullscreen_vertex};

@vertex
fn vs_main(@builtin(vertex_index) vertex_index: u32) -> FullscreenVertexOutput {
    return fullscreen_vertex(vertex_index);
}

struct BlurUniform {
    // xy = texel step along blur axis, zw = unused
    step: vec4<f32>,
}

@group(0) @binding(0) var src_tex: texture_2d<f32>;
@group(0) @binding(1) var src_samp: sampler;
@group(0) @binding(2) var<uniform> blur: BlurUniform;

@fragment
fn fs_main(in: FullscreenVertexOutput) -> @location(0) vec4<f32> {
    let step = blur.step.xy;

    var acc = textureSample(src_tex, src_samp, in.uv) * 0.204164;
    acc = acc + textureSample(src_tex, src_samp, in.uv + step * 1.407333) * 0.304005;
    acc = acc + textureSample(src_tex, src_samp, in.uv - step * 1.407333) * 0.304005;
    acc = acc + textureSample(src_tex, src_samp, in.uv + step * 3.294215) * 0.093913;
    acc = acc + textureSample(src_tex, src_samp, in.uv - step * 3.294215) * 0.093913;
    return acc;
}
