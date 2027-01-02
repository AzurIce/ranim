//! Ranim is an animation engine written in rust based on wgpu, inspired by [3b1b/manim](https://github.com/3b1b/manim/) and [jkjkil4/JAnim](https://github.com/jkjkil4/JAnim).
//!
//! A project binary registers its scenes and hands control to the command
//! line interface:
//!
//! ```ignore
//! use ranim::prelude::*;
//!
//! #[scene]
//! fn hello(r: &mut RanimScene) { /* ... */ }
//!
//! fn main() {
//!     // cargo run -- preview | output | render hello | inspect scenes
//!     let mut app = App::new();
//!     app.add_scenes([hello::scene()]);
//!     ranim::cmd::run_cli(app.build()).unwrap();
//! }
//! ```
//!
//! Plugins organize larger projects and custom render configurations:
//!
//! ```
//! // Bring `bevy_ecs` into scope so `#[derive(Resource)]` resolves in external
//! // crates that depend only on `ranim` (no separate `bevy_ecs` dependency needed).
//! use ranim::bevy_ecs;
//! use ranim::{App, Plugin, Resource};
//!
//! /// Project resources must implement bevy's `Resource`.
//! #[derive(Resource)]
//! struct ProjectConfig(u32);
//!
//! struct ProjectPlugin;
//!
//! impl Plugin for ProjectPlugin {
//!     fn build(&self, app: &mut App) {
//!         app.insert_resource(ProjectConfig(42));
//!     }
//! }
//!
//! let mut app = App::new();
//! app.add_plugins(ProjectPlugin);
//! assert_eq!(app.world().resource::<ProjectConfig>().0, 42);
//! ```
//!
//! ## Coordinate System
//!
//! Ranim's coordinate system is right-handed coordinate:
//!
//! ```text
//!      +Y
//!      |
//!      |
//!      +----- +X
//!    /
//! +Z
//! ```
//!
#![warn(missing_docs)]
#![recursion_limit = "256"]
#![cfg_attr(docsrs, feature(doc_cfg))]
#![allow(rustdoc::private_intra_doc_links)]
#![doc(
    html_logo_url = "https://raw.githubusercontent.com/AzurIce/ranim/refs/heads/main/assets/ranim.svg",
    html_favicon_url = "https://raw.githubusercontent.com/AzurIce/ranim/refs/heads/main/assets/ranim.svg"
)]

extern crate self as ranim;

#[cfg(feature = "anims")]
pub use ranim_anims as anims;
pub use ranim_core as core;
#[cfg(feature = "items")]
pub use ranim_items as items;
#[cfg(feature = "render")]
pub use ranim_render as render;
#[cfg(feature = "typst")]
pub use ranim_typst as typst;

/// The project application: scenes, plugins, and resources
pub mod app;
/// Commands like preview and render
pub mod cmd;
pub use core::color;

/// Utils
pub mod utils {
    pub use ranim_core::utils::*;
}

/// The WebAssembly host for project binaries
#[cfg(all(target_arch = "wasm32", feature = "render"))]
pub mod wasm;

pub use app::{
    AppExt, Output, OutputFormat, RanimApp, Scene, SceneConfig, SceneConstructor, Scenes,
};
pub use bevy_app::{App, Plugin};
pub use bevy_ecs;
pub use bevy_ecs::prelude::Resource;
pub use core::animation::def_node::{AnimDef, AnimDefNode, AnimDefNodeContent, ItemAnimExt};
pub use core::animation::{AnimRecipe, AnimWriteBack, EvalRecipe};

pub use core::glam;
pub use ranim_core::{RanimScene, SealError, lagged, seq, stack};

/// The preludes
pub mod prelude {
    pub use crate::app::AppExt;
    pub use crate::{App, Plugin};
    pub use ranim_core::prelude::*;
    pub use ranim_core::{lagged, seq, stack};
    #[cfg(feature = "items")]
    pub use ranim_items::SampledNodeItemsExt;
    #[cfg(feature = "items")]
    pub use ranim_items::billboard::{Billboard, BillboardExt, BillboardMode, BillboardScopeExt};
    #[cfg(feature = "items")]
    pub use ranim_items::camera::CameraFrame;
    #[cfg(feature = "items")]
    pub use ranim_items::mesh::{MStyle, MStyled, MStyledExt};
    #[cfg(feature = "items")]
    pub use ranim_items::vitem::{DashCap, StrokeDash, VStyle, VStyled, VStyledExt};
    pub use ranim_macros::{output, scene, wasm_demo_doc};
}

#[cfg(all(test, feature = "anims"))]
mod typography_anim_tests {
    use crate::{
        RanimScene,
        anims::{
            creation::{Unwrite, Write},
            fading::{FadeIn, FadeOut},
            morph::Morph,
        },
        core::frame::EvaluatedFrame,
        items::vitem::{VPath, svg::SvgItem},
        prelude::*,
    };

