use ranim_core::{
    glam::{DVec2, DVec3},
    lower::{Lower, LowerContext},
    traits::{Aabb, Alignable},
};

use crate::vitem::{
    VPath,
    geometry::{Circle, EllipticArc},
};

/// An ellipse centered at the origin in the XY plane.
#[derive(Clone, Debug, PartialEq, ranim_macros::Interpolatable)]
pub struct Ellipse {
    /// Semi-axes in the x and y directions.
    pub radius: DVec2,
}

impl Ellipse {
    /// Creates a new ellipse.
    pub fn new(radius: DVec2) -> Self {
        Self { radius }
    }
}

impl From<Circle> for Ellipse {
    fn from(value: Circle) -> Self {
        Self {
            radius: DVec2::splat(value.radius),
        }
    }
}

impl From<Ellipse> for VPath {
    fn from(value: Ellipse) -> Self {
        EllipticArc::from(value).into()
    }
}

impl Aabb for Ellipse {
    fn aabb(&self) -> Option<[DVec3; 2]> {
        let r = self.radius.extend(0.0);
        [-r, r].aabb()
    }
}

impl Alignable for Ellipse {
    fn is_aligned(&self, _other: &Self) -> bool {
        true
    }
    fn align_with(&mut self, _other: &mut Self) {}
}

impl Lower for Ellipse {
    fn lower(self, ctx: &mut LowerContext<'_>) {
        VPath::from(self).lower(ctx);
    }
}
