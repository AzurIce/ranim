//! Quadratic Bezier Concatenated Vector Items
//!
//! Vector items are split into pure path geometry ([`VPath`]) and composable
//! styling ([`VStyle`] / [`VStyled<T>`]), with [`VItem`] provided as a type
//! alias for `VStyled<VPath>`.
//!
//! When *ranim* renders a vector path, it assumes that all points lie on a
//! projection plane (either explicitly provided via [`VStyle::normal`] or
//! inferred from the points).

/// Geometry items
pub mod geometry;
/// Render-world components and GPU implementation.
#[cfg(feature = "render")]
pub mod render;
/// Svg item
pub mod svg;
/// Simple text items
#[cfg(feature = "typst")]
#[cfg_attr(docsrs, doc(cfg(feature = "typst")))]
pub mod text;
/// Typst items
#[cfg(feature = "typst")]
#[cfg_attr(docsrs, doc(cfg(feature = "typst")))]
pub mod typst;
mod vpath;
mod vstyle;

pub use ranim_core::components::width::StrokeWidthUnit;
pub use svg::SvgItem;
#[cfg(feature = "typst")]
#[cfg_attr(docsrs, doc(cfg(feature = "typst")))]
pub use text::{TextFont, TextItem};
#[cfg(feature = "typst")]
#[cfg_attr(docsrs, doc(cfg(feature = "typst")))]
pub use typst::TypstItem;
pub use vpath::VPath;
pub use vstyle::{
    DEFAULT_STROKE_WIDTH, DashCap, FillRule, StrokeDash, VItem, VStyle, VStyled, VStyledExt,
};

/// Installs vector-item extraction, GPU preparation, and rendering.
///
/// Registers [`VPath`] and [`VStyle`] extraction plugins, merged GPU buffer
/// preparation, and compute/depth/color render passes.
#[cfg(feature = "render")]
pub struct VItemPlugin;

#[cfg(feature = "render")]
impl bevy_app::Plugin for VItemPlugin {
    fn build(&self, app: &mut bevy_app::App) {
        render::install(app);
    }
}

#[cfg(test)]
mod tests {
    use ranim_core::{
        color::{AlphaColor, palettes::manim},
        components::{PointVec, rgba::Rgba},
        frame::EvaluatedFrame,
        glam::{DAffine3, DVec3, Vec4, dvec3},
        lower::{Lower, LowerContext, WorldTransform},
        traits::{
            Alignable, Empty, FillColor, Interpolatable, Opacity, Partial, Rigid, RotateTransform,
            ScaleTransformStrokeExt, StrokeWidth,
        },
        transformed::TransformedExt,
        utils::bezier::PathBuilder,
    };

    use super::{
        DEFAULT_STROKE_WIDTH, DashCap, FillRule, StrokeDash, StrokeWidthUnit, VItem, VPath, VStyle,
        VStyled, VStyledExt,
        geometry::{Circle, Square},
    };

    #[test]
    fn fill_rule_defaults_to_non_zero() {
        assert_eq!(FillRule::default(), FillRule::NonZero);
        let sq = VItem::from(Square::new(2.0));
        assert_eq!(sq.style.fill_rule, FillRule::NonZero);
        assert_eq!(VItem::empty().style.fill_rule, FillRule::NonZero);
        let eo = sq.clone().with_fill_rule(FillRule::EvenOdd);
        assert_eq!(eo.style.fill_rule, FillRule::EvenOdd);
    }

    #[test]
    fn generated_vitems_derive_their_interpolated_plane() {
        let source = VItem::from(Square::new(4.0));
        assert!(source.style.normal.is_none());
        assert!(VItem::empty().style.normal.is_none());

        let mut target = source.clone();
        target.rotate_on_y(std::f64::consts::PI / 6.0);
        target.rotate_on_x(std::f64::consts::PI / 6.0);

        let interpolated = source.lerp(&target, 0.4);
        assert!(interpolated.style.normal.is_none());

        let points = interpolated.vpoints();
        let origin = points[0];
        let normal = (points[1] - origin).cross(points[3] - origin).normalize();
        for point in points.iter() {
            let distance = (*point - origin).dot(normal).abs();
            assert!(distance < 1e-5, "point is {distance} away from its plane");
        }
    }

