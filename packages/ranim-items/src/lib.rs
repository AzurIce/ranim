//! Ranim's built-in items
#![recursion_limit = "256"]
#![warn(missing_docs)]
#![cfg_attr(docsrs, feature(doc_cfg))]
#![allow(rustdoc::private_intra_doc_links)]
#![doc(
    html_logo_url = "https://raw.githubusercontent.com/AzurIce/ranim/refs/heads/main/assets/ranim.svg",
    html_favicon_url = "https://raw.githubusercontent.com/AzurIce/ranim/refs/heads/main/assets/ranim.svg"
)]

pub mod billboard;
pub mod camera;
pub mod debug;
/// Hierarchical scene-graph composition for items.
pub mod hierarchy;
pub mod mesh;
pub mod vitem;

use ranim_core::{animation::refs::SampledNode, glam::DVec3};

/// Extension methods on [`SampledNode`] for computing world-space bounds across
/// built-in `ranim-items` geometry ([`vitem::VPath`] and [`mesh::Mesh`]).
pub trait SampledNodeItemsExt {
    /// Merged world-space AABB across all [`vitem::VPath`] and [`mesh::Mesh`]
    /// entities in this sampled subtree, each transformed by its own
    /// [`WorldTransform`](ranim_core::lower::WorldTransform).
    fn world_aabb(&self) -> Option<[DVec3; 2]>;

    /// Center of [`Self::world_aabb`], or `None` when the subtree contains no
    /// `VPath` or `Mesh` geometry.
    fn world_center(&self) -> Option<DVec3> {
        let [min, max] = self.world_aabb()?;
        Some((min + max) * 0.5)
    }
}

impl SampledNodeItemsExt for SampledNode<'_> {
    fn world_aabb(&self) -> Option<[DVec3; 2]> {
        let vpath_aabb = self.aabb_of::<vitem::VPath>();
        let mesh_aabb = self.aabb_of::<mesh::Mesh>();
        match (vpath_aabb, mesh_aabb) {
            (Some([a_min, a_max]), Some([b_min, b_max])) => {
                Some([a_min.min(b_min), a_max.max(b_max)])
            }
            (Some(a), None) => Some(a),
            (None, Some(b)) => Some(b),
            (None, None) => None,
        }
    }
}

#[cfg(feature = "render")]
pub use {
    billboard::BillboardPlugin, camera::CameraFramePlugin, mesh::MeshItemPlugin, vitem::VItemPlugin,
};

/// Installs the built-in render plugins: camera frame, billboard resolution,
/// vector items, and mesh items. This is what the default render setup of a
/// project binary uses; install it explicitly when composing a custom
/// [`RenderSetup`](ranim_render::RenderSetup) with additional extraction
/// plugins, and do not combine it with the individual plugins (they are
/// unique in a bevy app).
#[cfg(feature = "render")]
pub struct RanimItemsPlugin;

#[cfg(feature = "render")]
impl bevy_app::Plugin for RanimItemsPlugin {
    fn build(&self, app: &mut bevy_app::App) {
        app.add_plugins((
            CameraFramePlugin,
            BillboardPlugin,
            VItemPlugin,
            MeshItemPlugin,
        ));
    }
}

#[cfg(all(test, feature = "render"))]
mod shader_tests {
    use ranim_render::ShaderRegistry;

    #[cfg(not(target_family = "wasm"))]
    fn validate_wgsl(entry: &str, wgsl: &str) {
        use wgpu::naga::{
            front::wgsl,
            valid::{Capabilities, ValidationFlags, Validator},
        };
        let module = wgsl::parse_str(wgsl).unwrap_or_else(|err| {
            panic!(
                "naga failed to parse `{entry}`:\n{}",
                err.emit_to_string(wgsl)
            )
        });
        Validator::new(ValidationFlags::all(), Capabilities::empty())
            .validate(&module)
            .unwrap_or_else(|err| {
                panic!(
                    "naga failed to validate `{entry}`:\n{}",
                    err.emit_to_string(wgsl)
                )
            });
    }

    #[test]
    fn item_wesl_entries_compile_and_mesh_shading_is_overridable() {
        let mut shaders = ShaderRegistry::with_builtins();
        crate::vitem::render::register_shaders(&mut shaders);
        crate::mesh::render::register_shaders(&mut shaders);

        for (entry, expected_fn) in [
            ("ranim_items::vitem::compute", "fn cs_main"),
            ("ranim_items::vitem::compute", "fn cs_arc_lengths"),
            ("ranim_items::vitem::render", "fn fs_main"),
            ("ranim_items::mesh::depth", "fn fs_depth"),
            ("ranim_items::mesh::color", "fn fs_color"),
        ] {
            let wgsl = shaders
                .compile(entry)
                .unwrap_or_else(|err| panic!("failed to compile `{entry}`:\n{err}"));
            assert!(wgsl.contains(expected_fn), "{entry} missing {expected_fn}");
            #[cfg(not(target_family = "wasm"))]
            validate_wgsl(entry, &wgsl);
        }

        // Depth pass stays decoupled from OIT (@group(0)) and shading.
        let depth_wgsl = shaders.compile("ranim_items::mesh::depth").unwrap();
        assert!(!depth_wgsl.contains("@group(0)"));

        // Overriding `ranim_items::mesh::shading` before `register_shaders` wins over the default.
        let mut custom = ShaderRegistry::with_builtins();
        custom.register(
            "ranim_items::mesh::shading",
            "import super::base::MeshSurface;\nfn shade(surface: MeshSurface) -> vec4<f32> { return surface.base_color; }",
        );
        crate::mesh::render::register_shaders(&mut custom);
        let unlit_wgsl = custom.compile("ranim_items::mesh::color").unwrap();
        assert!(!unlit_wgsl.contains("0.35"));
    }
}

