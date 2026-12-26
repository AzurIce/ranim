use std::f64::consts::PI;

use glam::DVec3;
use ranim_core::{
    anchor::Aabb,
    glam,
    lower::{Lower, LowerContext},
    traits::Alignable,
};

use crate::vitem::VPath;

use super::Arc;

/// A circle centered at the origin in the XY plane.
#[derive(Clone, Debug, PartialEq, ranim_macros::Interpolatable)]
pub struct Circle {
    /// Radius.
    pub radius: f64,
}

impl Circle {
    /// Creates a circle with the given radius.
    pub fn new(radius: f64) -> Self {
        Self { radius }
    }

    /// Scales the intrinsic radius.
    pub fn scale(&mut self, scale: f64) -> &mut Self {
        self.radius *= scale;
        self
    }
}

impl Aabb for Circle {
    fn aabb(&self) -> Option<[DVec3; 2]> {
        let r = DVec3::new(self.radius, self.radius, 0.0);
        [-r, r].aabb()
    }
}

impl Alignable for Circle {
    fn is_aligned(&self, _other: &Self) -> bool {
        true
    }
    fn align_with(&mut self, _other: &mut Self) {}
}

impl From<Circle> for Arc {
    fn from(value: Circle) -> Self {
        Self {
            radius: value.radius,
            angle: 2.0 * PI,
        }
    }
}

impl From<Circle> for VPath {
    fn from(value: Circle) -> Self {
        Arc::from(value).into()
    }
}

impl Lower for Circle {
    fn lower(self, ctx: &mut LowerContext<'_>) {
        VPath::from(self).lower(ctx);
    }
}
