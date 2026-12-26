use std::f64::consts::{PI, TAU};

use itertools::Itertools;
use ranim_core::{
    anchor::Aabb,
    glam::{DVec2, DVec3},
    lower::{Lower, LowerContext},
    traits::{Alignable, ApplyTransform},
};

use crate::vitem::{VPath, geometry::Circle};

/// A square centered at the origin in the XY plane.
#[derive(Clone, Debug, PartialEq, ranim_macros::Interpolatable)]
pub struct Square {
    /// Side length of the square.
    pub size: f64,
}

impl Square {
    /// Creates a square with the given side length.
    pub fn new(size: f64) -> Self {
        Self { size }
    }

    /// Scales the intrinsic square size.
    pub fn scale(&mut self, scale: f64) -> &mut Self {
        self.size *= scale;
        self
    }
}

impl Aabb for Square {
    fn aabb(&self) -> Option<[DVec3; 2]> {
        let h = self.size / 2.0;
        [DVec3::new(-h, -h, 0.0), DVec3::new(h, h, 0.0)].aabb()
    }
}

impl Alignable for Square {
    fn is_aligned(&self, _other: &Self) -> bool {
        true
    }
    fn align_with(&mut self, _other: &mut Self) {}
}

impl From<Square> for Rectangle {
    fn from(value: Square) -> Self {
        Rectangle {
            size: DVec2::splat(value.size),
        }
    }
}

impl From<Square> for RegularPolygon {
    fn from(value: Square) -> Self {
        RegularPolygon::new(4, value.size / 2.0 * 2.0f64.sqrt())
    }
}

impl From<Square> for Polygon {
    fn from(value: Square) -> Self {
        Rectangle::from(value).into()
    }
}

impl From<Square> for VPath {
    fn from(value: Square) -> Self {
        Rectangle::from(value).into()
    }
}

impl Lower for Square {
    fn lower(self, ctx: &mut LowerContext<'_>) {
        VPath::from(self).lower(ctx);
    }
}

/// A rectangle centered at the origin in the XY plane.
#[derive(Clone, Debug, PartialEq, ranim_macros::Interpolatable)]
pub struct Rectangle {
    /// Width and height of the rectangle.
    pub size: DVec2,
}

impl Rectangle {
    /// Creates a rectangle with the given width and height.
    pub fn new(width: f64, height: f64) -> Self {
        Self {
            size: DVec2::new(width, height),
        }
    }

    /// Width of the rectangle.
    pub fn width(&self) -> f64 {
        self.size.x.abs()
    }

    /// Height of the rectangle.
    pub fn height(&self) -> f64 {
        self.size.y.abs()
    }

    /// Edits the intrinsic dimensions along the canonical X/Y axes.
    pub fn scale_axes(&mut self, scale: DVec2) -> &mut Self {
        self.size *= scale;
        self
    }
}

impl Aabb for Rectangle {
    fn aabb(&self) -> Option<[DVec3; 2]> {
        let h = self.size / 2.0;
        [h.extend(0.0), (-h).extend(0.0)].aabb()
    }
}

impl Alignable for Rectangle {
    fn align_with(&mut self, _other: &mut Self) {}
    fn is_aligned(&self, _other: &Self) -> bool {
        true
    }
}

impl From<Rectangle> for Polygon {
    fn from(value: Rectangle) -> Self {
        let h = value.size / 2.0;
        Self {
            points: vec![
                DVec3::new(-h.x, -h.y, 0.0),
                DVec3::new(h.x, -h.y, 0.0),
                DVec3::new(h.x, h.y, 0.0),
                DVec3::new(-h.x, h.y, 0.0),
            ],
        }
    }
}

impl From<Rectangle> for VPath {
    fn from(value: Rectangle) -> Self {
        Polygon::from(value).into()
    }
}

impl Lower for Rectangle {
    fn lower(self, ctx: &mut LowerContext<'_>) {
        VPath::from(self).lower(ctx);
    }
}

/// A polygon defined by its ordered vertices.
#[derive(Clone, Debug, PartialEq, ranim_macros::Interpolatable)]
pub struct Polygon {
    /// Ordered vertices of the polygon.
    pub points: Vec<DVec3>,
}

impl Polygon {
    /// Creates a polygon from the given vertices.
    pub fn new(points: Vec<DVec3>) -> Self {
        Self { points }
    }
}

impl Aabb for Polygon {
    fn aabb(&self) -> Option<[DVec3; 2]> {
        self.points.aabb()
    }
}

impl<G: Into<ranim_core::glam::DAffine3>> ApplyTransform<G> for Polygon {
    fn apply(&mut self, transform: G) -> &mut Self {
        self.points.apply(transform.into());
        self
    }
}

impl Alignable for Polygon {
    fn is_aligned(&self, other: &Self) -> bool {
        self.points.len() == other.points.len()
    }
    fn align_with(&mut self, other: &mut Self) {
        if self.points.len() > other.points.len() {
            return other.align_with(self);
        }
        self.points
            .resize(other.points.len(), *self.points.last().unwrap());
    }
}

impl From<Polygon> for VPath {
    fn from(value: Polygon) -> Self {
        let mut points = value.points;
        assert!(points.len() > 2);
        points.push(points[0]);
        let handles = points
            .iter()
            .tuple_windows()
            .map(|(&a, &b)| 0.5 * (a + b))
            .collect::<Vec<_>>();
        let vpoints: Vec<DVec3> = points.into_iter().interleave(handles).collect();
        VPath::from_vpoints(vpoints)
    }
}

impl Lower for Polygon {
    fn lower(self, ctx: &mut LowerContext<'_>) {
        VPath::from(self).lower(ctx);
    }
}

/// A regular polygon centered at the origin in the XY plane.
#[derive(Debug, Clone, PartialEq, ranim_macros::Interpolatable)]
pub struct RegularPolygon {
    /// Number of sides (at least 3).
    pub sides: usize,
    /// Circumradius.
    pub radius: f64,
}

impl Alignable for RegularPolygon {
    fn is_aligned(&self, _other: &Self) -> bool {
        true
    }
    fn align_with(&mut self, _other: &mut Self) {}
}

impl RegularPolygon {
    /// Creates a regular polygon with `sides` sides and circumradius `radius`.
    pub fn new(sides: usize, radius: f64) -> Self {
        assert!(sides >= 3);
        Self { sides, radius }
    }

    /// Vertices of the regular polygon in counter-clockwise order.
    pub fn points(&self) -> Vec<DVec3> {
        (0..self.sides)
            .map(|i| {
                let a = TAU * i as f64 / self.sides as f64;
                DVec3::new(a.cos() * self.radius, a.sin() * self.radius, 0.0)
            })
            .collect()
    }

    /// Circumscribed circle of this regular polygon.
    pub fn outer_circle(&self) -> Circle {
        Circle::new(self.radius)
    }

    /// Inscribed circle of this regular polygon.
    pub fn inner_circle(&self) -> Circle {
        Circle::new(self.radius * (PI / self.sides as f64).cos())
    }
}

impl Aabb for RegularPolygon {
    fn aabb(&self) -> Option<[DVec3; 2]> {
        self.points().aabb()
    }
}

impl From<RegularPolygon> for Polygon {
    fn from(value: RegularPolygon) -> Self {
        Polygon::new(value.points())
    }
}

impl From<RegularPolygon> for VPath {
    fn from(value: RegularPolygon) -> Self {
        Polygon::from(value).into()
    }
}

impl Lower for RegularPolygon {
    fn lower(self, ctx: &mut LowerContext<'_>) {
        VPath::from(self).lower(ctx);
    }
}
