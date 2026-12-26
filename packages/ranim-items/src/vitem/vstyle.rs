use color::{AlphaColor, Srgb, palette::css};
use glam::{DAffine3, DVec3, Vec4};
use ranim_core::{
    anchor::{Aabb, Centroid, Locate},
    color,
    components::{
        PointVec, VecResizeTrait,
        rgba::Rgba,
        vpoint::VPointVec,
        width::{StrokeWidthUnit, Width},
    },
    glam,
    lower::{LeafEmitter, Lower, LowerContext, LowerScope},
    traits::{
        Alignable, ApplyTransform, Color, Empty, FillColor, Interpolatable, Opacity, Partial,
        PointsFunc, StrokeColor, StrokeWidth,
    },
};
#[cfg(feature = "render")]
use ranim_render::extract::ExtractComponent;

use super::VPath;

/// Default stroke width.
pub const DEFAULT_STROKE_WIDTH: f32 = 0.02;

/// Fill rule used to determine the interior of closed vector subpaths.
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

/// Vector styling data and [`LowerScope`] modifier.
///
/// When lowered via [`VStyled`], `VStyle` occupies a single [`LowerScope`] slot
/// where an inner `VStyle` replaces an outer `VStyle` cleanly and restores the
/// outer style for sibling branches.
#[derive(Debug, Clone, PartialEq)]
pub struct VStyle {
    /// The normal vector of the projection target plane.
    /// If `None`, the normal will be derived from the points at render time.
    pub normal: Option<DVec3>,
    /// Fill rule used to determine the interior of closed subpaths.
    pub fill_rule: FillRule,
    /// Unit used to interpret [`Self::stroke_widths`].
    pub stroke_width_unit: StrokeWidthUnit,
    /// Stroke widths (uniform `len == 1` inline or per-anchor).
    pub stroke_widths: PointVec<Width>,
    /// Stroke colors (uniform `len == 1` inline or per-anchor).
    pub stroke_rgbas: PointVec<Rgba>,
    /// Fill colors (uniform `len == 1` inline or per-anchor).
    pub fill_rgbas: PointVec<Rgba>,
}

impl Default for VStyle {
    fn default() -> Self {
        Self {
            normal: None,
            fill_rule: FillRule::NonZero,
            stroke_width_unit: StrokeWidthUnit::World,
            stroke_widths: PointVec::uniform(Width(DEFAULT_STROKE_WIDTH)),
            stroke_rgbas: PointVec::uniform(Rgba(Vec4::ONE)),
            fill_rgbas: PointVec::uniform(Rgba(Vec4::ZERO)),
        }
    }
}

impl VStyle {
    /// Construct the default vector style (white stroke of [`DEFAULT_STROKE_WIDTH`], transparent fill).
    pub fn new() -> Self {
        Self::default()
    }

    /// Construct a transparent, zero-width style used by [`VItem::empty`].
    pub fn empty() -> Self {
        Self {
            normal: None,
            fill_rule: FillRule::NonZero,
            stroke_width_unit: StrokeWidthUnit::World,
            stroke_widths: PointVec::uniform(Width(0.0)),
            stroke_rgbas: PointVec::uniform(Rgba(Vec4::ZERO)),
            fill_rgbas: PointVec::uniform(Rgba(Vec4::ZERO)),
        }
    }

    /// Set the normal of the projection plane and return `Self`.
    pub fn with_normal(mut self, normal: DVec3) -> Self {
        self.normal = Some(normal);
        self
    }

    /// Set the normal of the projection plane.
    pub fn set_normal(&mut self, normal: DVec3) -> &mut Self {
        self.normal = Some(normal);
        self
    }

    /// Set the fill rule and return `Self`.
    pub fn with_fill_rule(mut self, fill_rule: FillRule) -> Self {
        self.fill_rule = fill_rule;
        self
    }

    /// Set the fill rule.
    pub fn set_fill_rule(&mut self, fill_rule: FillRule) -> &mut Self {
        self.fill_rule = fill_rule;
        self
    }

