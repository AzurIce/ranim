//! Quadratic Bezier Concatenated Item
//!
//! VItem itself is composed with 3d bezier path segments, but when *ranim* renders VItem,
//! it assumes that all points are in the same plane to calculate depth information.
//! Which means that ranim actually renders a **projection** of the VItem onto a plane.
//!
//! The projection target plane has the initial basis and normal defined as `(DVec3::X, DVec3::Y)` and `DVec3::Z` respectively, and it contains the first point of the VItem.
//!
//! So the normal way to use a [`VItem`] is to make sure that all points are in the same plane, at this time the **projection** is equivalent to the VItem itself. Or you may break this, and let ranim renders the **projection** of it.
#[cfg(feature = "render")]
use ranim_render::extract::{Extract, ExtractContext};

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

/// Installs vector-item extraction, GPU preparation, and rendering.
///
/// Registers the built-in vector shapes, SVG, and, with `typst`, text inputs.
/// Composite frame payloads still require an
/// [`ExtractPlugin`](ranim_render::extract::ExtractPlugin) for their exact type.
#[cfg(feature = "render")]
pub struct VItemPlugin;

#[cfg(feature = "render")]
impl bevy_app::Plugin for VItemPlugin {
    fn build(&self, app: &mut bevy_app::App) {
        render::install(app);
    }
}

use color::{AlphaColor, Srgb, palette::css};
use glam::{DVec3, Vec4, vec4};
use ranim_core::anchor::Aabb;
use ranim_core::{color, glam};

use ranim_core::{
    components::{PointVec, VecResizeTrait, rgba::Rgba, vpoint::VPointVec, width::Width},
    prelude::{Alignable, Empty, FillColor, Opacity, Partial, StrokeWidth},
    traits::{ApplyTransform, PointsFunc, StrokeColor},
};

pub use ranim_core::components::width::StrokeWidthUnit;

/// Fill rule used to determine the interior of closed [`VItem`] subpaths.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FillRule {
    /// Non-zero winding rule (default): a point is inside if its signed winding
    /// number is non-zero.
    #[default]
    NonZero,
    /// Even-odd rule: a point is inside if its winding number (ray crossing
    /// count) is odd.
    EvenOdd,
}

/// A vectorized item.
///
/// It is built from four components:
/// - [`VItem::vpoints`]: the vpoints of the item, see [`VPointVec`].
/// - [`VItem::stroke_widths`]: the stroke widths of the item, see [`Width`].
/// - [`VItem::stroke_rgbas`]: the stroke colors of the item, see [`Rgba`].
/// - [`VItem::fill_rgbas`]: the fill colors of the item, see [`Rgba`].
///
/// You can construct a [`VItem`] from a list of VPoints, see [`VPointVec`]:
///
/// ```rust
/// use ranim_core::glam::dvec3;
/// use ranim_items::vitem::VItem;
///
/// let vitem = VItem::from_vpoints(vec![
///     dvec3(0.0, 0.0, 0.0),
///     dvec3(1.0, 0.0, 0.0),
///     dvec3(0.5, 1.0, 0.0),
/// ]);
/// ```
#[derive(Debug, Clone, PartialEq)]
pub struct VItem {
    /// The normal vector of the projection target plane.
    /// If `None`, the normal will be derived from the points at render time.
    pub normal: Option<DVec3>,
    /// Fill rule used to determine the interior of closed subpaths.
    pub fill_rule: FillRule,
    /// vpoints data
    pub vpoints: VPointVec,
    /// stroke widths
    pub stroke_widths: PointVec<Width>,
    /// Unit used to interpret [`Self::stroke_widths`].
    pub stroke_width_unit: StrokeWidthUnit,
    /// stroke rgbas
    pub stroke_rgbas: PointVec<Rgba>,
    /// fill rgbas
    pub fill_rgbas: PointVec<Rgba>,
}

impl ranim_core::traits::Interpolatable for VItem {
    fn lerp(&self, target: &Self, t: f64) -> Self {
        Self {
            normal: match (self.normal, target.normal) {
                (Some(a), Some(b)) => Some(a.lerp(b, t)),
                (Some(a), None) => Some(a),
                (None, Some(b)) => Some(b),
                (None, None) => None,
            },
            fill_rule: if t < 0.5 {
                self.fill_rule
            } else {
                target.fill_rule
            },
            vpoints: self.vpoints.lerp(&target.vpoints, t),
            stroke_widths: self.stroke_widths.lerp(&target.stroke_widths, t),
            stroke_width_unit: self.stroke_width_unit.lerp(&target.stroke_width_unit, t),
            stroke_rgbas: self.stroke_rgbas.lerp(&target.stroke_rgbas, t),
            fill_rgbas: self.fill_rgbas.lerp(&target.fill_rgbas, t),
        }
    }
}

