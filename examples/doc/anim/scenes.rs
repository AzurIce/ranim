//! Interactive demonstrations of animation containers and built-in recipes
//! for the Ranim Book and rustdoc.

use std::f64::consts::PI;

use ranim::{
    anims::{
        creation::{Create, UnCreate, Write},
        fading::{FadeIn, FadeOut},
        morph::Morph,
        rotating::Rotate,
    },
    color::palettes::manim,
    glam::{DVec3, dvec3},
    items::vitem::{
        VItem,
        geometry::{Circle, RegularPolygon, Square},
    },
    prelude::*,
    utils::rate_functions::smooth,
};

/// Compare the three composition containers side by side across three rows:
/// top = `AnimSequence` (`seq!`), middle = `AnimStack` (`stack!`), bottom = `AnimLagged`.
#[scene]
#[wasm_demo_doc]
pub fn containers(r: &mut RanimScene) {
    let total_secs = 3.2;

    // Row 1 (Top): `AnimSequence` — four sequential steps on a single square.
    let mut runner = VItem::from(
        Square::new(0.85)
            .vstyled()
            .with_fill_color(manim::BLUE_C.with_alpha(0.75))
            .with_stroke_color(manim::BLUE_A)
            .with_stroke_width(0.055),
    );
    runner.shift(dvec3(-2.4, 1.8, 0.0));
    let mut top_seq = seq![
        runner
            .anim_mut(FadeIn)
            .with_duration(0.6)
            .with_rate_func(smooth)
    ];
    let shifted = runner.clone().with(|s| {
        s.shift(dvec3(4.8, 0.0, 0.0));
    });
    top_seq
        .push(
            runner
                .anim_mut(Morph::to(shifted))
                .with_duration(1.1)
                .with_rate_func(smooth),
        )
        .push(
            runner
                .anim_mut(Rotate::new(PI * 0.5, DVec3::Z))
                .with_duration(0.9)
                .with_rate_func(smooth),
        )
        .push(runner.anim_mut(FadeOut).with_duration(0.6));

    // Row 2 (Middle): `AnimStack` — all four tiles start at t = 0 in parallel.
    let mut stack_items: Vec<VItem> = (0..4)
        .map(|i| {
            let mut sq = VItem::from(
                Square::new(0.75)
                    .vstyled()
                    .with_fill_color(manim::GREEN_C.with_alpha(0.72))
                    .with_stroke_color(manim::GREEN_A)
                    .with_stroke_width(0.05),
            );
            sq.shift(dvec3(i as f64 * 1.6 - 2.4, 0.0, 0.0));
            sq
        })
        .collect();
    let mid_stack = stack_items
        .iter_mut()
        .map(|item| {
            let mut s = seq![
                item.anim_mut(Create)
                    .with_duration(1.0)
                    .with_rate_func(smooth)
            ];
            s.push(
                item.anim_mut(Rotate::new(PI * 0.5, DVec3::Z))
                    .with_duration(1.2)
                    .with_rate_func(smooth),
            )
            .hold(0.4)
            .push(item.anim_mut(FadeOut).with_duration(0.6));
            s
        })
        .into_stack();

    // Row 3 (Bottom): `AnimLagged` — four tiles staggered by lag_ratio = 0.3.
    let mut lag_items: Vec<VItem> = (0..4)
        .map(|i| {
            let mut sq = VItem::from(
                Square::new(0.75)
                    .vstyled()
                    .with_fill_color(manim::ORANGE.with_alpha(0.75))
                    .with_stroke_color(manim::YELLOW_C)
                    .with_stroke_width(0.05),
            );
            sq.shift(dvec3(i as f64 * 1.6 - 2.4, -1.8, 0.0));
            sq
        })
        .collect();
    let bot_lagged = lag_items
        .iter_mut()
        .map(|item| {
            let mut s = seq![
                item.anim_mut(FadeIn)
                    .with_duration(0.65)
                    .with_rate_func(smooth)
            ];
            s.hold(0.55).push(item.anim_mut(FadeOut).with_duration(0.5));
            s
        })
        .into_lagged(0.3);

    r.play(CameraFrame::default().show().with_duration(total_secs));
    r.play(top_seq);
    r.play(mid_stack);
    r.play(bot_lagged);
}

/// Showcase core `ranim-anims` recipes (`Create` -> `Rotate`, `Write` -> `Morph`, `FadeIn` -> `UnCreate`).
#[scene]
#[wasm_demo_doc]
pub fn recipes(r: &mut RanimScene) {
    let total_secs = 3.6;

    // Left: `Create` stroke/fill reveal followed by `Rotate` around its center.
    let mut left = VItem::from(
        Square::new(1.5)
            .vstyled()
            .with_fill_color(manim::BLUE_C.with_alpha(0.6))
            .with_stroke_color(manim::BLUE_A)
            .with_stroke_width(0.06),
    );
    left.shift(dvec3(-3.4, 0.0, 0.0));
    let mut left_seq = seq![
        left.anim_mut(Create)
            .with_duration(1.1)
            .with_rate_func(smooth)
    ];
    left_seq
        .push(
            left.anim_mut(Rotate::new(PI * 0.75, DVec3::Z))
                .with_duration(1.3)
                .with_rate_func(smooth),
        )
        .hold(0.6)
        .push(left.anim_mut(FadeOut).with_duration(0.6));

    // Center: `Write` outline-then-fill followed by `Morph` into a circle.
    let mut center = VItem::from(
        RegularPolygon::new(6, 0.95)
            .vstyled()
            .with_fill_color(manim::TEAL_C.with_alpha(0.65))
            .with_stroke_color(manim::TEAL_A)
            .with_stroke_width(0.06),
    );
    let target_circle = VItem::from(
        Circle::new(0.95)
            .vstyled()
            .with_fill_color(manim::YELLOW_C.with_alpha(0.65))
            .with_stroke_color(manim::YELLOW_A)
            .with_stroke_width(0.06),
    );
    let mut center_seq = seq![
        center
            .anim_mut(Write)
            .with_duration(1.1)
            .with_rate_func(smooth)
    ];
    center_seq
        .push(
            center
                .anim_mut(Morph::to(target_circle))
                .with_duration(1.3)
                .with_rate_func(smooth),
        )
        .hold(0.6)
        .push(center.anim_mut(FadeOut).with_duration(0.6));

    // Right: `FadeIn` followed by `UnCreate`.
    let mut right = VItem::from(
        Circle::new(0.85)
            .vstyled()
            .with_fill_color(manim::RED_C.with_alpha(0.65))
            .with_stroke_color(manim::RED_A)
            .with_stroke_width(0.06),
    );
    right.shift(dvec3(3.4, 0.0, 0.0));
    let mut right_seq = seq![
        right
            .anim_mut(FadeIn)
            .with_duration(0.9)
            .with_rate_func(smooth)
    ];
    right_seq.hold(1.3).push(
        right
            .anim_mut(UnCreate)
            .with_duration(1.4)
            .with_rate_func(smooth),
    );

    r.play(CameraFrame::default().show().with_duration(total_secs));
    r.play(left_seq);
    r.play(center_seq);
    r.play(right_seq);
}

/// Register the scenes provided by this doc example.
pub struct ScenesPlugin;

impl ranim::Plugin for ScenesPlugin {
    fn build(&self, app: &mut bevy_app::App) {
        app.add_scenes([containers::scene(), recipes::scene()]);
    }
}
