//! Wired embossed frosted glass showcase exercising Ranim's three rendering
//! extension axes simultaneously:
//!
//! - [`render::lighting`]: custom `@group(1)` lighting + `ranim_items::mesh::shading` override.
//! - [`render::glass`]: `ViewPhase::Transmissive` depth-aware blur pyramid, baked Smooth Voronoi
//!   embossed normals, interlayer wire refraction, dual-lobe GGX specular, and raindrops.
//! - [`render::vignette`]: `ViewPhase::PostProcess` ping-pong vignetting.
//!
//! Inspired by [`@neilsonks`](https://x.com/neilsonks) and the shader breakdown
//! [热门 Shader 解析 01｜夹丝磨砂玻璃](https://www.bilibili.com/video/BV1Z918z2EwR/).

#[path = "foliage.rs"]
pub mod foliage;
#[path = "render.rs"]
pub mod render;

use foliage::{build_foliage_cluster, build_sunlit_backdrop};
use ranim::{
    core::{
        animation::eval::pure::Pure,
        glam::{DAffine3, DQuat, DVec3, dvec3},
        transformed::TransformedExt,
    },
    prelude::*,
};
use render::{BotanicalLights, FrostedWireGlass};

fn smoothstep(edge0: f64, edge1: f64, x: f64) -> f64 {
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[scene(clear_color = "#0b1a0c")]
#[output(dir = "./output/frosted_wire_glass")]
fn frosted_wire_glass(r: &mut RanimScene) {
    let duration = 6.0;

    // 1. Perspective camera with gentle breathing parallax so wire refraction and
    //    embossed pebble highlights shimmer organically.
    r.play(
        Pure(move |alpha: f64| {
            let t = alpha * std::f64::consts::TAU;
            let pos = dvec3(0.28 * t.sin(), 0.14 * (t * 0.5).cos(), 4.65);
            CameraFrame {
                pos,
                facing: (DVec3::ZERO - pos).normalize(),
                up: DVec3::Y,
                perspective_blend: 1.0,
                fovy: 38.0_f64.to_radians(),
                ..Default::default()
            }
        })
        .with_duration(duration),
    );

    // 2. Animated morning sunlight sweeping gently across the upper-left glass surface.
    r.play(
        Pure(move |alpha: f64| {
            let t = alpha * std::f64::consts::TAU;
            BotanicalLights {
                sun_dir: dvec3(-0.36 + 0.10 * t.sin(), 0.24 + 0.06 * t.cos(), 0.90).normalize(),
                time: (alpha * duration) as f32,
                ..BotanicalLights::default()
            }
        })
        .with_duration(duration),
    );

    // 3. Sunlit morning garden sky & dappled canopy backdrop (`z = -4.8`).
    let backdrop = build_sunlit_backdrop();
    r.play(backdrop.show().with_duration(duration));

    // 4. Multi-depth 3D botanical foliage behind the glass:
    //    - Far canopy (`z ≈ -3.4 .. -2.4`): dissolves into creamy bokeh washes.
    //    - Midground branches (`z ≈ -1.55 .. -0.45`): soft sunlit emerald/chartreuse glow.
    //    - Close foreground leaves (`z ≈ -0.28 .. -0.18`): crisp silhouettes fractured
    //      by the embossed pebble refraction ("near-sharp, far-misty").
    struct ClusterSpec {
        seed: u64,
        center: DVec3,
        spread: DVec3,
        count: usize,
        size: (f64, f64),
        backlit: f64,
        sway_amp: f64,
        sway_phase: f64,
    }

    let clusters = [
        // Layer 1 — Far misty canopy
        ClusterSpec {
            seed: 101,
            center: dvec3(-2.1, -0.55, -3.2),
            spread: dvec3(2.2, 1.8, 0.45),
            count: 42,
            size: (0.75, 1.35),
            backlit: -0.02,
            sway_amp: 0.05,
            sway_phase: 0.2,
        },
        ClusterSpec {
            seed: 102,
            center: dvec3(1.85, 0.85, -3.1),
            spread: dvec3(2.4, 1.7, 0.45),
            count: 46,
            size: (0.70, 1.25),
            backlit: -0.10,
            sway_amp: 0.06,
            sway_phase: 1.4,
        },
        ClusterSpec {
            seed: 103,
            center: dvec3(0.3, -1.4, -2.8),
            spread: dvec3(2.8, 1.3, 0.40),
            count: 40,
            size: (0.68, 1.20),
            backlit: 0.04,
            sway_amp: 0.05,
            sway_phase: 2.5,
        },
        ClusterSpec {
            seed: 104,
            center: dvec3(0.2, 1.4, -2.9),
            spread: dvec3(2.5, 1.1, 0.35),
            count: 36,
            size: (0.65, 1.15),
            backlit: -0.12,
            sway_amp: 0.045,
            sway_phase: 3.7,
        },
        // Layer 2 — Midground dappled branches
        ClusterSpec {
            seed: 201,
            center: dvec3(-1.35, -1.15, -1.45),
            spread: dvec3(1.6, 0.95, 0.25),
            count: 34,
            size: (0.42, 0.76),
            backlit: 0.08,
            sway_amp: 0.045,
            sway_phase: 0.8,
        },
        ClusterSpec {
            seed: 202,
            center: dvec3(1.55, 0.25, -1.25),
            spread: dvec3(1.75, 1.50, 0.28),
            count: 44,
            size: (0.42, 0.78),
            backlit: 0.06,
            sway_amp: 0.055,
            sway_phase: 2.1,
        },
        ClusterSpec {
            seed: 203,
            center: dvec3(0.15, 1.05, -1.35),
            spread: dvec3(1.5, 0.85, 0.22),
            count: 30,
            size: (0.40, 0.72),
            backlit: -0.04,
            sway_amp: 0.042,
            sway_phase: 3.4,
        },
        // Layer 3 — Mid-near transition branches
        ClusterSpec {
            seed: 251,
            center: dvec3(0.65, -0.35, -0.62),
            spread: dvec3(1.35, 1.10, 0.12),
            count: 36,
            size: (0.34, 0.62),
            backlit: 0.14,
            sway_amp: 0.032,
            sway_phase: 1.1,
        },
        ClusterSpec {
            seed: 252,
            center: dvec3(2.25, 0.45, -0.58),
            spread: dvec3(1.10, 1.30, 0.12),
            count: 32,
            size: (0.34, 0.60),
            backlit: -0.08,
            sway_amp: 0.035,
            sway_phase: 2.8,
        },
        // Layer 4 — Close foliage pressing right behind the glass
        ClusterSpec {
            seed: 301,
            center: dvec3(0.85, 0.22, -0.24),
            spread: dvec3(1.05, 0.90, 0.05),
            count: 34,
            size: (0.26, 0.54),
            backlit: 0.18,
            sway_amp: 0.022,
            sway_phase: 0.5,
        },
        ClusterSpec {
            seed: 302,
            center: dvec3(0.75, -0.78, -0.22),
            spread: dvec3(1.15, 0.68, 0.05),
            count: 32,
            size: (0.26, 0.52),
            backlit: 0.16,
            sway_amp: 0.020,
            sway_phase: 1.9,
        },
        ClusterSpec {
            seed: 303,
            center: dvec3(2.05, -0.22, -0.26),
            spread: dvec3(1.00, 1.15, 0.05),
            count: 30,
            size: (0.28, 0.54),
            backlit: -0.06,
            sway_amp: 0.024,
            sway_phase: 3.1,
        },
    ];

    for spec in clusters {
        let mesh = build_foliage_cluster(
            spec.seed,
            spec.center,
            spec.spread,
            spec.count,
            spec.size,
            spec.backlit,
        );
        let pivot = spec.center;
        let amp = spec.sway_amp;
        let phase = spec.sway_phase;
        r.play(
            Pure(move |alpha: f64| {
                let t = alpha * std::f64::consts::TAU;
                let dx = amp * (t + phase).sin();
                let dy = amp * 0.45 * (t * 2.0 + phase).cos();
                let rot_z = (amp * 0.65) * (t + phase).cos();
                let xf = DAffine3::from_translation(pivot + dvec3(dx, dy, 0.0))
                    * DAffine3::from_rotation_z(rot_z)
                    * DAffine3::from_translation(-pivot);
                mesh.clone().transformed(xf)
            })
            .with_duration(duration),
        );
    }

    // 5. Hero embossed wired frosted glass pane:
    //    - Gently tilts so dual-lobe GGX pebble glints flow across the pane.
    //    - First half (0..2.4s): dry embossed wired frosted glass.
    //    - Second half (2.4..6.0s): animated raindrops glide down & clear frost trails.
    r.play(
        Pure(move |alpha: f64| {
            let secs = alpha * duration;
            let t = alpha * std::f64::consts::TAU;
            let yaw = 0.038 * (t - 0.5).sin();
            let pitch = 0.022 * (t + 0.4).cos();
            let rot = DQuat::from_euler(ranim::glam::EulerRot::YXZ, yaw, pitch, 0.0);
            let rain_amount = smoothstep(2.4, 3.6, secs) as f32;
            FrostedWireGlass {
                transform: DAffine3::from_rotation_translation(rot, DVec3::ZERO),
                rain_amount,
                time: secs as f32,
                ..FrostedWireGlass::default()
            }
        })
        .with_duration(duration),
    );

    r.insert_time_mark(1.4, TimeMark::Capture("preview.png".to_string()));
}

/// Register the scenes and custom render plugins provided by this example.
pub struct ScenesPlugin;

impl ranim::Plugin for ScenesPlugin {
    fn build(&self, app: &mut ranim::App) {
        app.add_scenes([frosted_wire_glass::scene()]);

        #[cfg(feature = "render")]
        {
            use ranim::{items::RanimItemsPlugin, render::RenderSetup};

            app.insert_resource(RenderSetup::new(|render_app| {
                render_app.add_plugins((RanimItemsPlugin, render::FrostedWireGlassRenderPlugin));
            }));
        }
    }
}
