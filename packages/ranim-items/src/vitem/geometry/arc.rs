use ranim_core::{
    anchor::{Aabb, AabbPoint, Locate},
    glam::{self, DVec3},
    lower::{Lower, LowerContext},
    traits::{Alignable, ApplyTransform, ScaleTransform, ShiftTransform},
};

use crate::vitem::{VPath, geometry::EllipticArc};

/// An arc centered at the origin in the XY plane.
#[derive(Clone, Debug, PartialEq, ranim_macros::Interpolatable)]
pub struct Arc {
    /// Radius.
    pub radius: f64,
    /// Span angle in radians.
    pub angle: f64,
}

impl Arc {
    /// Creates an arc with the given angle and radius.
    pub fn new(angle: f64, radius: f64) -> Self {
        Self { radius, angle }
    }

    /// Scales the intrinsic radius.
    pub fn scale(&mut self, scale: f64) -> &mut Self {
        self.radius *= scale;
        self
    }

    /// The start point in canonical local coordinates.
    pub fn start(&self) -> DVec3 {
        DVec3::X * self.radius
    }

    /// The end point in canonical local coordinates.
    pub fn end(&self) -> DVec3 {
        DVec3::new(self.angle.cos(), self.angle.sin(), 0.0) * self.radius
    }
}

impl Aabb for Arc {
    fn aabb(&self) -> Option<[DVec3; 2]> {
        VPath::from(self.clone()).aabb()
    }
}

impl Alignable for Arc {
    fn is_aligned(&self, _other: &Self) -> bool {
        true
    }
    fn align_with(&mut self, _other: &mut Self) {}
}

impl From<Arc> for VPath {
    fn from(value: Arc) -> Self {
        EllipticArc::from(value).into()
    }
}

impl Lower for Arc {
    fn lower(self, ctx: &mut LowerContext<'_>) {
        VPath::from(self).lower(ctx);
    }
}

/// An arc whose local geometry is defined by its start and end points.
#[derive(Clone, Debug, PartialEq, ranim_macros::Interpolatable)]
pub struct ArcBetweenPoints {
    /// Start point.
    pub start: DVec3,
    /// End point.
    pub end: DVec3,
    /// Arc angle.
    pub angle: f64,
}

impl ArcBetweenPoints {
    /// Creates an arc between two local points.
    pub fn new(start: DVec3, end: DVec3, angle: f64) -> Self {
        Self { start, end, angle }
    }

    /// Returns the circle center in local coordinates.
    pub fn center(&self) -> DVec3 {
        let chord = self.end - self.start;
        let midpoint = (self.start + self.end) / 2.0;
        let perpendicular = DVec3::Z.cross(chord).normalize_or_zero();
        midpoint + perpendicular * (chord.length() / (2.0 * (self.angle / 2.0).tan()))
    }

    /// Scales the intrinsic start and end points about their AABB center.
    pub fn scale(&mut self, scale: f64) -> &mut Self {
        self.scale_at(scale, AabbPoint::CENTER)
    }

    /// Scales the intrinsic start and end points about an anchor.
    pub fn scale_at<T>(&mut self, scale: f64, anchor: T) -> &mut Self
    where
        T: Locate<Self>,
    {
        let Some(point) = anchor.locate(self) else {
            return self;
        };
        self.start
            .shift(-point)
            .scale(DVec3::splat(scale))
            .shift(point);
        self.end
            .shift(-point)
            .scale(DVec3::splat(scale))
            .shift(point);
        self
    }
}

impl Aabb for ArcBetweenPoints {
    fn aabb(&self) -> Option<[DVec3; 2]> {
        VPath::from(self.clone()).aabb()
    }
}

impl Alignable for ArcBetweenPoints {
    fn is_aligned(&self, _other: &Self) -> bool {
        true
    }
    fn align_with(&mut self, _other: &mut Self) {}
}

impl<G: Into<ranim_core::prelude::Similarity>> ApplyTransform<G> for ArcBetweenPoints {
    fn apply(&mut self, transform: G) -> &mut Self {
        let transform = transform.into();
        self.start = transform.transform_point(self.start);
        self.end = transform.transform_point(self.end);
        self
    }
}

impl From<ArcBetweenPoints> for VPath {
    fn from(value: ArcBetweenPoints) -> Self {
        let center = value.center();
        let radius = value.start.distance(center);
        let start = value.start - center;
        let start_angle = start.y.atan2(start.x);
        let mut path = VPath::from(EllipticArc {
            radius: glam::DVec2::splat(radius),
            start_angle,
            angle: value.angle,
        });
        path.shift(center);
        path
    }
}

impl Lower for ArcBetweenPoints {
    fn lower(self, ctx: &mut LowerContext<'_>) {
        VPath::from(self).lower(ctx);
    }
}

#[cfg(test)]
mod tests {
    use std::f64::consts::PI;

    use assert_float_eq::assert_float_absolute_eq;
    use glam::dvec3;
    use ranim_core::traits::{RotateTransform, ShiftTransform};

    use super::*;
    use crate::vitem::VItem;

    #[test]
    fn arcs_preserve_their_endpoints() {
        let arc = Arc::new(PI / 2.0, 2.0);
        assert_float_absolute_eq!(
            arc.start().distance_squared(dvec3(2.0, 0.0, 0.0)),
            0.0,
            1e-10
        );
        assert_float_absolute_eq!(arc.end().distance_squared(dvec3(0.0, 2.0, 0.0)), 0.0, 1e-10);

        let angle = PI * 2.0 / 3.0;
        let mut placed = VItem::from(Arc::new(angle, 2.0));
        placed
            .rotate_on_axis(DVec3::Z, PI / 2.0 - angle / 2.0)
            .shift(dvec3(2.0, 2.0, 0.0));
        assert!(placed.vpoints()[0].abs_diff_eq(dvec3(3.732050807568877, 3.0, 0.0), 1e-10));
        assert!(
            placed
                .vpoints()
                .last()
                .unwrap()
                .abs_diff_eq(dvec3(0.2679491924311228, 3.0, 0.0), 1e-10)
        );

        let arc = ArcBetweenPoints::new(dvec3(2.0, 0.0, 0.0), dvec3(0.0, 2.0, 0.0), PI / 2.0);
        assert_float_absolute_eq!(arc.center().distance_squared(DVec3::ZERO), 0.0, 1e-10);
        let item = VItem::from(arc);
        assert_float_absolute_eq!(
            item.vpoints()[0].distance_squared(dvec3(2.0, 0.0, 0.0)),
            0.0,
            1e-10
        );
        assert_float_absolute_eq!(
            item.vpoints()[item.vpoints().len() - 1].distance_squared(dvec3(0.0, 2.0, 0.0)),
            0.0,
            1e-10
        );
    }
}