#[cfg(test)]
mod refs_tests {
    use super::*;
    use crate::{
        billboard::{BillboardMode, BillboardScopeExt},
        mesh::Sphere,
        vitem::{VPath, VStyle, geometry::Square},
    };
    use ranim_core::{
        RanimScene,
        animation::{
            build::PlaybackExt,
            eval::Static,
            refs::{Derived, ItemRef, NodeRef},
            scope,
        },
        color::palettes::manim,
        frame::EvaluatedFrame,
        glam::{DAffine3, DVec3, dvec3},
        stack,
        traits::Translation,
    };

    /// Test 1 & 3 (items): NodeRef wrapping mixed VPath + Mesh Stack under multiple
    /// Scoped transforms + VStyle; verifies SampledNodeItemsExt::world_aabb() /
    /// world_center() and BillboardScopeExt::effective_world_transform().
    #[test]
    fn sampled_node_world_aabb_merges_vpath_and_mesh_with_nested_scopes() {
        let group_ref = NodeRef::new();
        let square_ref = ItemRef::<Square>::new();
        let bb_ref = ItemRef::<Square>::new();

        // Square(2.0): local [-1, 1] on X/Y, 0 on Z.
        // Inner shift (+3, 0, 0) + outer shift (0, 2, 0) => world [2..4, 1..3, 0..0].
        // Sphere(radius 1.0): local [-1, 1]^3.
        // Inner shift (-3, 0, 0) + outer shift (0, 2, 0) => world [-4..-2, 1..3, -1..1].
        // Merged world AABB => min(-4, 1, -1), max(4, 3, 1), center(0, 2, 0).
        let red_style = VStyle::default().with_stroke_color(manim::RED_C);

        let mut scene = RanimScene::new();
        scene.play(
            stack![
                Static(Square::new(2.0))
                    .with_duration(2.0)
                    .with_scope(scope::transform(Translation(dvec3(3.0, 0.0, 0.0))))
                    .with_scope(red_style.clone())
                    .tagged(square_ref),
                Static(Sphere::new(1.0))
                    .with_duration(2.0)
                    .with_scope(scope::transform(Translation(dvec3(-3.0, 0.0, 0.0)))),
            ]
            .with_scope(scope::transform(Translation(dvec3(0.0, 2.0, 0.0))))
            .tagged(group_ref),
        );

        // Billboard item: outer world anchor is (5, 6, 7), inner world_transform is reset.
        scene.play(
            Static(Square::new(1.0))
                .with_duration(2.0)
                .tagged(bb_ref)
                .with_scope(BillboardMode::ViewPlane)
                .with_scope(scope::transform(Translation(dvec3(5.0, 6.0, 7.0)))),
        );

        #[derive(Clone, Debug, PartialEq, ranim_macros::Lower)]
        #[lower(leaf)]
        struct Probe {
            min: DVec3,
            max: DVec3,
            center: DVec3,
            has_red_style: bool,
            bb_inner_tf: DAffine3,
            bb_outer_anchor: DVec3,
        }

        scene.play(Derived::from(
            (group_ref, square_ref, bb_ref),
            move |(g, sq, bb)| {
                let [min, max] = g.world_aabb().expect("group has VPath + Mesh");
                let center = g.world_center().expect("center exists");
                let has_red_style = sq.scope::<VStyle>() == Some(&red_style);
                Probe {
                    min,
                    max,
                    center,
                    has_red_style,
                    bb_inner_tf: bb.world_transform(),
                    bb_outer_anchor: bb.effective_world_transform().translation,
                }
            },
        ));

        let sealed = scene.try_seal().unwrap();
        let mut frame = EvaluatedFrame::new();
        sealed.eval_at_sec(1.0, &mut frame);

        // Verify VPath and Mesh were both emitted once (no duplication).
        assert_eq!(frame.column::<VPath>().len(), 2); // group square + billboard square
        assert_eq!(frame.column::<crate::mesh::Mesh>().len(), 1);

        let probe = &frame.column::<Probe>()[0].1;
        assert!(
            probe.min.abs_diff_eq(dvec3(-4.0, 1.0, -1.0), 1e-6),
            "min = {:?}",
            probe.min
        );
        assert!(
            probe.max.abs_diff_eq(dvec3(4.0, 3.0, 1.0), 1e-6),
            "max = {:?}",
            probe.max
        );
        assert!(
            probe.center.abs_diff_eq(dvec3(0.0, 2.0, 0.0), 1e-6),
            "center = {:?}",
            probe.center
        );
        assert!(probe.has_red_style);
        assert_eq!(probe.bb_inner_tf, DAffine3::IDENTITY);
        assert!(
            probe
                .bb_outer_anchor
                .abs_diff_eq(dvec3(5.0, 6.0, 7.0), 1e-9)
        );
    }
}
