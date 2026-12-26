use std::f64::consts::PI;

use ranim::{
    anims::{camera::Orbit, morph::Morph},
    color::palettes::manim,
    glam::DVec3,
    items::mesh::{MeshItem, Sphere, Surface},
    prelude::*,
    utils::rate_functions::{linear, smooth},
};

/// Comprehensive mesh morphing demo: sphere -> torus -> disc -> sphere
#[scene]
#[wasm_demo_doc]
#[output(dir = "./output/mesh_morph")]
fn mesh_morph(r: &mut RanimScene) {
    // Setup camera
    let phi = 70.0 * PI / 180.0;
    let theta = 30.0 * PI / 180.0;
    let distance = 8.0;

    let mut cam = CameraFrame::from_spherical(phi, theta, distance);
    cam.fovy = 50.0 * PI / 180.0;

    // Create meshes with better colors from manim palette
    let mut sphere = MeshItem::from(
        Sphere::new(2.0)
            .with_resolution((50, 30))
            .mstyled()
            .with_color(manim::BLUE_D), // Deep blue
    );

    let mut torus = MeshItem::from(
        create_torus_shape(2.0, 0.8, (50, 30))
            .mstyled()
            .with_color(manim::TEAL_D), // Teal for torus
    );

    let mut disc = MeshItem::from(
        create_disc_shape(2.5, (50, 30))
            .mstyled()
            .with_color(manim::PURPLE_D), // Purple for disc
    );

    let sphere_red = MeshItem::from(
        Sphere::new(2.0)
            .with_resolution((50, 30))
            .mstyled()
            .with_color(manim::MAROON_D), // Deep red
    );

    let mut mesh_sequence = seq![
        sphere
            .anim_mut(Morph::to(torus.clone()))
            .with_duration(2.5)
            .with_rate_func(smooth)
    ];
    mesh_sequence.hold(0.5).push(
        torus
            .anim_mut(Morph::to(disc.clone()))
            .with_duration(2.5)
            .with_rate_func(smooth),
    );
    mesh_sequence.hold(0.5).push(
        disc.anim_mut(Morph::to(sphere_red))
            .with_duration(2.5)
            .with_rate_func(smooth),
    );

    let total_secs = 9.0;
    let camera = cam
        .anim_mut(Orbit::new(DVec3::ZERO, 2.0))
        .with_duration(total_secs)
        .with_rate_func(linear);
    mesh_sequence.hold_to(total_secs);
    r.play(camera);
    r.play(mesh_sequence);

    // Add preview captures at key moments
    r.insert_time_mark(2.5, TimeMark::Capture("preview_torus.png".to_string()));
    r.insert_time_mark(5.5, TimeMark::Capture("preview_disc.png".to_string()));
}

/// Create a torus-like shape
fn create_torus_shape(major_radius: f64, minor_radius: f64, resolution: (u32, u32)) -> Surface {
    Surface::from_uv_func(
        |u, v| {
            let theta = u * 2.0 * PI;
            let phi = v * 2.0 * PI;

            let x = (major_radius + minor_radius * phi.cos()) * theta.cos();
            let y = (major_radius + minor_radius * phi.cos()) * theta.sin();
            let z = minor_radius * phi.sin();

            DVec3::new(x, y, z)
        },
        (0.0, 1.0),
        (0.0, 1.0),
        resolution,
    )
    .with_smooth_normals()
}

/// Create a flattened disc-like shape
fn create_disc_shape(radius: f64, resolution: (u32, u32)) -> Surface {
    Surface::from_uv_func(
        |u, v| {
            let theta = u * 2.0 * PI;
            let r = v * radius;

            let x = r * theta.cos();
            let y = r * theta.sin();
            let z = 0.3 * (1.0 - v) * (u * 4.0 * PI).sin(); // Small wave pattern

            DVec3::new(x, y, z)
        },
        (0.0, 1.0),
        (0.0, 1.0),
        resolution,
    )
    .with_smooth_normals()
}

/// Register the scenes provided by this example.
pub struct ScenesPlugin;

impl ranim::Plugin for ScenesPlugin {
    fn build(&self, app: &mut bevy_app::App) {
        app.add_scenes([mesh_morph::scene()]);
    }
}
