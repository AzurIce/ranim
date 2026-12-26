use glam::DVec3;
#[cfg(feature = "render")]
use glam::Vec4;
use ranim_core::{
    anchor::Aabb,
    components::vpoint::VPointVec,
    glam,
    lower::{Lower, LowerContext},
    traits::{Alignable, ApplyTransform, Empty, Interpolatable, Partial, PointsFunc},
};
#[cfg(feature = "render")]
use ranim_render::extract::ExtractComponent;

/// Pure vector path geometry composed of quadratic Bezier segments.
///
/// [`VPath`] carries only curve geometry ([`VPointVec`]) without styling.
/// Lowering a bare [`VPath`] emits only the `VPath` column (which renders with
/// default styling); wrap it in [`super::VStyled`] (or use the [`super::VItem`]
/// alias) to attach stroke and fill attributes.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct VPath {
    /// Quadratic Bezier control points (alternating anchors and handles).
    pub vpoints: VPointVec,
}

impl VPath {
    /// Construct a [`VPath`] from vector points.
    pub fn from_vpoints(vpoints: impl Into<VPointVec>) -> Self {
        Self {
            vpoints: vpoints.into(),
        }
    }

    /// Construct a degenerate empty-placeholder path with 3 zero points,
    /// matching [`Empty::empty`].
    pub fn empty() -> Self {
        Self {
            vpoints: VPointVec(vec![DVec3::ZERO; 3]),
        }
    }

    /// Borrow the underlying [`VPointVec`].
    pub fn vpoints(&self) -> &VPointVec {
        &self.vpoints
    }

    /// Mutably borrow the underlying [`VPointVec`].
    pub fn vpoints_mut(&mut self) -> &mut VPointVec {
        &mut self.vpoints
    }

    /// Close the path by connecting its last point back to its first point.
    pub fn close(&mut self) -> &mut Self {
        if self.vpoints.last() != self.vpoints.first() && !self.vpoints.is_empty() {
            let start = self.vpoints[0];
            let end = self.vpoints[self.vpoints.len() - 1];
            self.extend_vpoints(&[(start + end) / 2.0, start]);
        }
        self
    }

    /// Collapse all points to the path's AABB center.
    pub fn shrink(&mut self) -> &mut Self {
        if let Some(center) = self.aabb_center() {
            self.vpoints.0 = vec![center; self.vpoints.len()];
        }
        self
    }

    /// Replace the path's points.
    pub fn set_points(&mut self, vpoints: Vec<DVec3>) {
        self.vpoints.0 = vpoints;
    }

    /// Append points to the path.
    pub fn extend_vpoints(&mut self, vpoints: &[DVec3]) {
        self.vpoints.extend_from_slice(vpoints);
    }

    /// Get the `idx`-th anchor point (`vpoints[idx * 2]`).
    pub fn get_anchor(&self, idx: usize) -> Option<&DVec3> {
        self.vpoints.get(idx * 2)
    }

    /// Transform the path so its first and last points sit on `start` and `end`.
    pub fn put_start_and_end_on(&mut self, start: DVec3, end: DVec3) -> &mut Self {
        self.vpoints.put_start_and_end_on(start, end);
        self
    }

    #[cfg(feature = "render")]
    pub(crate) fn get_render_points(&self) -> Vec<Vec4> {
        self.vpoints
            .iter()
            .zip(self.vpoints.get_closepath_flags())
            .map(|(p, f)| p.as_vec3().extend(f.into()))
            .collect()
    }
}

impl From<VPointVec> for VPath {
    fn from(vpoints: VPointVec) -> Self {
        Self { vpoints }
    }
}

impl From<VPath> for VPointVec {
    fn from(path: VPath) -> Self {
        path.vpoints
    }
}

impl Lower for VPath {
    fn lower(self, ctx: &mut LowerContext<'_>) {
        ctx.emit_leaf(self);
    }
}

#[cfg(feature = "render")]
impl From<&VPath> for super::render::RenderVPath {
    fn from(value: &VPath) -> Self {
        Self {
            points: value.get_render_points(),
        }
    }
}

#[cfg(feature = "render")]
impl From<VPath> for super::render::RenderVPath {
    fn from(value: VPath) -> Self {
        Self::from(&value)
    }
}

#[cfg(feature = "render")]
impl ExtractComponent for VPath {
    type Target = super::render::RenderVPath;

    fn extract(&self) -> Self::Target {
        super::render::RenderVPath::from(self)
    }
}

impl<G: Into<glam::DAffine3>> ApplyTransform<G> for VPath {
    fn apply(&mut self, transform: G) -> &mut Self {
        self.vpoints.apply(transform.into());
        self
    }
}

impl Aabb for VPath {
    fn aabb(&self) -> Option<[DVec3; 2]> {
        self.vpoints.aabb()
    }
}

impl Interpolatable for VPath {
    fn lerp(&self, target: &Self, t: f64) -> Self {
        Self {
            vpoints: self.vpoints.lerp(&target.vpoints, t),
        }
    }
}

impl Alignable for VPath {
    fn is_aligned(&self, other: &Self) -> bool {
        self.vpoints.is_aligned(&other.vpoints)
    }

    fn align_with(&mut self, other: &mut Self) {
        self.vpoints.align_with(&mut other.vpoints);
    }
}

impl Partial for VPath {
    fn get_partial(&self, range: std::ops::Range<f64>) -> Self {
        Self {
            vpoints: self.vpoints.get_partial(range),
        }
    }

    fn get_partial_closed(&self, range: std::ops::Range<f64>) -> Self {
        let mut partial = self.get_partial(range.clone());
        if self.vpoints.is_subpath_closed_at(range.end)
            && let Some(seg) = partial.vpoints.last_subpath_closing_segment()
        {
            partial.extend_vpoints(&seg);
        }
        partial
    }
}

impl Empty for VPath {
    fn empty() -> Self {
        Self::empty()
    }
}

impl PointsFunc for VPath {
    fn apply_points_func(&mut self, f: impl Fn(&mut [DVec3])) -> &mut Self {
        self.vpoints.apply_points_func(f);
        self
    }
}