impl PointsFunc for VItem {
    fn apply_points_func(&mut self, f: impl Fn(&mut [DVec3])) -> &mut Self {
        self.vpoints.apply_points_func(f);
        self
    }
}

impl Aabb for VItem {
    fn aabb(&self) -> Option<[DVec3; 2]> {
        self.vpoints.aabb()
    }
}

impl<G: Into<glam::DAffine3>> ApplyTransform<G> for VItem {
    fn apply(&mut self, transform: G) -> &mut Self {
        let transform = transform.into();
        self.vpoints.apply(transform);
        if let Some(ref mut normal) = self.normal {
            let matrix = transform.matrix3;
            let transformed = if matrix.determinant().abs() > 1e-12 {
                matrix.inverse().transpose() * *normal
            } else {
                matrix * *normal
            };
            if let Some(unit) = transformed.try_normalize() {
                *normal = unit;
            }
        }
        self
    }
}

/// Default stroke width
pub const DEFAULT_STROKE_WIDTH: f32 = 0.02;

impl VItem {
    /// Close the VItem
    pub fn close(&mut self) -> &mut Self {
        if self.vpoints.last() != self.vpoints.first() && !self.vpoints.is_empty() {
            let start = self.vpoints[0];
            let end = self.vpoints[self.vpoints.len() - 1];
            self.extend_vpoints(&[(start + end) / 2.0, start]);
        }
        self
    }
    /// Shrink to center
    pub fn shrink(&mut self) -> &mut Self {
        if let Some(center) = self.aabb_center() {
            self.vpoints.0 = vec![center; self.vpoints.len()];
        }
        self
    }
    /// Set the vpoints of the VItem
    pub fn set_points(&mut self, vpoints: Vec<DVec3>) {
        self.vpoints.0 = vpoints;
    }
    /// Get anchor points
    pub fn get_anchor(&self, idx: usize) -> Option<&DVec3> {
        self.vpoints.get(idx * 2)
    }
    /// Set the normal of the VItem's projection plane
    pub fn with_normal(mut self, normal: DVec3) -> Self {
        self.normal = Some(normal);
        self
    }
    /// Set the normal of the VItem's projection plane
    pub fn set_normal(&mut self, normal: DVec3) {
        self.normal = Some(normal);
    }
    /// Set the unit used to interpret this item's stroke widths and return `Self`.
    pub fn with_stroke_width_unit(mut self, unit: StrokeWidthUnit) -> Self {
        self.stroke_width_unit = unit;
        self
    }
    /// Set the stroke width in screen pixels (`StrokeWidthUnit::Pixels`) and return `Self`.
    pub fn with_stroke_width_px(mut self, width_px: f32) -> Self {
        self.set_stroke_width_px(width_px);
        self
    }
    /// Set the fill rule of the VItem
    pub fn with_fill_rule(mut self, fill_rule: FillRule) -> Self {
        self.fill_rule = fill_rule;
        self
    }
    /// Set the fill rule of the VItem
    pub fn set_fill_rule(&mut self, fill_rule: FillRule) -> &mut Self {
        self.fill_rule = fill_rule;
        self
    }
    /// Construct a [`VItem`] form vpoints
    pub fn from_vpoints(vpoints: Vec<DVec3>) -> Self {
        let stroke_widths = vec![DEFAULT_STROKE_WIDTH.into(); vpoints.len().div_ceil(2)];
        let stroke_rgbas = vec![vec4(1.0, 1.0, 1.0, 1.0).into(); vpoints.len().div_ceil(2)];
        let fill_rgbas = vec![vec4(0.0, 0.0, 0.0, 0.0).into(); vpoints.len().div_ceil(2)];
        Self {
            normal: None,
            fill_rule: FillRule::NonZero,
            vpoints: VPointVec(vpoints),
            stroke_rgbas: stroke_rgbas.into(),
            stroke_widths: stroke_widths.into(),
            stroke_width_unit: StrokeWidthUnit::default(),
            fill_rgbas: fill_rgbas.into(),
        }
    }
    /// Extend vpoints of the VItem
    pub fn extend_vpoints(&mut self, vpoints: &[DVec3]) {
        self.vpoints.extend(vpoints.to_vec());

        let len = self.vpoints.len();
        self.fill_rgbas.resize_with_last(len.div_ceil(2));
        self.stroke_rgbas.resize_with_last(len.div_ceil(2));
        self.stroke_widths.resize_with_last(len.div_ceil(2));
    }

