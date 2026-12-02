// Shared botanical sunlight uniform block bound at `@group(1) @binding(1)`
// alongside Ranim's built-in camera uniform at `@group(1) @binding(0)`.

struct BotanicalLights {
    // xyz = normalized sun direction (toward sun), w = hemisphere ambient weight
    sun_dir_ambient: vec4<f32>,
    // xyz = warm sunlight radiance, w = backlit leaf translucency strength
    sun_color_trans: vec4<f32>,
    // xyz = cool zenith sky fill color, w = specular cuticle sheen
    sky_color_spec: vec4<f32>,
    // xyz = warm foliage bounce color, w = scene time (seconds)
    bounce_color_time: vec4<f32>,
}

@group(1) @binding(1) var<uniform> lights: BotanicalLights;
