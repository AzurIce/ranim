//! Render-world data and GPU implementation for vector items.

mod buffer;
mod pipeline;

use super::{DEFAULT_STROKE_WIDTH, FillRule, StrokeDash};
use ranim_core::{
    components::{
        PointVec,
        rgba::Rgba,
        width::{StrokeWidthUnit, Width},
    },
    glam::{Vec2, Vec3, Vec4},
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

    use super::{VPath, VStyle};

    register_shaders(&mut app.world_mut().resource_mut::<ShaderRegistry>());
    let buffer = buffer::VItemsBuffer::new(app.world().resource::<WgpuContext>());
    app.insert_resource(buffer).add_plugins((
        ExtractPlugin::<VPath>::default(),
        ExtractPlugin::<VStyle>::default(),
    ));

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

/// Compute a projection plane normal and zero-area flag from the ordered VPoints of a [`RenderVPath`].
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

/// Compute a normal vector from the ordered VPoints of a [`RenderVPath`].
///
/// See [`vitem_plane_from_points`] for details.
pub fn vitem_normal_from_points(points: &[Vec4]) -> Vec3 {
    vitem_plane_from_points(points).0
}

/// Exact arc length of a 2D quadratic Bezier curve `(a, b, c)` over `[0, t]`.
///
/// Mirrors the hybrid Gauss-Legendre + closed-form integral used by the GPU
/// `vitem` compute and render shaders (`quad_bezier_arc_len_2d` in `base.wesl`).
pub fn quad_bezier_arc_len_2d(a: Vec2, b: Vec2, c: Vec2, t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    if t <= 0.0 {
        return 0.0;
    }
    let v0 = b - a;
    let v1 = a - 2.0 * b + c;
    let aa = v1.length_squared();
    let cc = v0.length_squared();
    if aa <= 1e-12 && cc <= 1e-12 {
        return 0.0;
    }
    if aa * t * t <= 0.01 * cc {
        let u0 = 0.046_910_077 * t;
        let u1 = 0.230_765_35 * t;
        let u2 = 0.5 * t;
        let u3 = 0.769_234_65 * t;
        let u4 = 0.953_089_9 * t;
        let sum = 0.118_463_44 * ((v0 + v1 * u0).length() + (v0 + v1 * u4).length())
            + 0.239_314_33 * ((v0 + v1 * u1).length() + (v0 + v1 * u3).length())
            + 0.284_444_45 * (v0 + v1 * u2).length();
        return 2.0 * t * sum;
    }
    let sqrt_a = aa.sqrt();
    let bb = v0.dot(v1);
    let w0 = bb / sqrt_a;
    let wt = (aa * t + bb) / sqrt_a;
    let s0 = cc.sqrt();
    let st = (v0 + v1 * t).length();
    let cr = (v0.x * v1.y - v0.y * v1.x).abs();
    let sqrt_k = cr / sqrt_a;
    let k = sqrt_k * sqrt_k;
    let log_term = if sqrt_k > 1e-6 * sqrt_a {
        k * ((wt / sqrt_k).asinh() - (w0 / sqrt_k).asinh())
    } else {
        0.0
    };
    ((wt * st - w0 * s0 + log_term) / sqrt_a).max(0.0)
}

/// Render-world vector path geometry in local space.
#[derive(bevy_ecs::component::Component, Debug, Clone, PartialEq)]
pub struct RenderVPath {
    /// The points of the path in local space: `(x, y, z, is_closed)`.
    pub points: Vec<Vec4>,
}

impl Default for RenderVPath {
    fn default() -> Self {
        Self {
            points: vec![Vec4::ZERO; 3],
        }
    }
}

/// Render-world vector styling attributes.
#[derive(bevy_ecs::component::Component, Debug, Clone, PartialEq)]
pub struct RenderVStyle {
    /// The normal vector of the projection target plane in local space.
    /// If `None`, the normal will be derived from the points at render time
    /// and converted to world space along with the item transform.
    pub normal: Option<Vec3>,
    /// Fill rule used to determine the interior of closed subpaths.
    pub fill_rule: FillRule,
    /// Unit used to interpret [`Self::stroke_widths`] and [`Self::stroke_dash`].
    pub stroke_width_unit: StrokeWidthUnit,
    /// Optional repeating dash pattern applied to strokes.
    pub stroke_dash: Option<StrokeDash>,
    /// Stroke widths, see [`Width`].
    pub stroke_widths: PointVec<Width>,
    /// Stroke rgbas, see [`Rgba`].
    pub stroke_rgbas: PointVec<Rgba>,
    /// Fill rgbas, see [`Rgba`].
    pub fill_rgbas: PointVec<Rgba>,
}

impl Default for RenderVStyle {
    fn default() -> Self {
        Self {
            normal: None,
            fill_rule: FillRule::NonZero,
            stroke_width_unit: StrokeWidthUnit::World,
            stroke_dash: None,
            stroke_widths: PointVec::uniform(Width(DEFAULT_STROKE_WIDTH)),
            stroke_rgbas: PointVec::uniform(Rgba(Vec4::ONE)),
            fill_rgbas: PointVec::uniform(Rgba(Vec4::ZERO)),
        }
    }
}

#[cfg(test)]
mod tests {
    use ranim_core::glam::{Vec2, Vec3, Vec4};

    use super::{
        RenderVPath, RenderVStyle, quad_bezier_arc_len_2d, vitem_normal_from_points,
        vitem_plane_from_points,
    };
    use crate::vitem::{
        VPath, VStyle,
        geometry::{Circle, Rectangle, Square},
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
        let zero_w = RenderVPath::from(VPath::from(Rectangle::new(0.0, 2.0)));
        assert!(vitem_plane_from_points(&zero_w.points).1);

        let zero_h = RenderVPath::from(VPath::from(Rectangle::new(2.0, 0.0)));
        assert!(vitem_plane_from_points(&zero_h.points).1);

        let zero_sq = RenderVPath::from(VPath::from(Square::new(0.0)));
        assert!(vitem_plane_from_points(&zero_sq.points).1);

        // Non-degenerate shapes (including very thin rectangles and curved loops) have area.
        let thin = RenderVPath::from(VPath::from(Rectangle::new(1e-3, 2.0)));
        assert!(!vitem_plane_from_points(&thin.points).1);

        let sq = RenderVPath::from(VPath::from(Square::new(2.0)));
        assert!(!vitem_plane_from_points(&sq.points).1);

        let curved = [point(Vec3::ZERO), point(Vec3::Y), point(Vec3::X)];
        assert!(!vitem_plane_from_points(&curved).1);
    }

    #[test]
    fn vpath_shares_entity_with_vstyle_render_transform_and_custom_tag_with_removal() {
        use crate::vitem::VStyledExt;
        use bevy_app::SubApp;
        use bevy_ecs::prelude::*;
        use ranim_core::{
            color::palettes::manim,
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
            ExtractPlugin::<VPath>::default(),
            ExtractPlugin::<VStyle>::default(),
            ExtractPlugin::<WorldTransform>::default(),
            ExtractPlugin::<CustomTag>::default(),
        ));

        let tf = DAffine3::from_translation(DVec3::new(2.0, -1.0, 0.0));
        let style = VStyle::new()
            .with_fill_color(manim::BLUE_C)
            .with_stroke_width(0.05);
        {
            let mut frame = app.world_mut().resource_mut::<EvaluatedFrame>();
            let mut ctx = LowerContext::new(&mut frame, 0, 0);
            ctx.with_scope(CustomTag(7), |ctx| {
                Square::new(2.0)
                    .with_vstyle(style.clone())
                    .transformed(tf)
                    .lower(ctx);
            });
        }
        app.world_mut().run_schedule(RenderSchedule::Extract);

        let entity = app
            .world()
            .resource::<FrameEntities>()
            .get(&(0, 0))
            .unwrap();
        assert!(app.world().get::<RenderVPath>(entity).is_some());
        assert_eq!(
            app.world().get::<RenderVStyle>(entity),
            Some(&RenderVStyle::from(&style))
        );
        assert_eq!(
            app.world().get::<RenderTransform>(entity),
            Some(&RenderTransform(DMat4::from(tf).as_mat4()))
        );
        assert_eq!(app.world().get::<RenderTag>(entity), Some(&RenderTag(7)));

        // Next frame: bare Square stays at the same FrameItemId (0, 0) without VStyle, Transformed, or CustomTag.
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
        assert!(app.world().get::<RenderVPath>(entity).is_some());
        assert_eq!(app.world().get::<RenderVStyle>(entity), None);
        assert_eq!(app.world().get::<RenderTransform>(entity), None);
        assert_eq!(app.world().get::<RenderTag>(entity), None);
    }

    #[test]
    fn transformed_vstyled_and_vstyled_transformed_extract_identical_render_components() {
        use crate::vitem::VStyledExt;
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
            RenderTransform,
            extract::{ExtractPlugin, FrameEntities},
            schedule::RenderSchedule,
        };

        let rigid = Rigid::from_translation(DVec3::new(1.0, 2.0, -3.0));
        let style = VStyle::new()
            .with_fill_color(manim::RED_C)
            .with_stroke_width_px(3.0);

        let mut app = SubApp::new();
        app.init_resource::<EvaluatedFrame>().add_plugins((
            ExtractPlugin::<VPath>::default(),
            ExtractPlugin::<VStyle>::default(),
            ExtractPlugin::<WorldTransform>::default(),
        ));

        {
            let mut frame = app.world_mut().resource_mut::<EvaluatedFrame>();
            Circle::new(1.5)
                .with_vstyle(style.clone())
                .transformed(rigid)
                .lower(&mut LowerContext::new(&mut frame, 0, 0));
            Circle::new(1.5)
                .transformed(rigid)
                .with_vstyle(style)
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
            app.world().get::<RenderVPath>(e0),
            app.world().get::<RenderVPath>(e1)
        );
        assert_eq!(
            app.world().get::<RenderVStyle>(e0),
            app.world().get::<RenderVStyle>(e1)
        );
        assert_eq!(
            app.world().get::<RenderTransform>(e0),
            app.world().get::<RenderTransform>(e1)
        );
    }

    #[test]
    fn bare_primitives_extract_only_render_vpath_and_fall_back_to_default_style() {
        use bevy_app::SubApp;
        use ranim_core::{
            frame::EvaluatedFrame,
            lower::{Lower, LowerContext},
        };
        use ranim_render::{
            SceneOrder,
            extract::{ExtractPlugin, FrameEntities},
            schedule::RenderSchedule,
        };

        let mut app = SubApp::new();
        app.init_resource::<EvaluatedFrame>().add_plugins((
            ExtractPlugin::<VPath>::default(),
            ExtractPlugin::<VStyle>::default(),
        ));

        {
            let mut frame = app.world_mut().resource_mut::<EvaluatedFrame>();
            Circle::new(1.0).lower(&mut LowerContext::new(&mut frame, 0, 0));
            Square::new(2.0).lower(&mut LowerContext::new(&mut frame, 0, 1));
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
        assert_eq!(app.world().get::<RenderVStyle>(e0), None);
        assert_eq!(app.world().get::<RenderVStyle>(e1), None);

        let world = app.world_mut();
        let mut items = world
            .query::<(&SceneOrder, &RenderVPath, Option<&RenderVStyle>)>()
            .iter(world)
            .map(|(order, path, style)| (*order, path.points.len(), style.cloned()))
            .collect::<Vec<_>>();
        items.sort_by_key(|(order, _, _)| *order);
        assert_eq!(items.len(), 2);
        let default_style = RenderVStyle::default();
        for (_, point_count, style) in items {
            assert!(style.is_none());
            let effective = style.as_ref().unwrap_or(&default_style);
            let attr_count = point_count.div_ceil(2);
            assert_eq!(
                effective.stroke_widths.expand_to_len(attr_count).len(),
                attr_count
            );
            assert_eq!(
                effective.stroke_rgbas.expand_to_len(attr_count).len(),
                attr_count
            );
            assert_eq!(
                effective.fill_rgbas.expand_to_len(attr_count).len(),
                attr_count
            );
        }
    }

    #[test]
    fn quad_bezier_arc_len_matches_analytic_and_handles_degenerates() {
        // 1. Straight line (midpoint handle and skewed collinear handle).
        let a = Vec2::new(1.0, 2.0);
        let c = Vec2::new(4.0, 6.0); // length 5.0
        let mid = (a + c) * 0.5;
        assert_eq!(quad_bezier_arc_len_2d(a, mid, c, 0.0), 0.0);
        assert!((quad_bezier_arc_len_2d(a, mid, c, 0.25) - 1.25).abs() < 1e-5);
        assert!((quad_bezier_arc_len_2d(a, mid, c, 1.0) - 5.0).abs() < 1e-5);
        let skewed = a.lerp(c, 0.25);
        assert!((quad_bezier_arc_len_2d(a, skewed, c, 1.0) - 5.0).abs() < 1e-4);

        // 2. High-curvature parabola B(t) = (t, 4t(1-t)): exact length = sqrt(17)/2 + asinh(4)/8.
        let pa = Vec2::new(0.0, 0.0);
        let pb = Vec2::new(0.5, 2.0);
        let pc = Vec2::new(1.0, 0.0);
        let exact_full = 17.0_f32.sqrt() * 0.5 + 4.0_f32.asinh() * 0.125;
        assert!((quad_bezier_arc_len_2d(pa, pb, pc, 1.0) - exact_full).abs() < 1e-5);
        assert!((quad_bezier_arc_len_2d(pa, pb, pc, 0.5) - exact_full * 0.5).abs() < 1e-5);

        // Compare partial t against high-resolution numerical integration (covers both
        // Gauss-Legendre small-t branch and analytical general branch).
        let ref_integrate = |t_end: f32| -> f32 {
            let steps = 4096;
            let dt = t_end / steps as f32;
            let v0 = pb - pa;
            let v1 = pa - 2.0 * pb + pc;
            (0..steps)
                .map(|i| {
                    let u = (i as f32 + 0.5) * dt;
                    2.0 * (v0 + v1 * u).length() * dt
                })
                .sum()
        };
        for t in [1e-4_f32, 0.05, 0.3, 0.75] {
            let got = quad_bezier_arc_len_2d(pa, pb, pc, t);
            let expected = ref_integrate(t);
            assert!(
                (got - expected).abs() < 1e-4 * expected.max(1e-3),
                "t={t}: got {got}, expected {expected}"
            );
        }

        // 3. 180-degree hairpin cusp A=(0,0), B=(1,0), C=(0,0) -> total length 1.0, half 0.5.
        let h0 = Vec2::ZERO;
        let h1 = Vec2::X;
        assert!((quad_bezier_arc_len_2d(h0, h1, h0, 0.5) - 0.5).abs() < 1e-5);
        assert!((quad_bezier_arc_len_2d(h0, h1, h0, 1.0) - 1.0).abs() < 1e-5);

        // 4. Degenerate zero-length and half-degenerate segments produce finite exact lengths.
        assert_eq!(quad_bezier_arc_len_2d(a, a, a, 1.0), 0.0);
        let half_deg = quad_bezier_arc_len_2d(a, a, c, 0.5);
        assert!((half_deg - 0.25 * 5.0).abs() < 1e-5);
        assert!((quad_bezier_arc_len_2d(a, a, c, 1.0) - 5.0).abs() < 1e-5);
    }
}