    /// Set the unit used to interpret stroke widths and return `Self`.
    pub fn with_stroke_width_unit(mut self, unit: StrokeWidthUnit) -> Self {
        self.stroke_width_unit = unit;
        self
    }

    /// Set the stroke width and return `Self`.
    pub fn with_stroke_width(mut self, width: f32) -> Self {
        self.set_stroke_width(width);
        self
    }

    /// Set the stroke width in screen pixels (`StrokeWidthUnit::Pixels`) and return `Self`.
    pub fn with_stroke_width_px(mut self, width_px: f32) -> Self {
        self.set_stroke_width_px(width_px);
        self
    }

    /// Set the fill color and return `Self`.
    pub fn with_fill_color(mut self, color: AlphaColor<Srgb>) -> Self {
        self.set_fill_color(color);
        self
    }

    /// Set the stroke color and return `Self`.
    pub fn with_stroke_color(mut self, color: AlphaColor<Srgb>) -> Self {
        self.set_stroke_color(color);
        self
    }

    /// Set both fill and stroke colors and return `Self`.
    pub fn with_color(mut self, color: AlphaColor<Srgb>) -> Self {
        self.set_color(color);
        self
    }

    /// Set both fill and stroke opacity and return `Self`.
    pub fn with_opacity(mut self, opacity: f32) -> Self {
        self.set_opacity(opacity);
        self
    }

    /// Set fill opacity and return `Self`.
    pub fn with_fill_opacity(mut self, opacity: f32) -> Self {
        self.set_fill_opacity(opacity);
        self
    }

    /// Set stroke opacity and return `Self`.
    pub fn with_stroke_opacity(mut self, opacity: f32) -> Self {
        self.set_stroke_opacity(opacity);
        self
    }

    /// Align all per-point style channels between `self` and `other` to `target_len`.
    ///
    /// Uniform channels stay uniform without allocation.
    pub fn align_to_len(&mut self, other: &mut Self, target_len: usize) {
        self.stroke_widths
            .align_to_len(&mut other.stroke_widths, target_len);
        self.stroke_rgbas
            .align_to_len(&mut other.stroke_rgbas, target_len);
        self.fill_rgbas
            .align_to_len(&mut other.fill_rgbas, target_len);
    }

    /// Transform `self.normal` (when `Some`) using the inverse-transpose of `transform.matrix3`.
    pub fn transform_normal(&mut self, transform: DAffine3) {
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
    }
}

impl LowerScope for VStyle {
    fn emit_to(&self, leaf: &mut LeafEmitter<'_>) {
        leaf.insert(self.clone());
    }
}

#[cfg(feature = "render")]
impl From<&VStyle> for super::render::RenderVStyle {
    fn from(value: &VStyle) -> Self {
        Self {
            normal: value.normal.map(|n| n.as_vec3()),
            fill_rule: value.fill_rule,
            stroke_width_unit: value.stroke_width_unit,
            stroke_widths: value.stroke_widths.clone(),
            stroke_rgbas: value.stroke_rgbas.clone(),
            fill_rgbas: value.fill_rgbas.clone(),
        }
    }
}

#[cfg(feature = "render")]
impl From<VStyle> for super::render::RenderVStyle {
    fn from(value: VStyle) -> Self {
        Self {
            normal: value.normal.map(|n| n.as_vec3()),
            fill_rule: value.fill_rule,
            stroke_width_unit: value.stroke_width_unit,
            stroke_widths: value.stroke_widths,
            stroke_rgbas: value.stroke_rgbas,
            fill_rgbas: value.fill_rgbas,
        }
    }
}

#[cfg(feature = "render")]
impl ExtractComponent for VStyle {
    type Target = super::render::RenderVStyle;

    fn extract(&self) -> Self::Target {
        super::render::RenderVStyle::from(self)
    }
}

