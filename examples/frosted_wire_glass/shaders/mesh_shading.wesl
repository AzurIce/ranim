// Overrides `ranim_items::mesh::shading` with high-contrast sunlit botanical
// foliage shading: deep shady forest shadows, luminous backlit chlorophyll
// translucency, and subtle waxy cuticle sheen.

import ranim_render::view::camera_world_pos;
import ranim_items::mesh::base::MeshSurface;
import frosted_wire_glass::lighting::lights;

fn shade(surface: MeshSurface) -> vec4<f32> {
    let albedo = surface.base_color.rgb;

    // Distant sunlit sky/garden backdrop: preserve soft luminous gradient directly.
    if surface.world_pos.z < -4.2 {
        return vec4<f32>(albedo, surface.base_color.a);
    }

    let v = normalize(camera_world_pos() - surface.world_pos);
    var n = normalize(surface.world_normal);
    if dot(n, v) < 0.0 {
        n = -n;
    }

    let l = normalize(lights.sun_dir_ambient.xyz);
    let sun_col = lights.sun_color_trans.rgb;
    let trans_strength = lights.sun_color_trans.w;

    // Deep forest shade ambient so shadows stay rich near-black emerald
    let hemi = n.y * 0.5 + 0.5;
    let ambient = mix(lights.bounce_color_time.rgb, lights.sky_color_spec.rgb, hemi)
        * lights.sun_dir_ambient.w;

    // Spatial canopy dappled-sunlight modulation so foliage has natural light & shadow pools
    let p = surface.world_pos;
    let sun_pool = clamp(
        0.55 + 0.45 * sin(p.x * 1.45 + p.y * 0.95) * cos(p.y * 1.35 - p.z * 0.8),
        0.18,
        1.15,
    );

    // Directional wrap diffuse
    let ndl_wrap = clamp((dot(n, l) + 0.22) / 1.22, 0.0, 1.0);
    let diffuse = sun_col * ndl_wrap * 0.85 * sun_pool;

    // Warm golden-green subsurface backlighting through thin leaves
    let back_wrap = clamp((-dot(n, l) + 0.38) / 1.38, 0.0, 1.0);
    let view_scatter = pow(clamp(dot(v, -l), 0.0, 1.0), 2.2);
    let sss_tint = vec3<f32>(1.22, 1.14, 0.42);
    let translucency = sun_col * sss_tint * (back_wrap * 0.36 + view_scatter * 0.28)
        * trans_strength * sun_pool;

    // Subtle waxy cuticle highlight
    let h = normalize(l + v);
    let spec = pow(max(dot(n, h), 0.0), 36.0) * lights.sky_color_spec.w * sun_pool;

    let lit = albedo * (ambient + diffuse + translucency) + sun_col * spec * 0.20;
    return vec4<f32>(lit, surface.base_color.a);
}
