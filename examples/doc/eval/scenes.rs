//! Interactive demonstrations of `Eval` (`Pure` vs `Iterative`) for the Ranim Book and rustdoc.

use std::f64::consts::TAU;

use ranim::{
    color::palettes::manim,
    core::animation::eval::{iterative::Iterative, pure::Pure},
    glam::dvec3,
    items::vitem::{
        VItem,
        geometry::{Circle, Line, Square},
    },
    prelude::*,
};

#[derive(Clone)]
struct PendulumState {
    theta: f64,
    omega: f64,
}

#[cfg(feature = "render")]
impl ranim::render::extract::Extract for PendulumState {
    fn extract(&self, ctx: &mut ranim::render::extract::ExtractContext<'_>) {
        let anchor = dvec3(2.8, 1.8, 0.0);
        let len = 2.6;
        let bob_pos = anchor + dvec3(len * self.theta.sin(), -len * self.theta.cos(), 0.0);

        let rod = Line::new(anchor, bob_pos).with(|l| {
            l.set_stroke_color(manim::GREY_B);
            l.stroke_width = 0.04;
        });
        let bob = Circle::new(0.28)
            .with(|c| {
                c.set_fill_color(manim::ORANGE)
                    .set_stroke_color(manim::YELLOW_C);
                c.stroke_width = 0.05;
            })
            .transformed(Translation(bob_pos));
        rod.extract(ctx);
        bob.extract(ctx);
    }
}

/// Side-by-side comparison of closed-form `Pure::new(|alpha| ...)` (left Lissajous curve)
/// and stateful `Iterative::from_fn(...)` (right nonlinear damped pendulum).
#[scene]
#[wasm_demo_doc]
pub fn pure_vs_iterative(r: &mut RanimScene) {
    let sim_secs = 4.5;

    // Left: `Pure::new` computes the exact state directly from normalized `alpha` in O(1).
    let lissajous = Pure::new(|alpha: f64| {
        let t = alpha * TAU;
        let pos = dvec3(-2.8 + 1.5 * (2.0 * t).sin(), 1.3 * (3.0 * t).cos(), 0.0);
        let mut marker = VItem::from(Square::new(0.48).with(|sq| {
            sq.set_fill_color(manim::BLUE_C.with_alpha(0.85))
                .set_stroke_color(manim::TEAL_B);
            sq.stroke_width = 0.05;
        }));
        marker.rotate_on_z(t);
        marker.shift(pos);
        marker
    })
    .with_duration(sim_secs);

    // Right: `Iterative::from_fn` integrates a nonlinear pendulum with memoized snapshots,
    // supporting both forward playback and backward timeline scrubbing.
    let pendulum = Iterative::from_fn(
        PendulumState {
            theta: 1.35,
            omega: 0.0,
        },
        move |state: &mut PendulumState, _alpha: f64, delta_alpha: f64| {
            let dt = sim_secs * delta_alpha;
            let acc = -9.8 / 2.6 * state.theta.sin() - 0.35 * state.omega;
            state.omega += acc * dt;
            state.theta += state.omega * dt;
        },
    )
    .with_steps(240)
    .with_duration(sim_secs);

    r.play(CameraFrame::default().show().with_duration(sim_secs));
    r.play(lissajous);
    r.play(pendulum);
}

/// Register the scenes and custom state extractor provided by this doc example.
pub struct ScenesPlugin;

impl ranim::Plugin for ScenesPlugin {
    fn build(&self, app: &mut bevy_app::App) {
        app.add_scenes([pure_vs_iterative::scene()]);

        #[cfg(feature = "render")]
        {
            use ranim::{
                items::RanimItemsPlugin,
                render::{RenderSetup, extract::ExtractPlugin},
            };

            app.insert_resource(RenderSetup::new(|render_app| {
                render_app
                    .add_plugins((RanimItemsPlugin, ExtractPlugin::<PendulumState>::default()));
            }));
        }
    }
}