impl FillColor for VStyle {
    fn fill_color(&self) -> AlphaColor<Srgb> {
        self.fill_rgbas
            .first()
            .map(|&rgba| rgba.into())
            .unwrap_or(css::WHITE)
    }

    fn set_fill_color(&mut self, color: AlphaColor<Srgb>) -> &mut Self {
        self.fill_rgbas.set_uniform(color.into());
        self
    }

    fn set_fill_opacity(&mut self, opacity: f32) -> &mut Self {
        self.fill_rgbas.set_opacity(opacity);
        self
    }
}

impl StrokeColor for VStyle {
    fn stroke_color(&self) -> AlphaColor<Srgb> {
        self.stroke_rgbas
            .first()
            .map(|&rgba| rgba.into())
            .unwrap_or(css::WHITE)
    }

    fn set_stroke_color(&mut self, color: AlphaColor<Srgb>) -> &mut Self {
        self.stroke_rgbas.set_uniform(color.into());
        self
    }

    fn set_stroke_opacity(&mut self, opacity: f32) -> &mut Self {
        self.stroke_rgbas.set_opacity(opacity);
        self
    }
}

impl StrokeWidth for VStyle {
    fn stroke_width(&self) -> f32 {
        self.stroke_widths.first().map_or(0.0, |w| w.0)
    }

    fn apply_stroke_func(&mut self, f: impl for<'a> Fn(&'a mut [Width])) -> &mut Self {
        f(self.stroke_widths.as_mut_slice());
        self
    }

    fn set_stroke_width(&mut self, width: f32) -> &mut Self {
        self.stroke_widths.set_uniform(width.into());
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

impl Opacity for VStyle {
    fn set_opacity(&mut self, opacity: f32) -> &mut Self {
        self.stroke_rgbas.set_opacity(opacity);
        self.fill_rgbas.set_opacity(opacity);
        self
    }
}

impl Interpolatable for VStyle {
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
            stroke_width_unit: self.stroke_width_unit.lerp(&target.stroke_width_unit, t),
            stroke_widths: self.stroke_widths.lerp(&target.stroke_widths, t),
            stroke_rgbas: self.stroke_rgbas.lerp(&target.stroke_rgbas, t),
            fill_rgbas: self.fill_rgbas.lerp(&target.fill_rgbas, t),
        }
    }
}

impl Alignable for VStyle {
    fn is_aligned(&self, other: &Self) -> bool {
        self.stroke_widths.is_aligned(&other.stroke_widths)
            && self.stroke_rgbas.is_aligned(&other.stroke_rgbas)
            && self.fill_rgbas.is_aligned(&other.fill_rgbas)
    }

    fn align_with(&mut self, other: &mut Self) {
        self.stroke_widths.align_with(&mut other.stroke_widths);
        self.stroke_rgbas.align_with(&mut other.stroke_rgbas);
        self.fill_rgbas.align_with(&mut other.fill_rgbas);
    }
}

impl Partial for VStyle {
    fn get_partial(&self, range: std::ops::Range<f64>) -> Self {
        Self {
            normal: self.normal,
            fill_rule: self.fill_rule,
            stroke_width_unit: self.stroke_width_unit,
            stroke_widths: self.stroke_widths.get_partial(range.clone()),
            stroke_rgbas: self.stroke_rgbas.get_partial(range.clone()),
            fill_rgbas: self.fill_rgbas.get_partial(range),
        }
    }

    fn get_partial_closed(&self, range: std::ops::Range<f64>) -> Self {
        self.get_partial(range)
    }
}

/// A wrapper pairing an item `T` with a [`VStyle`] modifier.
///
/// Like [`Transformed`](ranim_core::transformed::Transformed), [`VStyled`] does
/// not implement `Deref` / `DerefMut`: access the wrapped geometry explicitly
/// through [`Self::inner`] and the style through [`Self::style`].
#[derive(Debug, Clone, PartialEq)]
pub struct VStyled<T> {
    /// The wrapped geometry or composite item.
    pub inner: T,
    /// Vector style applied when lowering `inner`.
    pub style: VStyle,
}