    #[test]
    fn get_partial_closed_preserves_open_and_hollow_paths() {
        // 1. Open cubic curve must stay open during partial creation.
        let mut pb = PathBuilder::new();
        pb.move_to(dvec3(0.0, 0.0, 0.0)).cubic_to(
            dvec3(0.5, 1.5, 0.0),
            dvec3(1.5, 1.5, 0.0),
            dvec3(2.0, 0.0, 0.0),
        );
        let open_curve = VItem::from_vpoints(pb.vpoints().to_vec());
        let open_partial = open_curve.get_partial(0.0..0.5);
        let open_partial_closed = open_curve.get_partial_closed(0.0..0.5);
        assert_eq!(open_partial_closed, open_partial);
        assert!(
            open_partial_closed
                .vpoints()
                .get_closepath_flags()
                .iter()
                .all(|&c| !c)
        );

        // 2. Closed hollow shape (no fill) must not add a stroked closing chord.
        let hollow_square = VItem::from(Square::new(2.0));
        assert_eq!(
            hollow_square.get_partial_closed(0.0..0.5),
            hollow_square.get_partial(0.0..0.5)
        );

        // 3. Closed filled shape closes its partial subpath so fill remains visible.
        let mut filled_square = VItem::from(Square::new(2.0));
        filled_square.set_fill_color(AlphaColor::from_rgba8(16, 185, 129, 255));
        let filled_partial = filled_square.get_partial_closed(0.0..0.5);
        assert!(
            filled_partial
                .vpoints()
                .get_closepath_flags()
                .iter()
                .all(|&c| c)
        );
        assert_eq!(
            filled_partial.vpoints().first(),
            filled_partial.vpoints().last()
        );
    }

    #[test]
    fn stroke_width_unit_propagates_and_scale_with_stroke_respects_pixels() {
        let mut world_sq = VItem::from(Square::new(2.0));
        assert_eq!(world_sq.stroke_width_unit(), StrokeWidthUnit::World);
        let orig_world_w = world_sq.stroke_width();
        world_sq.scale_with_stroke(DVec3::splat(3.0));
        assert!((world_sq.stroke_width() - orig_world_w * 3.0).abs() < 1e-6);

        let mut px_sq = VItem::from(Square::new(2.0)).with_stroke_width_px(4.0);
        assert_eq!(px_sq.stroke_width_unit(), StrokeWidthUnit::Pixels);
        assert_eq!(px_sq.stroke_width(), 4.0);
        assert_eq!(
            px_sq.get_partial(0.0..0.5).stroke_width_unit(),
            StrokeWidthUnit::Pixels
        );
        px_sq.scale_with_stroke(DVec3::splat(3.0));
        assert_eq!(px_sq.stroke_width(), 4.0);

        #[cfg(feature = "render")]
        {
            let render_style = super::render::RenderVStyle::from(&px_sq.style);
            assert_eq!(render_style.stroke_width_unit, StrokeWidthUnit::Pixels);
        }
    }

    #[test]
    fn bare_primitives_lower_only_vpath_without_vstyle() {
        let mut frame = EvaluatedFrame::new();
        let mut ctx = LowerContext::new(&mut frame, 0, 0);
        Circle::new(1.0).lower(&mut ctx);
        ctx.set_root(0, 1);
        Square::new(2.0).lower(&mut ctx);

        assert_eq!(frame.column::<VPath>().len(), 2);
        assert!(frame.column::<VStyle>().is_empty());
        assert_eq!(frame.column::<VPath>()[0].1, VPath::from(Circle::new(1.0)));
        assert_eq!(frame.column::<VPath>()[1].1, VPath::from(Square::new(2.0)));
    }

    #[test]
    fn vstyled_primitive_emits_paired_vpath_and_vstyle_and_supports_morph() {
        let mut a = VStyled::new(Circle::new(1.0))
            .with_fill_color(manim::BLUE_C)
            .with_stroke_color(manim::WHITE)
            .with_stroke_width_px(3.0)
            .with_fill_rule(FillRule::EvenOdd);
        a.set_opacity(0.5);

        let mut b = Circle::new(3.0)
            .vstyled()
            .with_fill_color(manim::RED_C)
            .with_stroke_width_px(7.0);

        assert!(a.is_aligned(&b));
        a.align_with(&mut b);
        let mid = a.lerp(&b, 0.5);
        assert!((mid.inner.radius - 2.0).abs() < 1e-12);
        assert_eq!(mid.stroke_width_unit(), StrokeWidthUnit::Pixels);
        assert!((mid.stroke_width() - 5.0).abs() < 1e-6);

        let mut frame = EvaluatedFrame::new();
        a.clone().lower(&mut LowerContext::new(&mut frame, 2, 5));
        let paths = frame.column::<VPath>();
        let styles = frame.column::<VStyle>();
        assert_eq!(paths.len(), 1);
        assert_eq!(styles.len(), 1);
        assert_eq!(paths[0].0, (2, 5));
        assert_eq!(styles[0].0, (2, 5));
        assert_eq!(styles[0].1, a.style);
    }