    #[cfg(feature = "render")]
    pub(crate) fn get_render_points(&self) -> Vec<Vec4> {
        self.vpoints
            .iter()
            .zip(self.vpoints.get_closepath_flags())
            .map(|(p, f)| p.as_vec3().extend(f.into()))
            .collect()
    }
    /// Put start and end on
    pub fn put_start_and_end_on(&mut self, start: DVec3, end: DVec3) -> &mut Self {
        self.vpoints.put_start_and_end_on(start, end);
        self
    }
}

#[cfg(feature = "render")]
impl From<VItem> for render::RenderVItem {
    fn from(value: VItem) -> Self {
        Self {
            normal: value.normal.map(|n| n.as_vec3()),
            fill_rule: value.fill_rule,
            points: value.get_render_points(),
            transform: glam::Mat4::IDENTITY,
            fill_rgbas: value.fill_rgbas.iter().cloned().collect(),
            stroke_rgbas: value.stroke_rgbas.iter().cloned().collect(),
            stroke_widths: value.stroke_widths.iter().cloned().collect(),
            stroke_width_unit: value.stroke_width_unit,
        }
    }
}

#[cfg(feature = "render")]
impl Extract for VItem {
    fn extract(&self, ctx: &mut ExtractContext<'_>) {
        let mut value = render::RenderVItem::from(self.clone());
        value.transform = glam::DMat4::from(ctx.transform()).as_mat4() * value.transform;
        let mut entity = ctx.entity::<render::RenderVItem>();
        if entity.get::<render::RenderVItem>() != Some(&value) {
            entity.insert(value);
        }
    }
}

// MARK: Anim traits impl
impl Alignable for VItem {
    fn is_aligned(&self, other: &Self) -> bool {
        self.vpoints.is_aligned(&other.vpoints)
            && self.stroke_widths.is_aligned(&other.stroke_widths)
            && self.stroke_rgbas.is_aligned(&other.stroke_rgbas)
            && self.fill_rgbas.is_aligned(&other.fill_rgbas)
    }
    fn align_with(&mut self, other: &mut Self) {
        self.vpoints.align_with(&mut other.vpoints);
        let len = self.vpoints.len().div_ceil(2);
        self.stroke_rgbas.resize_preserving_order(len);
        other.stroke_rgbas.resize_preserving_order(len);
        self.stroke_widths.resize_preserving_order(len);
        other.stroke_widths.resize_preserving_order(len);
        self.fill_rgbas.resize_preserving_order(len);
        other.fill_rgbas.resize_preserving_order(len);
    }
}

impl Opacity for VItem {
    fn set_opacity(&mut self, opacity: f32) -> &mut Self {
        self.stroke_rgbas.set_opacity(opacity);
        self.fill_rgbas.set_opacity(opacity);
        self
    }
}

impl Partial for VItem {
    fn get_partial(&self, range: std::ops::Range<f64>) -> Self {
        let vpoints = self.vpoints.get_partial(range.clone());
        let stroke_rgbas = self.stroke_rgbas.get_partial(range.clone());
        let stroke_widths = self.stroke_widths.get_partial(range.clone());
        let fill_rgbas = self.fill_rgbas.get_partial(range.clone());
        Self {
            normal: self.normal,
            fill_rule: self.fill_rule,
            vpoints,
            stroke_widths,
            stroke_width_unit: self.stroke_width_unit,
            stroke_rgbas,
            fill_rgbas,
        }
    }
    fn get_partial_closed(&self, range: std::ops::Range<f64>) -> Self {
        let mut partial = self.get_partial(range.clone());
        let has_fill = partial.fill_rgbas.iter().any(|c| c.0.w > 0.0);
        if has_fill
            && self.vpoints.is_subpath_closed_at(range.end)
            && let Some(seg) = partial.vpoints.last_subpath_closing_segment()
        {
            partial.extend_vpoints(&seg);
        }
        partial
    }
}

impl Empty for VItem {
    fn empty() -> Self {
        Self {
            normal: None,
            fill_rule: FillRule::NonZero,
            vpoints: VPointVec(vec![DVec3::ZERO; 3]),
            stroke_widths: vec![0.0.into(); 2].into(),
            stroke_width_unit: StrokeWidthUnit::default(),
            stroke_rgbas: vec![Vec4::ZERO.into(); 2].into(),
            fill_rgbas: vec![Vec4::ZERO.into(); 2].into(),
        }
    }
}