impl<T> VStyled<T> {
    /// Pair `inner` with the default [`VStyle`].
    pub fn new(inner: T) -> Self {
        Self {
            inner,
            style: VStyle::default(),
        }
    }

    /// Pair `inner` with an explicit [`VStyle`].
    pub fn with_style(inner: T, style: VStyle) -> Self {
        Self { inner, style }
    }

    /// Map the wrapped item while keeping [`Self::style`] unchanged.
    pub fn map_inner<U>(self, f: impl FnOnce(T) -> U) -> VStyled<U> {
        VStyled {
            inner: f(self.inner),
            style: self.style,
        }
    }

    /// Convert `self` into a [`VItem`] (`VStyled<VPath>`), preserving [`Self::style`].
    pub fn into_vitem(self) -> VItem
    where
        T: Into<VPath>,
    {
        VStyled {
            inner: self.inner.into(),
            style: self.style,
        }
    }

    /// Set the normal of the projection plane and return `Self`.
    pub fn with_normal(mut self, normal: DVec3) -> Self {
        self.style.set_normal(normal);
        self
    }

    /// Set the normal of the projection plane.
    pub fn set_normal(&mut self, normal: DVec3) -> &mut Self {
        self.style.set_normal(normal);
        self
    }

    /// Set the fill rule and return `Self`.
    pub fn with_fill_rule(mut self, fill_rule: FillRule) -> Self {
        self.style.set_fill_rule(fill_rule);
        self
    }

    /// Set the fill rule.
    pub fn set_fill_rule(&mut self, fill_rule: FillRule) -> &mut Self {
        self.style.set_fill_rule(fill_rule);
        self
    }

    /// Set the unit used to interpret stroke widths and return `Self`.
    pub fn with_stroke_width_unit(mut self, unit: StrokeWidthUnit) -> Self {
        self.style.set_stroke_width_unit(unit);
        self
    }

    /// Set the stroke width and return `Self`.
    pub fn with_stroke_width(mut self, width: f32) -> Self {
        self.style.set_stroke_width(width);
        self
    }

    /// Set the stroke width in screen pixels (`StrokeWidthUnit::Pixels`) and return `Self`.
    pub fn with_stroke_width_px(mut self, width_px: f32) -> Self {
        self.style.set_stroke_width_px(width_px);
        self
    }

    /// Set the fill color and return `Self`.
    pub fn with_fill_color(mut self, color: AlphaColor<Srgb>) -> Self {
        self.style.set_fill_color(color);
        self
    }

    /// Set the stroke color and return `Self`.
    pub fn with_stroke_color(mut self, color: AlphaColor<Srgb>) -> Self {
        self.style.set_stroke_color(color);
        self
    }

    /// Set both fill and stroke colors and return `Self`.
    pub fn with_color(mut self, color: AlphaColor<Srgb>) -> Self {
        self.style.set_color(color);
        self
    }

    /// Set both fill and stroke opacity and return `Self`.
    pub fn with_opacity(mut self, opacity: f32) -> Self {
        self.style.set_opacity(opacity);
        self
    }

    /// Set fill opacity and return `Self`.
    pub fn with_fill_opacity(mut self, opacity: f32) -> Self {
        self.style.set_fill_opacity(opacity);
        self
    }

    /// Set stroke opacity and return `Self`.
    pub fn with_stroke_opacity(mut self, opacity: f32) -> Self {
        self.style.set_stroke_opacity(opacity);
        self
    }
}

/// Extension methods for wrapping a value with a [`VStyle`].
pub trait VStyledExt: Sized {
    /// Wrap `self` in [`VStyled`] with the default [`VStyle`].
    fn vstyled(self) -> VStyled<Self> {
        VStyled::new(self)
    }