    #[test]
    fn container_vstyle_propagates_and_inner_overrides_outer_restoring_siblings() {
        let outer_style = VStyle::new()
            .with_fill_color(manim::BLUE_C)
            .with_stroke_width(0.08);
        let inner_style = VStyle::new()
            .with_stroke_color(manim::RED_C)
            .with_stroke_width(0.04);

        // 1. Container propagates outer style to both leaves.
        let mut frame = EvaluatedFrame::new();
        vec![VPath::from(Circle::new(1.0)), VPath::from(Square::new(2.0))]
            .with_vstyle(outer_style.clone())
            .lower(&mut LowerContext::new(&mut frame, 0, 0));

        assert_eq!(frame.column::<VPath>().len(), 2);
        assert_eq!(frame.column::<VStyle>().len(), 2);
        assert_eq!(frame.column::<VStyle>()[0].0, frame.column::<VPath>()[0].0);
        assert_eq!(frame.column::<VStyle>()[1].0, frame.column::<VPath>()[1].0);
        assert_eq!(frame.column::<VStyle>()[0].1, outer_style);
        assert_eq!(frame.column::<VStyle>()[1].1, outer_style);

        // 2. Inner VStyled replaces outer VStyle wholly (Option A) and restores outer for siblings.
        let mut frame = EvaluatedFrame::new();
        (
            Circle::new(1.0).with_vstyle(inner_style.clone()),
            Square::new(2.0),
        )
            .with_vstyle(outer_style.clone())
            .lower(&mut LowerContext::new(&mut frame, 1, 0));

        let paths = frame.column::<VPath>();
        let styles = frame.column::<VStyle>();
        assert_eq!(paths.len(), 2);
        assert_eq!(styles.len(), 2);
        assert_eq!(styles[0].0, paths[0].0);
        assert_eq!(styles[0].1, inner_style);
        assert_eq!(styles[1].0, paths[1].0);
        assert_eq!(styles[1].1, outer_style);
    }

    #[test]
    fn transformed_and_vstyled_nesting_order_is_equivalent() {
        let rigid = Rigid::from_translation(dvec3(1.5, -2.0, 0.5));
        let style = VStyle::new()
            .with_fill_color(manim::GREEN_C)
            .with_stroke_width(0.05);

        let mut frame_a = EvaluatedFrame::new();
        Circle::new(1.0)
            .with_vstyle(style.clone())
            .transformed(rigid)
            .lower(&mut LowerContext::new(&mut frame_a, 0, 0));

        let mut frame_b = EvaluatedFrame::new();
        Circle::new(1.0)
            .transformed(rigid)
            .with_vstyle(style)
            .lower(&mut LowerContext::new(&mut frame_b, 0, 0));

        assert_eq!(frame_a.column::<VPath>(), frame_b.column::<VPath>());
        assert_eq!(frame_a.column::<VStyle>(), frame_b.column::<VStyle>());
        assert_eq!(
            frame_a.column::<WorldTransform>(),
            frame_b.column::<WorldTransform>()
        );
        assert_eq!(
            frame_a.column::<WorldTransform>()[0].1.0,
            DAffine3::from(rigid)
        );
    }

    #[test]
    fn vitem_uniform_lerp_and_per_point_alignment_work_cleanly() {
        let mut a = VItem::from(Square::new(2.0))
            .with_stroke_width(DEFAULT_STROKE_WIDTH)
            .with_fill_color(manim::BLUE_C);
        let mut b = VItem::from(Circle::new(1.5))
            .with_stroke_width(0.08)
            .with_fill_color(manim::RED_C);

        // Uniform styles stay inline without heap allocation across align + lerp.
        a.align_with(&mut b);
        assert!(a.is_aligned(&b));
        assert!(a.style.fill_rgbas.is_uniform());
        assert!(!a.style.fill_rgbas.0.spilled());
        assert!(a.style.stroke_widths.is_uniform());
        assert!(!a.style.stroke_widths.0.spilled());
        let mid = a.lerp(&b, 0.5);
        assert!(mid.style.fill_rgbas.is_uniform());
        assert!(!mid.style.fill_rgbas.0.spilled());
        assert!((mid.stroke_width() - 0.05).abs() < 1e-6);

        // Per-point gradient aligns cleanly with uniform style.
        let mut grad = VItem::from(Square::new(2.0));
        grad.style.stroke_rgbas = PointVec::from(vec![
            Rgba(Vec4::new(1.0, 0.0, 0.0, 1.0)),
            Rgba(Vec4::new(0.0, 1.0, 0.0, 1.0)),
            Rgba(Vec4::new(0.0, 0.0, 1.0, 1.0)),
        ]);
        let mut uniform = VItem::from(Circle::new(1.0));
        assert!(!grad.is_aligned(&uniform));
        grad.align_with(&mut uniform);
        assert!(grad.is_aligned(&uniform));
        let blended = grad.lerp(&uniform, 0.5);
        assert_eq!(blended.style.stroke_rgbas.expand_to_len(3).len(), 3);
    }

