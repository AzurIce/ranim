//! Render-world data and GPU implementation for mesh items.

mod buffer;
mod pipeline;

use ranim_core::{
    components::rgba::Rgba,
    glam::{Mat4, Vec2, Vec3},
};

pub(crate) fn register_shaders(shaders: &mut ranim_render::ShaderRegistry) {
    shaders
        .register(
            "ranim_items::mesh::base",
            include_str!("../../../shaders/mesh/base.wesl"),
        )
        .register_default(
            "ranim_items::mesh::shading",
            include_str!("../../../shaders/mesh/shading.wesl"),
        )
        .register(
            "ranim_items::mesh::depth",
            include_str!("../../../shaders/mesh/depth.wesl"),
        )
        .register(
            "ranim_items::mesh::color",
            include_str!("../../../shaders/mesh/color.wesl"),
        );
}

pub(super) fn install(app: &mut bevy_app::App) {
    use bevy_ecs::schedule::IntoScheduleConfigs;
    use ranim_render::{
        ShaderRegistry,
        extract::ExtractPlugin,
        schedule::{RenderSchedule, ViewPhase},
        utils::WgpuContext,
    };

    use super::{MeshItem, Sphere, Surface};

    register_shaders(&mut app.world_mut().resource_mut::<ShaderRegistry>());
    let buffer = buffer::MeshItemsBuffer::new(app.world().resource::<WgpuContext>());
    app.insert_resource(buffer).add_plugins((
        ExtractPlugin::<MeshItem>::default(),
        ExtractPlugin::<Sphere>::default(),
        ExtractPlugin::<Surface>::default(),
    ));
    app.add_systems(RenderSchedule::Prepare, pipeline::prepare_mesh_items)
        .add_systems(
            RenderSchedule::View,
            (
                pipeline::depth.in_set(ViewPhase::Depth),
                pipeline::color.in_set(ViewPhase::Color),
            ),
        );
}

/// A primitive for rendering a mesh item.
#[derive(bevy_ecs::component::Component, Debug, Clone, PartialEq)]
pub struct RenderMeshItem {
    /// The vertices of the mesh
    pub points: Vec<Vec3>,
    /// The triangle indices
    pub triangle_indices: Vec<u32>,
    /// The transform matrix
    pub transform: Mat4,
    /// Per-vertex colors
    pub vertex_colors: Vec<Rgba>,
    /// Per-vertex normals for smooth shading.
    /// All-zero (or empty) → shader falls back to flat shading via `dpdx`/`dpdy`.
    pub vertex_normals: Vec<Vec3>,
    /// Per-vertex texture coordinates.
    /// Empty (or shorter than `points`) → padded with `Vec2::ZERO`.
    pub vertex_uvs: Vec<Vec2>,
}

impl Default for RenderMeshItem {
    fn default() -> Self {
        Self {
            points: vec![Vec3::ZERO; 3],
            triangle_indices: vec![0, 1, 2],
            transform: Mat4::IDENTITY,
            vertex_colors: vec![Rgba::default(); 3],
            vertex_normals: vec![Vec3::ZERO; 3],
            vertex_uvs: vec![Vec2::ZERO; 3],
        }
    }
}