    /// Wrap `self` in [`VStyled`] with the given [`VStyle`].
    fn with_vstyle(self, style: VStyle) -> VStyled<Self> {
        VStyled::with_style(self, style)
    }
}

impl<T> VStyledExt for T {}

impl<T: Lower> Lower for VStyled<T> {
    fn lower(self, ctx: &mut LowerContext<'_>) {
        ctx.with_scope(self.style, |ctx| self.inner.lower(ctx));
    }
}

impl<T> FillColor for VStyled<T> {
    fn fill_color(&self) -> AlphaColor<Srgb> {
        self.style.fill_color()
    }

    fn set_fill_color(&mut self, color: AlphaColor<Srgb>) -> &mut Self {
        self.style.set_fill_color(color);
        self
    }

    fn set_fill_opacity(&mut self, opacity: f32) -> &mut Self {
        self.style.set_fill_opacity(opacity);
        self
    }
}

impl<T> StrokeColor for VStyled<T> {
    fn stroke_color(&self) -> AlphaColor<Srgb> {
        self.style.stroke_color()
    }

    fn set_stroke_color(&mut self, color: AlphaColor<Srgb>) -> &mut Self {
        self.style.set_stroke_color(color);
        self
    }

    fn set_stroke_opacity(&mut self, opacity: f32) -> &mut Self {
        self.style.set_stroke_opacity(opacity);
        self
    }
}

impl<T> StrokeWidth for VStyled<T> {
    fn stroke_width(&self) -> f32 {
        self.style.stroke_width()
    }

    fn apply_stroke_func(&mut self, f: impl for<'a> Fn(&'a mut [Width])) -> &mut Self {
        self.style.apply_stroke_func(f);
        self
    }

    fn set_stroke_width(&mut self, width: f32) -> &mut Self {
        self.style.set_stroke_width(width);
        self
    }

    fn stroke_width_unit(&self) -> StrokeWidthUnit {
        self.style.stroke_width_unit()
    }

    fn set_stroke_width_unit(&mut self, unit: StrokeWidthUnit) -> &mut Self {
        self.style.set_stroke_width_unit(unit);
        self
    }
}

impl<T> Opacity for VStyled<T> {
    fn set_opacity(&mut self, opacity: f32) -> &mut Self {
        self.style.set_opacity(opacity);
        self
    }
}

impl<T: Aabb> Aabb for VStyled<T> {
    fn aabb(&self) -> Option<[DVec3; 2]> {
        self.inner.aabb()
    }
}

impl<T> Locate<VStyled<T>> for Centroid
where
    Centroid: Locate<T>,
{
    fn locate(&self, target: &VStyled<T>) -> Option<DVec3> {
        self.locate(&target.inner)
    }
}

impl<T> Locate<VStyled<T>> for f64
where
    f64: Locate<T>,
{
    fn locate(&self, target: &VStyled<T>) -> Option<DVec3> {
        self.locate(&target.inner)
    }
}

impl<T: Interpolatable> Interpolatable for VStyled<T> {
    fn lerp(&self, target: &Self, t: f64) -> Self {
        Self {
            inner: self.inner.lerp(&target.inner, t),
            style: self.style.lerp(&target.style, t),
        }
    }
}

impl<T: Alignable> Alignable for VStyled<T> {
    fn is_aligned(&self, other: &Self) -> bool {
        self.inner.is_aligned(&other.inner) && self.style.is_aligned(&other.style)
    }

    fn align_with(&mut self, other: &mut Self) {
        self.inner.align_with(&mut other.inner);
        self.style.align_with(&mut other.style);
    }
}

impl<T, G> ApplyTransform<G> for VStyled<T>
where
    T: ApplyTransform<G>,
    G: Clone + Into<DAffine3>,
{
    fn apply(&mut self, transform: G) -> &mut Self {
        let affine: DAffine3 = transform.clone().into();
        self.inner.apply(transform);
        self.style.transform_normal(affine);
        self
    }
}

