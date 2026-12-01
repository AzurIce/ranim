//! Interactive demonstrations of `Transformed<T, G>` for the Ranim Book and rustdoc.

use std::f64::consts::PI;

use ranim::{
    anims::{
        fading::{FadeIn, FadeOut},
        morph::Morph,
    },
    color::palettes::manim,
    glam::{DQuat, DVec3, dvec3},
    items::vitem::{
        VItem,
        geometry::{Circle, Square},
    },
    prelude::*,
    utils::rate_functions::smooth,
};

/// Compare rigid pose interpolation (`Transformed<Square, Rigid>` on the left)
/// against baked point-wise morphing (`VItem` on the right) over a nearly 180° turn.
#[scene]
#[wasm_demo_doc]
pub fn pose_vs_morph(r: &mut RanimScene) {
    let angle = PI * 0.92;
    let total_secs = 3.2;

    // Left: `Transformed<Square, Rigid>` interpolates rotation via quaternion slerp,
    // preserving side lengths and right angles throughout the turn.
    let mut rigid_sq = Square::new(2.0)
        .with(|sq| {
            sq.set_fill_color(manim::BLUE_C.with_alpha(0.65))
                .set_stroke_color(manim::BLUE_B);
            sq.stroke_width = 0.06;
        })
        .transformed(Rigid::from_translation(dvec3(-2.6, -0.8, 0.0)));
    let rigid_target = rigid_sq.clone().with(|sq| {
        sq.transform = Rigid {
            rotation: DQuat::from_rotation_z(angle),
            translation: dvec3(-2.6, 0.8, 0.0),
        };
    });

    // Right: `.bake()` writes points into world space; `Morph` linearly interpolates
    // each control point along a chord, visibly shrinking through the center.
    let mut baked_sq = Square::new(2.0)
        .with(|sq| {
            sq.set_fill_color(manim::ORANGE.with_alpha(0.65))
                .set_stroke_color(manim::YELLOW_C);
            sq.stroke_width = 0.06;
        })
        .transformed(Rigid::from_translation(dvec3(2.6, -0.8, 0.0)))
        .map_inner(VItem::from)
        .bake();
    let baked_target = Square::new(2.0)
        .with(|sq| {
            sq.set_fill_color(manim::ORANGE.with_alpha(0.65))
                .set_stroke_color(manim::YELLOW_C);
            sq.stroke_width = 0.06;
        })
        .transformed(Rigid {
            rotation: DQuat::from_rotation_z(angle),
            translation: dvec3(2.6, 0.8, 0.0),
        })
        .map_inner(VItem::from)
        .bake();

    let mut left_seq = seq![rigid_sq.anim_mut(FadeIn).with_duration(0.4)];
    left_seq
        .push(
            rigid_sq
                .anim_mut(Morph::to(rigid_target))
                .with_duration(1.8)
                .with_rate_func(smooth),
        )
        .hold(0.6)
        .push(rigid_sq.anim_mut(FadeOut).with_duration(0.4));

    let mut right_seq = seq![baked_sq.anim_mut(FadeIn).with_duration(0.4)];
    right_seq
        .push(
            baked_sq
                .anim_mut(Morph::to(baked_target))
                .with_duration(1.8)
                .with_rate_func(smooth),
        )
        .hold(0.6)
        .push(baked_sq.anim_mut(FadeOut).with_duration(0.4));

    r.play(CameraFrame::default().show().with_duration(total_secs));
    r.play(left_seq);
    r.play(right_seq);
}

/// Compare `compose_outer` (world-frame rotation around the world origin, sweeping an orbit)
/// against `compose_inner` (local-frame spin in place after an initial offset).
#[scene]
#[wasm_demo_doc]
pub fn outer_vs_inner(r: &mut RanimScene) {
    let total_secs = 3.0;
    let origin_dot = Circle::new(0.1).with(|c| {
        c.set_fill_color(manim::GREY_B).set_stroke_opacity(0.0);
    });

    // Blue square: shifted to +X first, then composed on the OUTSIDE (`H * F`),
    // so rotating on Z orbits around the world origin.
    let mut outer_sq = Square::new(1.1)
        .with(|sq| {
            sq.set_fill_color(manim::TEAL_C.with_alpha(0.7))
                .set_stroke_color(manim::TEAL_A);
        })
        .transformed(Rigid::from_translation(dvec3(2.2, 0.0, 0.0)));
    let outer_end = outer_sq.clone().with(|sq| {
        sq.compose_outer(Rigid::from_rotation(DQuat::from_rotation_z(PI * 0.75)));
    });

    // Coral square: shifted to -X first, then composed on the INSIDE (`F * H`),
    // so rotating on Z spins around its own local center at (-2.2, 0, 0).
    let mut inner_sq = Square::new(1.1)
        .with(|sq| {
            sq.set_fill_color(manim::RED_C.with_alpha(0.7))
                .set_stroke_color(manim::RED_A);
        })
        .transformed(Rigid::from_translation(dvec3(-2.2, 0.0, 0.0)));
    let inner_end = inner_sq.clone().with(|sq| {
        sq.compose_inner(Rigid::from_rotation(DQuat::from_rotation_z(PI * 0.75)));
    });

    let mut outer_seq = seq![outer_sq.anim_mut(FadeIn).with_duration(0.35)];
    outer_seq
        .push(
            outer_sq
                .anim_mut(Morph::to(outer_end))
                .with_duration(1.9)
                .with_rate_func(smooth),
        )
        .hold(0.75);

    let mut inner_seq = seq![inner_sq.anim_mut(FadeIn).with_duration(0.35)];
    inner_seq
        .push(
            inner_sq
                .anim_mut(Morph::to(inner_end))
                .with_duration(1.9)
                .with_rate_func(smooth),
        )
        .hold(0.75);

    r.play(CameraFrame::default().show().with_duration(total_secs));
    r.play(origin_dot.show().with_duration(total_secs));
    r.play(outer_seq);
    r.play(inner_seq);
    let _ = DVec3::ZERO;
}

/// Register the scenes and exact `Transformed` extractors provided by this doc example.
pub struct ScenesPlugin;

impl ranim::Plugin for ScenesPlugin {
    fn build(&self, app: &mut bevy_app::App) {
        app.add_scenes([pose_vs_morph::scene(), outer_vs_inner::scene()]);

        #[cfg(feature = "render")]
        {
            use ranim::{
                items::RanimItemsPlugin,
                render::{RenderSetup, extract::ExtractPlugin},
            };

            app.insert_resource(RenderSetup::new(|render_app| {
                render_app.add_plugins((
                    RanimItemsPlugin,
                    ExtractPlugin::<Transformed<Square, Rigid>>::default(),
                ));
            }));
        }
    }
}
