//! Render-world data and GPU implementation for vitem items.

mod buffer;
mod pipeline;

use super::FillRule;
use ranim_core::{
    components::{
        rgba::Rgba,
        width::{StrokeWidthUnit, Width},
    },
    glam::{Vec3, Vec4},
};

pub(crate) fn register_shaders(shaders: &mut ranim_render::ShaderRegistry) {
    shaders
        .register(
            "ranim_items::vitem::base",
            include_str!("../../../shaders/vitem/base.wesl"),
        )
        .register(
            "ranim_items::vitem::compute",
            include_str!("../../../shaders/vitem/compute.wesl"),
        )
        .register(
            "ranim_items::vitem::render",
            include_str!("../../../shaders/vitem/render.wesl"),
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

    use super::VItem;

    register_shaders(&mut app.world_mut().resource_mut::<ShaderRegistry>());
    let buffer = buffer::VItemsBuffer::new(app.world().resource::<WgpuContext>());
    app.insert_resource(buffer)
        .add_plugins(ExtractPlugin::<VItem>::default());

    app.add_systems(RenderSchedule::Prepare, pipeline::prepare_vitems)
        .add_systems(
            RenderSchedule::View,
            (
                pipeline::compute.in_set(ViewPhase::Compute),
                pipeline::depth.in_set(ViewPhase::Depth),
                pipeline::color.in_set(ViewPhase::Color),
            ),
        );
}

/// Compute a projection plane normal and zero-area flag from the ordered VPoints of a RenderVItem.
///
/// The primary path uses the 3D equivalent of the shoelace formula on anchor
/// points. If the accumulated area is degenerate (for example, a single
/// curved segment), all VPoints are scanned for a non-collinear triple.
/// A collinear item uses a deterministic plane containing its line, while an
/// item whose points all coincide falls back to the Z axis.
///
/// The returned `bool` is `true` when the points span zero 2D area (fewer than
/// 3 points, all coincident, or all collinear), allowing the renderer to skip
/// closed-path fill and avoid a ~1px ghost line along collapsed shapes.
pub fn vitem_plane_from_points(points: &[Vec4]) -> (Vec3, bool) {
    if points.len() < 3 {
        return (Vec3::Z, true);
    }

    let point3 = |point: &Vec4| point.truncate();
    let origin = point3(&points[0]);

    // VPoints alternate anchors and handles, so triangulating the ordered
    // even-indexed anchors is Newell's method in fan form.
    let mut area_normal = Vec3::ZERO;
    let mut previous = origin;
    let mut scale_squared = 0.0_f32;
    for point in points.iter().step_by(2).skip(1) {
        let current = point3(point);
        let previous_offset = previous - origin;
        let current_offset = current - origin;
        area_normal += previous_offset.cross(current_offset);
        scale_squared = scale_squared
            .max(previous_offset.length_squared())
            .max(current_offset.length_squared());
        previous = current;
    }
    if area_normal.length_squared() > f32::EPSILON * scale_squared * scale_squared {
        return (area_normal.normalize(), false);
    }

    // Two-anchor curves have zero shoelace area, but a control point can
    // still determine their plane. Preserve point order so the sign remains
    // deterministic across animation frames.
    let mut direction: Option<Vec3> = None;
    for point in &points[1..] {
        let candidate = point3(point) - origin;
        let candidate_length_squared = candidate.length_squared();
        if candidate_length_squared <= f32::EPSILON {
            continue;
        }
        if let Some(direction) = direction {
            let normal = direction.cross(candidate);
            if normal.length_squared()
                > f32::EPSILON * direction.length_squared() * candidate_length_squared
            {
                return (normal.normalize(), false);
            }
        } else {
            direction = Some(candidate);
        }
    }

    if let Some(direction) = direction {
        let direction = direction.normalize();
        let reference = if direction.dot(Vec3::Z).abs() < 0.99 {
            Vec3::Z
        } else {
            Vec3::X
        };
        return (
            (reference - direction * direction.dot(reference)).normalize(),
            true,
        );
    }

    (Vec3::Z, true)
}

/// Compute a normal vector from the ordered VPoints of a RenderVItem.
///
/// See [`vitem_plane_from_points`] for details.
pub fn vitem_normal_from_points(points: &[Vec4]) -> Vec3 {
    vitem_plane_from_points(points).0
}

#[derive(bevy_ecs::component::Component, Debug, Clone, PartialEq)]
/// A primitive for rendering a vitem.
pub struct RenderVItem {
    /// The normal vector of the projection target plane in local space.
    /// If `None`, the normal will be derived from the points at render time
    /// and converted to world space along with the item transform.
    pub normal: Option<Vec3>,
    /// Fill rule used to determine the interior of closed subpaths.
    pub fill_rule: FillRule,
    /// The points of the item in local space.
    /// (x, y, z, is_closed)
    pub points: Vec<Vec4>,
    /// Fill rgbas, see [`Rgba`].
    pub fill_rgbas: Vec<Rgba>,
    /// Stroke rgbs, see [`Rgba`].
    pub stroke_rgbas: Vec<Rgba>,
    /// Stroke widths, see [`Width`].
    pub stroke_widths: Vec<Width>,
    /// Unit used to interpret [`Self::stroke_widths`].
    pub stroke_width_unit: StrokeWidthUnit,
}

impl Default for RenderVItem {
    fn default() -> Self {
        Self {
            normal: None,
            fill_rule: FillRule::NonZero,
            points: vec![Vec4::ZERO; 3],
            stroke_widths: vec![Width::default(); 2],
            stroke_width_unit: StrokeWidthUnit::default(),
            stroke_rgbas: vec![Rgba::default(); 2],
            fill_rgbas: vec![Rgba::default(); 2],
        }
    }
}

#[cfg(test)]
mod tests {
    use ranim_core::glam::{Vec3, Vec4};

    use super::{RenderVItem, vitem_normal_from_points, vitem_plane_from_points};
    use crate::vitem::{
        VItem,
        geometry::{Rectangle, Square},
    };

    fn point(point: Vec3) -> Vec4 {
        point.extend(0.0)
    }

    #[test]
    fn inferred_normal_matches_the_polygon_plane() {
        let anchors = [
            Vec3::new(2.0, -1.0, -1.0),
            Vec3::new(2.0, 1.0, -1.0),
            Vec3::new(2.0, 1.0, 1.0),
            Vec3::new(2.0, -1.0, 1.0),
            Vec3::new(2.0, -1.0, -1.0),
        ];
        let mut points = Vec::new();
        for edge in anchors.windows(2) {
            points.push(point(edge[0]));
            points.push(point((edge[0] + edge[1]) * 0.5));
        }
        points.push(point(*anchors.last().unwrap()));

        let normal = vitem_normal_from_points(&points);
        assert!(normal.abs_diff_eq(Vec3::X, 1e-6));
    }

    #[test]
    fn normal_inference_falls_back_for_degenerate_inputs() {
        // A single curved segment has no polygon loop: use its control points.
        let curved = [point(Vec3::ZERO), point(Vec3::Y), point(Vec3::X)];
        assert!(vitem_normal_from_points(&curved).abs_diff_eq(Vec3::NEG_Z, 1e-6));

        // Collinear geometry has no unique plane: use the default normal.
        let collinear = [point(Vec3::ZERO), point(Vec3::X), point(Vec3::X * 2.0)];
        assert_eq!(vitem_normal_from_points(&collinear), Vec3::Z);

        // A vertical line picks a plane that contains the line.
        let vertical = [point(Vec3::ZERO), point(Vec3::Z), point(Vec3::Z * 2.0)];
        let (normal, is_zero_area) = vitem_plane_from_points(&vertical);
        assert!(normal.abs_diff_eq(Vec3::X, 1e-6));
        assert!(normal.dot(Vec3::Z).abs() < 1e-6);
        assert!(is_zero_area);
    }

    #[test]
    fn zero_area_detection_distinguishes_collapsed_and_real_shapes() {
        // Zero-width / zero-height / zero-size rectangles are collinear or coincident.
        let zero_w = RenderVItem::from(VItem::from(Rectangle::new(0.0, 2.0)));
        assert!(vitem_plane_from_points(&zero_w.points).1);

        let zero_h = RenderVItem::from(VItem::from(Rectangle::new(2.0, 0.0)));
        assert!(vitem_plane_from_points(&zero_h.points).1);

        let zero_sq = RenderVItem::from(VItem::from(Square::new(0.0)));
        assert!(vitem_plane_from_points(&zero_sq.points).1);

        // Non-degenerate shapes (including very thin rectangles and curved loops) have area.
        let thin = RenderVItem::from(VItem::from(Rectangle::new(1e-3, 2.0)));
        assert!(!vitem_plane_from_points(&thin.points).1);

        let sq = RenderVItem::from(VItem::from(Square::new(2.0)));
        assert!(!vitem_plane_from_points(&sq.points).1);

        let curved = [point(Vec3::ZERO), point(Vec3::Y), point(Vec3::X)];
        assert!(!vitem_plane_from_points(&curved).1);
    }

    #[test]
    fn vitem_shares_entity_with_render_transform_and_custom_tag_with_component_removal() {
        use crate::vitem::{VItem, geometry::Square};
        use bevy_app::SubApp;
        use bevy_ecs::prelude::*;
        use ranim_core::{
            frame::EvaluatedFrame,
            glam::{DAffine3, DMat4, DVec3},
            lower::{LeafEmitter, Lower, LowerContext, LowerScope, WorldTransform},
            transformed::TransformedExt,
        };
        use ranim_render::{
            RenderTransform,
            extract::{ExtractComponent, ExtractPlugin, FrameEntities},
            schedule::RenderSchedule,
        };

        #[derive(Clone, Copy, Debug, PartialEq)]
        struct CustomTag(u32);

        impl LowerScope for CustomTag {
            fn emit_to(&self, leaf: &mut LeafEmitter<'_>) {
                leaf.insert(*self);
            }
        }

        #[derive(Component, Clone, Copy, Debug, PartialEq)]
        struct RenderTag(u32);

        impl ExtractComponent for CustomTag {
            type Target = RenderTag;

            fn extract(&self) -> Self::Target {
                RenderTag(self.0)
            }
        }

        let mut app = SubApp::new();
        app.init_resource::<EvaluatedFrame>().add_plugins((
            ExtractPlugin::<VItem>::default(),
            ExtractPlugin::<WorldTransform>::default(),
            ExtractPlugin::<CustomTag>::default(),
        ));

        let tf = DAffine3::from_translation(DVec3::new(2.0, -1.0, 0.0));
        {
            let mut frame = app.world_mut().resource_mut::<EvaluatedFrame>();
            let mut ctx = LowerContext::new(&mut frame, 0, 0);
            ctx.with_scope(CustomTag(7), |ctx| {
                Square::new(2.0).transformed(tf).lower(ctx);
            });
        }
        app.world_mut().run_schedule(RenderSchedule::Extract);

        let entity = app
            .world()
            .resource::<FrameEntities>()
            .get(&(0, 0))
            .unwrap();
        assert!(app.world().get::<super::RenderVItem>(entity).is_some());
        assert_eq!(
            app.world().get::<RenderTransform>(entity),
            Some(&RenderTransform(DMat4::from(tf).as_mat4()))
        );
        assert_eq!(app.world().get::<RenderTag>(entity), Some(&RenderTag(7)));

        // Next frame: Square stays at the same FrameItemId (0, 0) without Transformed or CustomTag.
        {
            let mut frame = app.world_mut().resource_mut::<EvaluatedFrame>();
            frame.clear();
            Square::new(2.0).lower(&mut LowerContext::new(&mut frame, 0, 0));
        }
        app.world_mut().run_schedule(RenderSchedule::Extract);

        assert_eq!(
            app.world().resource::<FrameEntities>().get(&(0, 0)),
            Some(entity)
        );
        assert!(app.world().get::<super::RenderVItem>(entity).is_some());
        assert_eq!(app.world().get::<RenderTransform>(entity), None);
        assert_eq!(app.world().get::<RenderTag>(entity), None);
    }
}
