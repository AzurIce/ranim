use std::f64::consts::TAU;

use ranim_core::{
    components::vpoint::VPointVec,
    glam::{DVec2, DVec3},
    lower::{Lower, LowerContext},
    traits::{Aabb, Alignable},
};

use crate::vitem::{
    VPath,
    geometry::{Arc, Circle, Ellipse},
};

/// An elliptic arc centered at the origin in the XY plane.
#[derive(Debug, Clone, PartialEq, ranim_macros::Interpolatable)]
pub struct EllipticArc {
    /// Semi-axes in the x and y directions.
    pub radius: DVec2,
    /// Start angle in radians.
    pub start_angle: f64,
    /// Span angle in radians.
    pub angle: f64,
}

impl EllipticArc {
    /// Creates a new elliptic arc.
    pub fn new(start_angle: f64, angle: f64, radius: DVec2) -> Self {
        Self {
            radius,
            start_angle,
            angle,
        }
    }

    fn generate_vpoints(&self) -> Vec<DVec3> {
        const NUM_SEGMENTS: usize = 8;
        let len = 2 * NUM_SEGMENTS + 1;
        let DVec2 { x: rx, y: ry } = self.radius;
        let mut vpoints = (0..len)
            .map(|i| i as f64 / NUM_SEGMENTS as f64 / 2.0 * self.angle + self.start_angle)
            .map(|theta| {
                let (mut x, mut y) = (theta.cos(), theta.sin());
                if x.abs() < 1.8e-7 {
                    x = 0.0;
                }
                if y.abs() < 1.8e-7 {
                    y = 0.0;
                }
                DVec3::new(x * rx, y * ry, 0.0)
            })
            .collect::<Vec<_>>();

        let k = (self.angle / NUM_SEGMENTS as f64 / 2.0).cos();
        vpoints.iter_mut().skip(1).step_by(2).for_each(|p| *p /= k);
        vpoints
    }
}

impl From<Arc> for EllipticArc {
    fn from(value: Arc) -> Self {
        Self {
            radius: DVec2::splat(value.radius),
            start_angle: 0.0,
            angle: value.angle,
        }
    }
}

impl From<Circle> for EllipticArc {
    fn from(value: Circle) -> Self {
        Self {
            radius: DVec2::splat(value.radius),
            start_angle: 0.0,
            angle: TAU,
        }
    }
}

impl From<Ellipse> for EllipticArc {
    fn from(value: Ellipse) -> Self {
        Self {
            radius: value.radius,
            start_angle: 0.0,
            angle: TAU,
        }
    }
}

impl From<EllipticArc> for VPath {
    fn from(value: EllipticArc) -> Self {
        VPath::from_vpoints(value.generate_vpoints())
    }
}

impl Aabb for EllipticArc {
    fn aabb(&self) -> Option<[DVec3; 2]> {
        VPointVec(self.generate_vpoints()).aabb()
    }
}

impl Alignable for EllipticArc {
    fn is_aligned(&self, _other: &Self) -> bool {
        true
    }
    fn align_with(&mut self, _other: &mut Self) {}
}

impl Lower for EllipticArc {
    fn lower(self, ctx: &mut LowerContext<'_>) {
        VPath::from(self).lower(ctx);
    }
}