impl FillColor for VItem {
    fn fill_color(&self) -> AlphaColor<Srgb> {
        self.fill_rgbas
            .first()
            .map(|&rgba| rgba.into())
            .unwrap_or(css::WHITE)
    }
    fn set_fill_color(&mut self, color: AlphaColor<Srgb>) -> &mut Self {
        self.fill_rgbas
            .iter_mut()
            .for_each(|rgba| *rgba = color.into());
        self
    }
    fn set_fill_opacity(&mut self, opacity: f32) -> &mut Self {
        self.fill_rgbas.set_opacity(opacity);
        self
    }
}

impl StrokeColor for VItem {
    fn stroke_color(&self) -> AlphaColor<Srgb> {
        self.stroke_rgbas
            .first()
            .map(|&rgba| rgba.into())
            .unwrap_or(css::WHITE)
    }
    fn set_stroke_color(&mut self, color: AlphaColor<Srgb>) -> &mut Self {
        self.stroke_rgbas
            .iter_mut()
            .for_each(|rgba| *rgba = color.into());
        self
    }
    fn set_stroke_opacity(&mut self, opacity: f32) -> &mut Self {
        self.stroke_rgbas.set_opacity(opacity);
        self
    }
}

impl StrokeWidth for VItem {
    fn stroke_width(&self) -> f32 {
        self.stroke_widths[0].0
    }
    fn apply_stroke_func(&mut self, f: impl for<'a> Fn(&'a mut [Width])) -> &mut Self {
        f(self.stroke_widths.as_mut());
        self
    }
    fn stroke_width_unit(&self) -> StrokeWidthUnit {
        self.stroke_width_unit
    }
    fn set_stroke_width_unit(&mut self, unit: StrokeWidthUnit) -> &mut Self {
        self.stroke_width_unit = unit;
        self
    }
}

#[cfg(test)]
mod tests {
    use ranim_core::traits::{Empty, Interpolatable, RotateTransform};

    use super::{FillRule, VItem, geometry::Square};

    #[test]
    fn fill_rule_defaults_to_non_zero() {
        assert_eq!(FillRule::default(), FillRule::NonZero);
        let sq = VItem::from(Square::new(2.0));
        assert_eq!(sq.fill_rule, FillRule::NonZero);
        assert_eq!(VItem::empty().fill_rule, FillRule::NonZero);
        let eo = sq.clone().with_fill_rule(FillRule::EvenOdd);
        assert_eq!(eo.fill_rule, FillRule::EvenOdd);
    }

    #[test]
    fn generated_vitems_derive_their_interpolated_plane() {
        let source = VItem::from(Square::new(4.0));
        assert!(source.normal.is_none());
        assert!(VItem::empty().normal.is_none());

        let mut target = source.clone();
        target.rotate_on_y(std::f64::consts::PI / 6.0);
        target.rotate_on_x(std::f64::consts::PI / 6.0);

        let interpolated = source.lerp(&target, 0.4);
        assert!(interpolated.normal.is_none());

        let points = &interpolated.vpoints;
        let origin = points[0];
        let normal = (points[1] - origin).cross(points[3] - origin).normalize();
        for point in points.iter() {
            let distance = (*point - origin).dot(normal).abs();
            assert!(distance < 1e-5, "point is {distance} away from its plane");
        }
    }

    #[test]
    fn get_partial_closed_preserves_open_and_hollow_paths() {
        use ranim_core::{
            color::AlphaColor,
            glam::dvec3,
            traits::{FillColor, Partial},
            utils::bezier::PathBuilder,
        };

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
                .vpoints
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
                .vpoints
                .get_closepath_flags()
                .iter()
                .all(|&c| c)
        );
        assert_eq!(
            filled_partial.vpoints.first(),
            filled_partial.vpoints.last()
        );
    }

    #[test]
    fn stroke_width_unit_propagates_and_scale_with_stroke_respects_pixels() {
        use ranim_core::{
            components::width::StrokeWidthUnit,
            glam::DVec3,
            traits::{Partial, ScaleTransformStrokeExt, StrokeWidth},
        };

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
            let render = super::render::RenderVItem::from(px_sq);
            assert_eq!(render.stroke_width_unit, StrokeWidthUnit::Pixels);
        }
    }
}
