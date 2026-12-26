//! Render-world data and GPU implementation for mesh items.

mod buffer;
mod pipeline;

use ranim_core::{
    components::{PointVec, rgba::Rgba},
    glam::{Vec2, Vec3},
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

    use super::{MStyle, Mesh};

    register_shaders(&mut app.world_mut().resource_mut::<ShaderRegistry>());
    let buffer = buffer::MeshItemsBuffer::new(app.world().resource::<WgpuContext>());
    app.insert_resource(buffer).add_plugins((
        ExtractPlugin::<Mesh>::default(),
        ExtractPlugin::<MStyle>::default(),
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

/// Render-world triangle mesh geometry in local space.
#[derive(bevy_ecs::component::Component, Debug, Clone, PartialEq)]
pub struct RenderMesh {
    /// The vertices of the mesh.
    pub points: Vec<Vec3>,
    /// The triangle indices.
    pub triangle_indices: Vec<u32>,
    /// Per-vertex normals for smooth shading.
    /// All-zero (or empty) -> shader falls back to flat shading via `dpdx`/`dpdy`.
    pub vertex_normals: Vec<Vec3>,
    /// Per-vertex texture coordinates.
    /// Empty (or shorter than `points`) -> padded with `Vec2::ZERO`.
    pub vertex_uvs: Vec<Vec2>,
}

impl Default for RenderMesh {
    fn default() -> Self {
        Self {
            points: vec![Vec3::ZERO; 3],
            triangle_indices: vec![0, 1, 2],
            vertex_normals: vec![Vec3::ZERO; 3],
            vertex_uvs: vec![Vec2::ZERO; 3],
        }
    }
}

/// Render-world mesh styling attributes.
#[derive(bevy_ecs::component::Component, Debug, Clone, PartialEq)]
pub struct RenderMStyle {
    /// Uniform (`len == 1` inline) or per-vertex mesh colors.
    pub colors: PointVec<Rgba>,
    /// When `true`, ignore vertex normals and shade using per-triangle face normals.
    pub flat_shading: bool,
}

impl Default for RenderMStyle {
    fn default() -> Self {
        Self {
            colors: PointVec::uniform(Rgba::default()),
            flat_shading: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        RenderMStyle, RenderMesh,
        buffer::{MESH_FLAG_FLAT_SHADING, MeshMeta},
    };
    use crate::mesh::{MStyle, MStyledExt, Mesh, Sphere};
    use bevy_app::SubApp;
    use ranim_core::{
        color::palettes::manim,
        frame::EvaluatedFrame,
        glam::DVec3,
        lower::{Lower, LowerContext, WorldTransform},
        traits::Rigid,
        transformed::TransformedExt,
    };
    use ranim_render::{
        RenderTransform, SceneOrder,
        extract::{ExtractPlugin, FrameEntities},
        schedule::RenderSchedule,
    };

    #[test]
    fn bare_sphere_extracts_only_render_mesh_and_falls_back_to_default_style() {
        let mut app = SubApp::new();
        app.init_resource::<EvaluatedFrame>().add_plugins((
            ExtractPlugin::<Mesh>::default(),
            ExtractPlugin::<MStyle>::default(),
        ));

        {
            let mut frame = app.world_mut().resource_mut::<EvaluatedFrame>();
            Sphere::new(1.0)
                .with_resolution((4, 4))
                .lower(&mut LowerContext::new(&mut frame, 0, 0));
        }
        app.world_mut().run_schedule(RenderSchedule::Extract);

        let entity = app
            .world()
            .resource::<FrameEntities>()
            .get(&(0, 0))
            .unwrap();
        assert_eq!(app.world().get::<RenderMStyle>(entity), None);

        let world = app.world_mut();
        let items = world
            .query::<(&SceneOrder, &RenderMesh, Option<&RenderMStyle>)>()
            .iter(world)
            .map(|(order, mesh, style)| (*order, mesh.points.len(), style.cloned()))
            .collect::<Vec<_>>();
        assert_eq!(items.len(), 1);
        assert!(items[0].2.is_none());
        let default_style = RenderMStyle::default();
        assert!(!default_style.flat_shading);
        let effective = items[0].2.as_ref().unwrap_or(&default_style);
        assert_eq!(effective.colors.expand_to_len(items[0].1).len(), items[0].1);
    }

    #[test]
    fn extract_component_preserves_flat_shading_and_encodes_mesh_meta_flags() {
        let mut app = SubApp::new();
        app.init_resource::<EvaluatedFrame>().add_plugins((
            ExtractPlugin::<Mesh>::default(),
            ExtractPlugin::<MStyle>::default(),
        ));

        {
            let mut frame = app.world_mut().resource_mut::<EvaluatedFrame>();
            Sphere::unit()
                .with_resolution((4, 4))
                .mstyled()
                .with_flat_shading(true)
                .lower(&mut LowerContext::new(&mut frame, 0, 0));
            Sphere::unit()
                .with_resolution((4, 4))
                .mstyled()
                .with_flat_shading(false)
                .lower(&mut LowerContext::new(&mut frame, 0, 1));
        }
        app.world_mut().run_schedule(RenderSchedule::Extract);

        let e_flat = app
            .world()
            .resource::<FrameEntities>()
            .get(&(0, 0))
            .unwrap();
        let e_smooth = app
            .world()
            .resource::<FrameEntities>()
            .get(&(0, 1))
            .unwrap();

        let flat_style = app.world().get::<RenderMStyle>(e_flat).unwrap();
        let smooth_style = app.world().get::<RenderMStyle>(e_smooth).unwrap();
        assert!(flat_style.flat_shading);
        assert!(!smooth_style.flat_shading);
        assert_eq!(
            MeshMeta::flags_for(flat_style.flat_shading),
            MESH_FLAG_FLAT_SHADING
        );
        assert_eq!(MeshMeta::flags_for(smooth_style.flat_shading), 0);
        assert_eq!(std::mem::size_of::<MeshMeta>(), 8);
    }

    #[test]
    fn transformed_mstyled_and_mstyled_transformed_extract_identical_components() {
        let rigid = Rigid::from_translation(DVec3::new(2.0, -1.0, 0.5));
        let style = MStyle::new().with_color(manim::TEAL_C);

        let mut app = SubApp::new();
        app.init_resource::<EvaluatedFrame>().add_plugins((
            ExtractPlugin::<Mesh>::default(),
            ExtractPlugin::<MStyle>::default(),
            ExtractPlugin::<WorldTransform>::default(),
        ));

        {
            let mut frame = app.world_mut().resource_mut::<EvaluatedFrame>();
            Sphere::new(1.0)
                .with_resolution((4, 4))
                .with_mstyle(style.clone())
                .transformed(rigid)
                .lower(&mut LowerContext::new(&mut frame, 0, 0));
            Sphere::new(1.0)
                .with_resolution((4, 4))
                .transformed(rigid)
                .with_mstyle(style)
                .lower(&mut LowerContext::new(&mut frame, 0, 1));
        }
        app.world_mut().run_schedule(RenderSchedule::Extract);

        let e0 = app
            .world()
            .resource::<FrameEntities>()
            .get(&(0, 0))
            .unwrap();
        let e1 = app
            .world()
            .resource::<FrameEntities>()
            .get(&(0, 1))
            .unwrap();

        assert_eq!(
            app.world().get::<RenderMesh>(e0),
            app.world().get::<RenderMesh>(e1)
        );
        assert_eq!(
            app.world().get::<RenderMStyle>(e0),
            app.world().get::<RenderMStyle>(e1)
        );
        assert_eq!(
            app.world().get::<RenderTransform>(e0),
            app.world().get::<RenderTransform>(e1)
        );

        // Next frame: drop MStyle from (0, 0) -> RenderMStyle is removed cleanly.
        {
            let mut frame = app.world_mut().resource_mut::<EvaluatedFrame>();
            frame.clear();
            Sphere::new(1.0)
                .with_resolution((4, 4))
                .lower(&mut LowerContext::new(&mut frame, 0, 0));
        }
        app.world_mut().run_schedule(RenderSchedule::Extract);
        assert!(app.world().get::<RenderMesh>(e0).is_some());
        assert_eq!(app.world().get::<RenderMStyle>(e0), None);
        assert_eq!(app.world().get::<RenderTransform>(e0), None);
    }
}
