use std::f64::consts::{PI, TAU};

use ranim::{
    color::palettes::manim,
    glam::DVec3,
    items::mesh::{Sphere, Surface},
    prelude::*,
    utils::rate_functions::smooth,
};
use ranim_anims::fading::FadeIn;
use ranim_items::vitem::text::TextItem;

const INTRO_SECS: f64 = 2.0;
const LABEL_DELAY_SECS: f64 = 1.0;
const LABEL_FADE_SECS: f64 = 1.0;
const ORBIT_SECS: f64 = 10.0;
const TOTAL_SECS: f64 = INTRO_SECS + ORBIT_SECS;

struct PlanetData {
    name: &'static str,
    radius: f64,
    orbit_radius: f64,
    color: ranim::color::AlphaColor<ranim::color::Srgb>,
    period: f64,
    initial_angle: f64,
    has_atmosphere: bool,
}

const PLANETS: &[PlanetData] = &[
    PlanetData {
        name: "Mercury",
        radius: 0.3,
        orbit_radius: 4.0,
        color: manim::GREY_C,
        period: 2.0,
        initial_angle: 0.0,
        has_atmosphere: false,
    },
    PlanetData {
        name: "Venus",
        radius: 0.5,
        orbit_radius: 6.0,
        color: manim::GOLD_E,
        period: 3.0,
        initial_angle: PI / 4.0,
        has_atmosphere: true,
    },
    PlanetData {
        name: "Earth",
        radius: 0.5,
        orbit_radius: 8.0,
        color: manim::BLUE_C,
        period: 4.0,
        initial_angle: PI / 2.0,
        has_atmosphere: true,
    },
    PlanetData {
        name: "Mars",
        radius: 0.4,
        orbit_radius: 10.0,
        color: manim::RED_C,
        period: 5.0,
        initial_angle: PI,
        has_atmosphere: false,
    },
    PlanetData {
        name: "Jupiter",
        radius: 1.2,
        orbit_radius: 14.0,
        color: manim::ORANGE,
        period: 8.0,
        initial_angle: 3.0 * PI / 2.0,
        has_atmosphere: true,
    },
    PlanetData {
        name: "Saturn",
        radius: 1.0,
        orbit_radius: 17.0,
        color: manim::GOLD_C,
        period: 10.0,
        initial_angle: TAU / 3.0,
        has_atmosphere: true,
    },
];

/// A planet label lives in planet-local coordinates above the pole,
/// billboarded via a `Scoped` [`BillboardMode::ViewPlane`] modifier.
fn planet_label(planet: &PlanetData) -> AnimDefNode {
    let label_z = planet.radius + 0.5;
    let mut text = TextItem::new(planet.name, 0.6).transformed(Translation(DVec3::ZERO));
    text.move_to(DVec3::ZERO);

    let mut sequence = AnimSequence::new();
    sequence
        .forward(LABEL_DELAY_SECS)
        .push(
            text.anim_mut(FadeIn)
                .with_duration(LABEL_FADE_SECS)
                .with_rate_func(smooth),
        )
        .hold_to(TOTAL_SECS);
    sequence
        .with_scope(BillboardMode::ViewPlane)
        .with_scope(scope::transform(Translation(DVec3::new(0.0, 0.0, label_z))))
}

/// Build a planet as a heterogeneous `Stack` of local body spheres and its
/// billboarded label track, driven together around the Sun by nested `Scoped`
/// transforms (`T(initial_pos)` composed under `Rz(orbit_angle)` starting at
/// `INTRO_SECS`).
fn planet_system(planet: &PlanetData) -> AnimDefNode {
    let initial_pos = DVec3::new(
        planet.orbit_radius * planet.initial_angle.cos(),
        planet.orbit_radius * planet.initial_angle.sin(),
        0.0,
    );
    let mut body_layers = AnimStack::new();

    if planet.has_atmosphere {
        let core = Sphere::new(planet.radius * 0.9)
            .with_resolution((20, 10))
            .mstyled()
            .with_color(planet.color.with_alpha(1.0));
        body_layers.push(core.show().with_duration(TOTAL_SECS));

        let atmosphere = Sphere::new(planet.radius)
            .with_resolution((20, 10))
            .mstyled()
            .with_color(planet.color.with_alpha(0.3));
        body_layers.push(atmosphere.show().with_duration(TOTAL_SECS));
    } else {
        let surface = Sphere::new(planet.radius)
            .with_resolution((20, 10))
            .mstyled()
            .with_color(planet.color.with_alpha(1.0));
        body_layers.push(surface.show().with_duration(TOTAL_SECS));
    }

    let total_angle = TAU * (ORBIT_SECS / planet.period);
    stack![body_layers, planet_label(planet)]
        .with_scope(scope::transform(Translation(initial_pos)))
        .with_scope(
            scope::rotate(total_angle, DVec3::Z, DVec3::ZERO)
                .at(INTRO_SECS)
                .with_duration(ORBIT_SECS)
                .with_linear_rate(),
        )
}

/// Fade one orbit ring in, then hold its final state for the full scene.
fn orbit_ring(planet: &PlanetData) -> AnimSequence {
    let major_radius = planet.orbit_radius;
    let minor_radius = 0.05;
    let mut ring = Surface::from_uv_func(
        move |u, v| {
            let u_angle = u * TAU;
            let v_angle = v * TAU;
            DVec3::new(
                (major_radius + minor_radius * v_angle.cos()) * u_angle.cos(),
                (major_radius + minor_radius * v_angle.cos()) * u_angle.sin(),
                minor_radius * v_angle.sin(),
            )
        },
        (0.0, 1.0),
        (0.0, 1.0),
        (128, 16),
    )
    .mstyled()
    .with_color(manim::GREY_C.with_alpha(0.3));

    let mut sequence = seq![
        ring.anim_mut(FadeIn)
            .with_duration(1.0)
            .with_rate_func(smooth),
    ];
    sequence.hold_to(TOTAL_SECS);
    sequence
}

fn orbit_rings() -> AnimStack {
    let mut rings = AnimStack::new();
    for planet in PLANETS {
        rings.push(orbit_ring(planet));
    }
    rings
}

fn planetary_systems() -> AnimStack {
    let mut planets = AnimStack::new();
    for planet in PLANETS {
        planets.push(planet_system(planet));
    }
    planets
}

#[scene]
#[wasm_demo_doc]
#[output(dir = "./output/solar_system")]
fn solar_system(r: &mut RanimScene) {
    let phi = 50.0f64.to_radians();
    let theta = -PI / 2.0;
    let distance = 60.0;
    let mut camera = CameraFrame::from_spherical(phi, theta, distance);
    camera.fovy = 30.0f64.to_radians();

    let sun = Sphere::new(2.0)
        .with_resolution((30, 15))
        .mstyled()
        .with_color(manim::YELLOW_C.with_alpha(0.5));
    // Stack -> Stack -> Scoped -> Stack: orbit rings and reusable scoped planet
    // systems remain visible as semantic groups in the preview Timeline.
    r.play(camera.show().with_duration(TOTAL_SECS));
    r.play(stack![
        sun.show().with_duration(TOTAL_SECS),
        orbit_rings(),
        planetary_systems(),
    ]);
    r.insert_time_mark(6.0, TimeMark::Capture("preview.png".to_owned()));
}

/// Register the scenes provided by this example.
pub struct ScenesPlugin;

impl ranim::Plugin for ScenesPlugin {
    fn build(&self, app: &mut bevy_app::App) {
        app.add_scenes([solar_system::scene()]);
    }
}
