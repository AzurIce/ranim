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