    #[test]
    fn stroke_dash_defaults_boundaries_interpolation_and_partial_contracts() {
        // Default and empty styles are solid.
        assert_eq!(VStyle::default().stroke_dash(), None);
        assert_eq!(VStyle::empty().stroke_dash(), None);
        assert_eq!(DashCap::default(), DashCap::Butt);

        // Activity & boundary checks (gap <= 0, dash <= 0, NaN/inf).
        assert!(StrokeDash::new(0.2, 0.1).is_active());
        assert!(StrokeDash::dotted(0.15).is_active());
        assert_eq!(StrokeDash::dotted(0.15).cap, DashCap::Round);
        assert_eq!(StrokeDash::dotted(0.15).dash, 0.0);
        assert!(StrokeDash::new(-0.1, 0.2).is_active());
        assert!(!StrokeDash::new(0.2, 0.0).is_active());
        assert!(!StrokeDash::new(0.2, -0.1).is_active());
        assert!(!StrokeDash::new(f32::NAN, 0.1).is_active());
        assert!(!StrokeDash::new(0.2, f32::INFINITY).is_active());
        assert!(!StrokeDash::new(0.2, 0.1).with_offset(f32::NAN).is_active());

        // Solid <-> dashed lerp keeps period and dash center constant without swimming.
        let solid = VStyle::new();
        let target_dash = StrokeDash::new(0.2, 0.1)
            .with_offset(0.05)
            .with_cap(DashCap::Round);
        let dashed = VStyle::new().with_stroke_dash(target_dash);

        assert_eq!(solid.lerp(&dashed, 0.0).stroke_dash, None);
        assert_eq!(solid.lerp(&dashed, -0.2).stroke_dash, None);
        assert_eq!(solid.lerp(&dashed, 1.0).stroke_dash, Some(target_dash));
        assert_eq!(dashed.lerp(&solid, 0.0).stroke_dash, Some(target_dash));
        assert_eq!(dashed.lerp(&solid, 1.0).stroke_dash, None);

        let mid_in = solid.lerp(&dashed, 0.4).stroke_dash.unwrap();
        let mid_out = dashed.lerp(&solid, 0.6).stroke_dash.unwrap();
        assert!((mid_in.period() - target_dash.period()).abs() < 1e-6);
        assert!(
            ((0.5 * mid_in.dash - mid_in.offset) - (0.5 * target_dash.dash - target_dash.offset))
                .abs()
                < 1e-6
        );
        assert!((mid_in.dash - mid_out.dash).abs() < 1e-6);
        assert!((mid_in.gap - mid_out.gap).abs() < 1e-6);
        assert!((mid_in.offset - mid_out.offset).abs() < 1e-6);
        assert_eq!(mid_in.cap, DashCap::Round);

        // Dashed <-> dashed lerp interpolates all scalar fields and steps cap at 0.5.
        let d0 = StrokeDash::new(0.1, 0.2)
            .with_offset(-0.5)
            .with_cap(DashCap::Butt);
        let d1 = StrokeDash::new(0.3, 0.4)
            .with_offset(1.5)
            .with_cap(DashCap::Square);
        let mid_a = d0.lerp(&d1, 0.49);
        let mid_b = d0.lerp(&d1, 0.5);
        assert_eq!(mid_a.cap, DashCap::Butt);
        assert_eq!(mid_b.cap, DashCap::Square);
        assert!((mid_b.dash - 0.2).abs() < 1e-6);
        assert!((mid_b.gap - 0.3).abs() < 1e-6);
        assert!((mid_b.offset - 0.5).abs() < 1e-6);

        // Setters on VStyled/VItem mutate when dashed, no-op when solid, and survive Partial.
        let mut sq = VItem::from(Square::new(2.0));
        sq.set_stroke_dash_offset(1.0)
            .set_stroke_dash_cap(DashCap::Square);
        assert_eq!(sq.stroke_dash(), None);
        sq.set_stroke_dash(d0)
            .set_stroke_dash_offset(0.75)
            .set_stroke_dash_cap(DashCap::Round);
        let expected = d0.with_offset(0.75).with_cap(DashCap::Round);
        assert_eq!(sq.stroke_dash(), Some(expected));
        assert_eq!(sq.get_partial(0.1..0.8).stroke_dash(), Some(expected));

        #[cfg(feature = "render")]
        {
            let render_style = super::render::RenderVStyle::from(&sq.style);
            assert_eq!(render_style.stroke_dash, Some(expected));
        }

        // Clearing back to solid via `None`.
        sq.set_stroke_dash(None);
        assert_eq!(sq.stroke_dash(), None);
    }
}
