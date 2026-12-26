#![recursion_limit = "256"]
#![allow(dead_code)]
#![allow(unused_imports)]
#![allow(rustdoc::private_intra_doc_links)]

//! Interactive documentation for all ranim examples.
//!
//! Scenes marked with [`wasm_demo_doc`](ranim::prelude::wasm_demo_doc)
//! embed a live preview into their rustdoc page. Run `just doc-examples`
//! to build this crate's docs together with each example's WASM binary.
//! Each module shares its scene and project assembly with its native and
//! WebAssembly entry points.
#[path = "aabb/scenes.rs"]
pub mod aabb;
#[path = "animating_pi/scenes.rs"]
pub mod animating_pi;
#[path = "arc/scenes.rs"]
pub mod arc;
#[path = "arc_between_points/scenes.rs"]
pub mod arc_between_points;
#[path = "audio_demo/scenes.rs"]
pub mod audio_demo;
#[path = "basic/scenes.rs"]
pub mod basic;
#[path = "bubble_sort/scenes.rs"]
pub mod bubble_sort;
#[path = "cloth_wrap/scenes.rs"]
pub mod cloth_wrap;
#[path = "composable_choreography/scenes.rs"]
pub mod composable_choreography;
#[path = "dashed_stroke/scenes.rs"]
pub mod dashed_stroke;
#[path = "ellipse/scenes.rs"]
pub mod ellipse;
#[path = "extract_vitem_visualize/scenes.rs"]
pub mod extract_vitem_visualize;
#[path = "frosted_wire_glass/scenes.rs"]
pub mod frosted_wire_glass;
#[path = "gltf_showcase/scenes.rs"]
pub mod gltf_showcase;
#[path = "hanoi/scenes.rs"]
pub mod hanoi;
#[path = "hello_ranim/scenes.rs"]
pub mod hello_ranim;
#[path = "iterative_spring/scenes.rs"]
pub mod iterative_spring;
#[path = "mesh_morph/scenes.rs"]
pub mod mesh_morph;
#[path = "midi_visualizer/scenes.rs"]
pub mod midi_visualizer;
#[path = "nbody/scenes.rs"]
pub mod nbody;
#[path = "output_formats/scenes.rs"]
pub mod output_formats;
#[path = "palettes/scenes.rs"]
pub mod palettes;
#[path = "perlin_terrain/scenes.rs"]
pub mod perlin_terrain;
#[path = "perspective_blend/scenes.rs"]
pub mod perspective_blend;
#[path = "ranim_logo/scenes.rs"]
pub mod ranim_logo;
#[path = "regular_polygon/scenes.rs"]
pub mod regular_polygon;
#[path = "selective_sort/scenes.rs"]
pub mod selective_sort;
#[path = "solar_system/scenes.rs"]
pub mod solar_system;
#[path = "tetrahedron_spheres/scenes.rs"]
pub mod tetrahedron_spheres;
#[path = "text_item/scenes.rs"]
pub mod text_item;
#[path = "typst_timer/scenes.rs"]
pub mod typst_timer;
#[path = "z_fighting/scenes.rs"]
pub mod z_fighting;

/// Focused interactive demonstrations referenced by the Ranim Book and API docs.
pub mod doc {
    #[path = "anim/scenes.rs"]
    pub mod anim;
    #[path = "eval/scenes.rs"]
    pub mod eval;
    #[path = "transformed/scenes.rs"]
    pub mod transformed;
}
