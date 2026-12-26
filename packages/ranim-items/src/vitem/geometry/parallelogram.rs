use ranim_core::{
    anchor::Aabb,
    glam::{DAffine3, DVec3},
    lower::{Lower, LowerContext},
    traits::{Alignable, ApplyTransform},
    utils::bezier::PathBuilder,
};

use crate::vitem::{
    VPath,
    geometry::{Polygon, Rectangle, Square},
};

/// A general affine parallelogram in local coordinates.
#[derive(Debug, Clone, PartialEq, ranim_macros::Interpolatable)]
pub struct Parallelogram {
    /// Local origin.
    pub origin: DVec3,
    /// Local edge vectors.
    pub axes: (DVec3, DVec3),
}

impl Parallelogram {
    /// Creates a parallelogram with a zero local origin.
    pub fn new(axes: (DVec3, DVec3)) -> Self {
        Self::from_origin_and_axes(DVec3::ZERO, axes)
    }

    /// Creates a parallelogram with an explicit local origin and edge vectors.
    pub fn from_origin_and_axes(origin: DVec3, axes: (DVec3, DVec3)) -> Self {
        Self { origin, axes }
    }

    /// Returns the four vertices in winding order.
    pub fn vertices(&self) -> [DVec3; 4] {
        let (u, v) = self.axes;
        [
            self.origin,
            self.origin + u,
            self.origin + u + v,
            self.origin + v,
        ]
    }
}

impl Aabb for Parallelogram {
    fn aabb(&self) -> Option<[DVec3; 2]> {
        self.vertices().aabb()
    }
}

impl Alignable for Parallelogram {
    fn is_aligned(&self, _other: &Self) -> bool {
        true
    }
    fn align_with(&mut self, _other: &mut Self) {}
}

impl<G: Into<DAffine3>> ApplyTransform<G> for Parallelogram {
    fn apply(&mut self, transform: G) -> &mut Self {
        let t = transform.into();
        self.origin = t.transform_point3(self.origin);
        self.axes.0 = t.transform_vector3(self.axes.0);
        self.axes.1 = t.transform_vector3(self.axes.1);
        self
    }
}

impl From<Rectangle> for Parallelogram {
    fn from(value: Rectangle) -> Self {
        let (w, h) = (value.size.x, value.size.y);
        Self {
            origin: DVec3::new(-w / 2.0, -h / 2.0, 0.0),
            axes: (DVec3::X * w, DVec3::Y * h),
        }
    }
}

impl From<Square> for Parallelogram {
    fn from(value: Square) -> Self {
        Parallelogram::from(Rectangle::from(value))
    }
}

impl From<Parallelogram> for Polygon {
    fn from(value: Parallelogram) -> Self {
        Polygon::new(value.vertices().to_vec())
    }
}

impl From<Parallelogram> for VPath {
    fn from(value: Parallelogram) -> Self {
        let (origin, (u, v)) = (value.origin, value.axes);
        VPath::from_vpoints(
            PathBuilder::new()
                .move_to(origin)
                .line_to(origin + u)
                .line_to(origin + u + v)
                .line_to(origin + v)
                .close_path()
                .vpoints()
                .to_vec(),
        )
    }
}

impl Lower for Parallelogram {
    fn lower(self, ctx: &mut LowerContext<'_>) {
        VPath::from(self).lower(ctx);
    }
}
