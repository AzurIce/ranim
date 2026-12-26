use ranim_core::{
    glam::DVec3,
    lower::{Lower, LowerContext},
    traits::{Aabb, Alignable, ApplyTransform, Locate},
};
use ranim_macros::Interpolatable;

use crate::vitem::VPath;

/// A line segment.
#[derive(Debug, Clone, PartialEq, Interpolatable)]
pub struct Line {
    /// The start and end points of the line.
    pub points: [DVec3; 2],
    /// The distance two endpoints extends or shrinks from its original position.
    /// Positive value means extension and negative value means shrinking.
    pub extrude: [f64; 2],
}

impl Line {
    /// Creates a new line segment with the given start and end points.
    pub fn new(start: DVec3, end: DVec3) -> Self {
        Self {
            points: [start, end],
            extrude: [0., 0.],
        }
    }

    /// Inverts the direction of the line segment.
    pub fn invert(&mut self) -> &mut Self {
        self.points.reverse();
        self.extrude.reverse();
        self
    }

    /// Returns the start and end points of the line segment considering the extrusion distance.
    pub fn points_with_extrude(&self) -> [DVec3; 2] {
        let [p1, p2] = self.points;
        let [ext1, ext2] = self.extrude;
        let d = (p2 - p1).normalize();
        [p1 - d * ext1, p2 + d * ext2]
    }
}

impl Locate<Line> for f64 {
    fn locate(&self, target: &Line) -> Option<DVec3> {
        let [p1, p2] = target.points;
        Some(p1.lerp(p2, *self))
    }
}

impl Aabb for Line {
    fn aabb(&self) -> Option<[DVec3; 2]> {
        self.points_with_extrude().aabb()
    }
}

impl Alignable for Line {
    fn is_aligned(&self, _other: &Self) -> bool {
        true
    }
    fn align_with(&mut self, _other: &mut Self) {}
}

impl<G: Into<ranim_core::glam::DAffine3>> ApplyTransform<G> for Line {
    fn apply(&mut self, transform: G) -> &mut Self {
        let transform = transform.into();
        let direction = (self.points[1] - self.points[0]).try_normalize();
        self.points.apply(transform);
        if let Some(direction) = direction {
            let length_scale = transform.transform_vector3(direction).length();
            self.extrude.iter_mut().for_each(|e| *e *= length_scale);
        }
        self
    }
}

impl From<Line> for VPath {
    fn from(value: Line) -> Self {
        let [p1, p2] = value.points_with_extrude();
        VPath::from_vpoints(vec![p1, (p1 + p2) / 2., p2])
    }
}

impl Lower for Line {
    fn lower(self, ctx: &mut LowerContext<'_>) {
        VPath::from(self).lower(ctx);
    }
}