/// A styled vector path item (`VStyled<VPath>`).
///
/// Construct directly from points via [`VItem::from_vpoints`] or convert any
/// vector geometry primitive (`Square`, `Circle`, etc.) or [`VStyled<Shape>`]
/// via `VItem::from(...)`.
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
pub type VItem = VStyled<VPath>;

impl VItem {
    /// Construct a [`VItem`] from vector points with default [`VStyle`].
    pub fn from_vpoints(vpoints: impl Into<VPointVec>) -> Self {
        Self::new(VPath::from_vpoints(vpoints))
    }

    /// Borrow the underlying [`VPointVec`].
    pub fn vpoints(&self) -> &VPointVec {
        &self.inner.vpoints
    }

    /// Mutably borrow the underlying [`VPointVec`].
    pub fn vpoints_mut(&mut self) -> &mut VPointVec {
        &mut self.inner.vpoints
    }

    /// Close the path by connecting its last point back to its first point.
    pub fn close(&mut self) -> &mut Self {
        if self.inner.vpoints.last() != self.inner.vpoints.first() && !self.inner.vpoints.is_empty()
        {
            let start = self.inner.vpoints[0];
            let end = self.inner.vpoints[self.inner.vpoints.len() - 1];
            self.extend_vpoints(&[(start + end) / 2.0, start]);
        }
        self
    }

    /// Collapse all points to the path's AABB center.
    pub fn shrink(&mut self) -> &mut Self {
        self.inner.shrink();
        self
    }

    /// Replace the path's points.
    pub fn set_points(&mut self, vpoints: Vec<DVec3>) {
        self.inner.set_points(vpoints);
    }

    /// Append points to the path, resizing any per-point style channels to match.
    pub fn extend_vpoints(&mut self, vpoints: &[DVec3]) {
        self.inner.extend_vpoints(vpoints);
        let attr_len = self.inner.vpoints.len().div_ceil(2);
        if self.style.fill_rgbas.len() > 1 {
            self.style.fill_rgbas.resize_with_last(attr_len);
        }
        if self.style.stroke_rgbas.len() > 1 {
            self.style.stroke_rgbas.resize_with_last(attr_len);
        }
        if self.style.stroke_widths.len() > 1 {
            self.style.stroke_widths.resize_with_last(attr_len);
        }
    }

    /// Get the `idx`-th anchor point (`vpoints[idx * 2]`).
    pub fn get_anchor(&self, idx: usize) -> Option<&DVec3> {
        self.inner.get_anchor(idx)
    }

    /// Transform the path so its first and last points sit on `start` and `end`.
    pub fn put_start_and_end_on(&mut self, start: DVec3, end: DVec3) -> &mut Self {
        self.inner.put_start_and_end_on(start, end);
        self
    }
}

impl From<VPath> for VItem {
    fn from(path: VPath) -> Self {
        Self::new(path)
    }
}

impl Partial for VItem {
    fn get_partial(&self, range: std::ops::Range<f64>) -> Self {
        Self {
            inner: self.inner.get_partial(range.clone()),
            style: self.style.get_partial(range),
        }
    }

    fn get_partial_closed(&self, range: std::ops::Range<f64>) -> Self {
        let mut partial = self.get_partial(range.clone());
        let has_fill = partial.style.fill_rgbas.iter().any(|c| c.0.w > 0.0);
        if has_fill
            && self.inner.vpoints.is_subpath_closed_at(range.end)
            && let Some(seg) = partial.inner.vpoints.last_subpath_closing_segment()
        {
            partial.extend_vpoints(&seg);
        }
        partial
    }
}

impl Empty for VItem {
    fn empty() -> Self {
        Self {
            inner: VPath::empty(),
            style: VStyle::empty(),
        }
    }
}

impl PointsFunc for VItem {
    fn apply_points_func(&mut self, f: impl Fn(&mut [DVec3])) -> &mut Self {
        self.inner.apply_points_func(f);
        self
    }
}