    #[test]
    fn svg_item_runs_write_fade_and_morph_directly() {
        let svg_a = r##"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="100" viewBox="0 0 100 100">
            <path d="M 10 10 L 90 10 L 90 90 L 10 90 Z" fill="#ff0000"/>
        </svg>"##;
        let svg_b = r##"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="100" viewBox="0 0 100 100">
            <path d="M 20 20 L 80 20 L 50 80 Z" fill="#00ff00"/>
        </svg>"##;

        let mut item = SvgItem::from_svg_scaled(svg_a, 0.01);
        let mut scene = RanimScene::new();
        scene.play(seq![
            item.anim_mut(Write),
            item.anim_mut(Morph::to(SvgItem::from_svg_scaled(svg_b, 0.01))),
            item.anim_mut(FadeIn),
            item.anim_mut(FadeOut),
            item.anim_mut(Unwrite),
        ]);
        let sealed = scene.seal();
        let mut frame = EvaluatedFrame::new();
        for t in [0.25, 0.75, 1.5, 2.5, 3.5, 4.5] {
            sealed.eval_at_sec(t, &mut frame);
            assert!(!frame.column::<VPath>().is_empty());
        }
    }

    #[cfg(feature = "typst")]
    #[test]
    fn typst_item_and_text_item_run_write_fade_and_morph_directly() {
        use crate::items::vitem::{text::TextItem, typst::TypstItem};

        let mut typst_item = TypstItem::math("a + b = c");
        let mut text_item = TextItem::new("user_id < 50% ($100)", 0.5);
        let mut scene = RanimScene::new();
        scene.play(stack![
            seq![
                typst_item.anim_mut(Write),
                typst_item.anim_mut(Morph::to(TypstItem::math_display("x^2 + y^2 = r^2"))),
                typst_item.anim_mut(FadeIn),
                typst_item.anim_mut(FadeOut),
            ],
            seq![
                text_item.anim_mut(Write),
                text_item.anim_mut(Morph::to(TextItem::new("#tag *bold*", 0.6))),
                text_item.anim_mut(FadeIn),
                text_item.anim_mut(Unwrite),
            ],
        ]);
        let sealed = scene.seal();
        let mut frame = EvaluatedFrame::new();
        for t in [0.25, 0.75, 1.5, 2.5, 3.5] {
            sealed.eval_at_sec(t, &mut frame);
            assert!(!frame.column::<VPath>().is_empty());
        }
    }

    #[cfg(all(feature = "typst", feature = "render"))]
    #[test]
    fn typst_and_text_items_resolve_billboard_mode_scope_through_post_extract() {
        use crate::{
            core::glam::dvec3,
            items::{
                billboard::{BillboardPlugin, BillboardState},
                vitem::{text::TextItem, typst::TypstItem},
            },
            render::{extract::ExtractPlugin, schedule::RenderSchedule, world::RenderTransform},
        };
        use bevy_app::SubApp;

        let cam =
            CameraFrame::from_spherical(50.0f64.to_radians(), -std::f64::consts::FRAC_PI_2, 30.0);
        let anchor = dvec3(4.0, 5.0, 2.0);
        let mut scene = RanimScene::new();
        scene.play(cam.show().with_duration(2.0));
        scene.play(
            stack![
                TypstItem::math("x^2").show().with_duration(2.0),
                TextItem::new("label", 0.5).show().with_duration(2.0),
            ]
            .with_scope(BillboardMode::ViewPlane)
            .with_scope(scope::transform(Translation(anchor))),
        );
        let sealed = scene.seal();
        let mut frame = EvaluatedFrame::new();
        sealed.eval_at_sec(1.0, &mut frame);
        assert!(!frame.column::<BillboardState>().is_empty());

        let mut render_app = SubApp::new();
        render_app.insert_resource(frame);
        render_app.add_plugins((
            ExtractPlugin::<CameraFrame>::default(),
            ExtractPlugin::<WorldTransform>::default(),
            BillboardPlugin,
        ));
        render_app.world_mut().run_schedule(RenderSchedule::Extract);

        let world = render_app.world_mut();
        let mut q = world.query::<(&crate::items::billboard::RenderBillboard, &RenderTransform)>();
        let count = q.iter(world).count();
        assert!(
            count >= 2,
            "expected typst + text billboard entities, got {count}"
        );
        for (_, tf) in q.iter(world) {
            let pos = tf.0.transform_point3(crate::glam::Vec3::ZERO);
            assert!(
                pos.abs_diff_eq(anchor.as_vec3(), 1e-4),
                "resolved billboard anchor {pos:?} != {anchor:?}"
            );
        }
    }
}
