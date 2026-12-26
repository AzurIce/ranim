/// Transform related things
pub mod transform;

pub use crate::anchor::{Aabb, AabbPoint, Locate};
pub use transform::{
    ApplyTransform, Diag, NotSimilarity, Rigid, RotateTransform, ScaleHint, ScaleTransform,
    ScaleTransformExt, ScaleTransformStrokeExt, ShiftTransform, ShiftTransformExt, Similarity,
    TransformGroup, Translation, UniformScaleTransform,
};

use std::ops::Range;

use color::{AlphaColor, ColorSpace, OpaqueColor, Srgb};
use glam::{
    DAffine2, DAffine3, DMat3, DMat4, DQuat, DVec2, DVec3, Mat4, USizeVec3, Vec3, Vec3Swizzles,
    Vec4, dvec3,
};
use num::complex::Complex64;

use crate::{
    components::width::{StrokeWidthUnit, Width},
    utils::resize_preserving_order_with_repeated_indices,
};

// MARK: With
/// A trait for mutating a value in place.
///
/// This trait is automatically implemented for `T`.
///
/// # Example
/// ```ignore
/// use ranim::prelude::*;
///
/// let mut a = 1;
/// a = a.with(|x| *x = 2);
/// assert_eq!(a, 2);
/// ```
pub trait With {
    /// Mutating a value in place
    fn with(mut self, f: impl Fn(&mut Self)) -> Self
    where
        Self: Sized,
    {
        f(&mut self);
        self
    }
}

impl<T> With for T {}

/// A trait for discarding a value.
///
/// It is useful when you want a short closure:
/// ```ignore
/// let x = Square::new(1.0).with(|x| {
///     x.set_color(manim::BLUE_C);
/// });
/// let x = Square::new(1.0).with(|x|
///     x.set_color(manim::BLUE_C).discard()
/// );
/// ```
pub trait Discard {
    /// Simply returns `()`
    fn discard(&self) {}
}

impl<T> Discard for T {}

// MARK: Interpolatable
/// A trait for interpolating to values
///
/// It uses the reference of two values and produce an owned interpolated value.
pub trait Interpolatable {
    /// Lerping between values
    fn lerp(&self, target: &Self, t: f64) -> Self;
}

macro_rules! impl_interpolatable_for_int {
    ($($t:ty),*) => {
        $(
            impl Interpolatable for $t {
                fn lerp(&self, target: &Self, t: f64) -> Self {
                    (*self as f64).lerp(&(*target as f64), t) as $t
                }
            }
        )*
    };
}

impl_interpolatable_for_int!(
    u8, u16, u32, u64, u128, usize, i8, i16, i32, i64, i128, isize
);

impl Interpolatable for f32 {
    fn lerp(&self, target: &Self, t: f64) -> Self {
        self + (target - self) * t as f32
    }
}

impl Interpolatable for f64 {
    fn lerp(&self, target: &Self, t: f64) -> Self {
        self + (target - self) * t
    }
}

impl Interpolatable for DVec3 {
    fn lerp(&self, target: &Self, t: f64) -> Self {
        self + (target - self) * t
    }
}

impl Interpolatable for Vec3 {
    fn lerp(&self, target: &Self, t: f64) -> Self {
        self + (target - self) * t as f32
    }
}

impl Interpolatable for Vec4 {
    fn lerp(&self, target: &Self, t: f64) -> Self {
        self + (target - self) * t as f32
    }
}

impl Interpolatable for DVec2 {
    fn lerp(&self, target: &Self, t: f64) -> Self {
        self + (target - self) * t
    }
}

impl Interpolatable for DQuat {
    fn lerp(&self, target: &Self, t: f64) -> Self {
        self.slerp(*target, t)
    }
}

impl<CS: ColorSpace> Interpolatable for AlphaColor<CS> {
    fn lerp(&self, target: &Self, t: f64) -> Self {
        // TODO: figure out to use `lerp_rect` or `lerp`
        AlphaColor::lerp_rect(*self, *target, t as f32)
    }
}

impl<CS: ColorSpace> Interpolatable for OpaqueColor<CS> {
    fn lerp(&self, target: &Self, t: f64) -> Self {
        // TODO: figure out to use `lerp_rect` or `lerp`
        OpaqueColor::lerp_rect(*self, *target, t as f32)
    }
}

impl Interpolatable for DMat4 {
    fn lerp(&self, target: &Self, t: f64) -> Self {
        let mut result = DMat4::ZERO;
        for i in 0..4 {
            for j in 0..4 {
                result.col_mut(i)[j] = self.col(i)[j].lerp(&target.col(i)[j], t);
            }
        }
        result
    }
}

impl Interpolatable for DAffine3 {
    fn lerp(&self, target: &Self, t: f64) -> Self {
        // Component-wise lerp of `matrix3` + `translation` is trivially closed
        // within affine transforms (no homogeneous bottom row to preserve).
        Self {
            matrix3: DMat3::from_cols(
                self.matrix3.x_axis.lerp(target.matrix3.x_axis, t),
                self.matrix3.y_axis.lerp(target.matrix3.y_axis, t),
                self.matrix3.z_axis.lerp(target.matrix3.z_axis, t),
            ),
            translation: self.translation.lerp(target.translation, t),
        }
    }
}

impl Interpolatable for Mat4 {
    fn lerp(&self, other: &Self, t: f64) -> Self {
        let t = t as f32;
        let mut result = Mat4::ZERO;
        for i in 0..4 {
            for j in 0..4 {
                result.col_mut(i)[j] = self.col(i)[j] + (other.col(i)[j] - self.col(i)[j]) * t;
            }
        }
        result
    }
}

impl<T: Interpolatable> Interpolatable for Vec<T> {
    fn lerp(&self, target: &Self, t: f64) -> Self {
        self.iter().zip(target).map(|(a, b)| a.lerp(b, t)).collect()
    }
}

impl<T: Interpolatable, const N: usize> Interpolatable for [T; N] {
    fn lerp(&self, target: &Self, t: f64) -> Self {
        core::array::from_fn(|i| self[i].lerp(&target[i], t))
    }
}

macro_rules! impl_interpolatable_tuple {
    ($(($T:ident, $s:ident)),*) => {
        impl<$($T: Interpolatable),*> Interpolatable for ($($T,)*) {
            #[allow(non_snake_case)]
            fn lerp(&self, target: &Self, t: f64) -> Self {
                let ($($s,)*) = self;
                let ($($T,)*) = target;
                ($($s.lerp($T, t),)*)
            }
        }
    }
}
variadics_please::all_tuples!(impl_interpolatable_tuple, 1, 12, T, S);

impl<T: Opacity + Alignable + Clone> Alignable for Vec<T> {
    fn is_aligned(&self, other: &Self) -> bool {
        self.len() == other.len() && self.iter().zip(other).all(|(a, b)| a.is_aligned(b))
    }
    fn align_with(&mut self, other: &mut Self) {
        let len = self.len().max(other.len());

        let transparent_repeated = |items: &mut Vec<T>, repeat_idxs: Vec<usize>| {
            for idx in repeat_idxs {
                items[idx].set_opacity(0.0);
            }
        };
        if self.len() != len {
            let (mut items, idxs) = resize_preserving_order_with_repeated_indices(self, len);
            transparent_repeated(&mut items, idxs);
            *self = items;
        }
        if other.len() != len {
            let (mut items, idxs) = resize_preserving_order_with_repeated_indices(other, len);
            transparent_repeated(&mut items, idxs);
            *other = items;
        }
        self.iter_mut()
            .zip(other)
            .for_each(|(a, b)| a.align_with(b));
    }
}

// MARK: Alignable
/// A trait for aligning two items
///
/// Alignment is actually the meaning of preparation for interpolation.
///
/// For example, if we want to interpolate two VItems, we need to
/// align all their inner components like `ComponentVec<VPoint>` to the same length.
pub trait Alignable: Clone {
    /// Checking if two items are aligned
    fn is_aligned(&self, other: &Self) -> bool;
    /// Aligning two items
    fn align_with(&mut self, other: &mut Self);
}

impl Alignable for DVec3 {
    fn align_with(&mut self, _other: &mut Self) {}
    fn is_aligned(&self, _other: &Self) -> bool {
        true
    }
}

// MARK: Opacity
/// A trait for items with opacity
pub trait Opacity {
    /// Setting opacity of an item
    fn set_opacity(&mut self, opacity: f32) -> &mut Self;
}

impl<T: Opacity, I> Opacity for I
where
    for<'a> &'a mut I: IntoIterator<Item = &'a mut T>,
{
    fn set_opacity(&mut self, opacity: f32) -> &mut Self {
        self.into_iter().for_each(|x: &mut T| {
            x.set_opacity(opacity);
        });
        self
    }
}

// MARK: Partial
/// A trait for items that can be displayed partially
pub trait Partial {
    /// Getting a partial item
    fn get_partial(&self, range: Range<f64>) -> Self;
    /// Getting a partial item closed
    fn get_partial_closed(&self, range: Range<f64>) -> Self;
}

// MARK: Empty
/// A trait for items that can be empty
pub trait Empty {
    /// Getting an empty item
    fn empty() -> Self;
}

// MARK: FillColor
/// A trait for items that have fill color
pub trait FillColor {
    /// Getting fill color of an item
    fn fill_color(&self) -> AlphaColor<Srgb>;
    /// Setting fill opacity of an item
    fn set_fill_opacity(&mut self, opacity: f32) -> &mut Self;
    /// Setting fill color(rgba) of an item
    fn set_fill_color(&mut self, color: AlphaColor<Srgb>) -> &mut Self;
}

impl<T: FillColor> FillColor for [T] {
    fn fill_color(&self) -> color::AlphaColor<color::Srgb> {
        self[0].fill_color()
    }
    fn set_fill_color(&mut self, color: color::AlphaColor<color::Srgb>) -> &mut Self {
        self.iter_mut()
            .for_each(|x| x.set_fill_color(color).discard());
        self
    }
    fn set_fill_opacity(&mut self, opacity: f32) -> &mut Self {
        self.iter_mut()
            .for_each(|x| x.set_fill_opacity(opacity).discard());
        self
    }
}

// MARK: StrokeColor
/// A trait for items that have stroke color
pub trait StrokeColor {
    /// Getting stroke color of an item
    fn stroke_color(&self) -> AlphaColor<Srgb>;
    /// Setting stroke opacity of an item
    fn set_stroke_opacity(&mut self, opacity: f32) -> &mut Self;
    /// Setting stroke color(rgba) of an item
    fn set_stroke_color(&mut self, color: AlphaColor<Srgb>) -> &mut Self;
}

impl<T: StrokeColor> StrokeColor for [T] {
    fn stroke_color(&self) -> AlphaColor<Srgb> {
        self[0].stroke_color()
    }
    fn set_stroke_color(&mut self, color: color::AlphaColor<color::Srgb>) -> &mut Self {
        self.iter_mut().for_each(|x| {
            x.set_stroke_color(color);
        });
        self
    }
    fn set_stroke_opacity(&mut self, opacity: f32) -> &mut Self {
        self.iter_mut().for_each(|x| {
            x.set_stroke_opacity(opacity);
        });
        self
    }
}

// MARK: StrokeWidth
/// A trait for items have stroke width
pub trait StrokeWidth {
    // TODO: Make this better
    /// Get the stroke width
    fn stroke_width(&self) -> f32;
    /// Applying stroke width function to an item
    fn apply_stroke_func(&mut self, f: impl for<'a> Fn(&'a mut [Width])) -> &mut Self;
    /// Setting stroke width of an item
    fn set_stroke_width(&mut self, width: f32) -> &mut Self {
        self.apply_stroke_func(|widths| widths.fill(width.into()))
    }
    /// Get the unit used to interpret this item's stroke width values.
    fn stroke_width_unit(&self) -> StrokeWidthUnit {
        StrokeWidthUnit::World
    }
    /// Set the unit used to interpret this item's stroke width values.
    fn set_stroke_width_unit(&mut self, _unit: StrokeWidthUnit) -> &mut Self {
        self
    }
    /// Set the stroke width in screen pixels (`StrokeWidthUnit::Pixels`).
    fn set_stroke_width_px(&mut self, width_px: f32) -> &mut Self {
        self.set_stroke_width_unit(StrokeWidthUnit::Pixels)
            .set_stroke_width(width_px)
    }
}

impl<T: StrokeWidth> StrokeWidth for [T] {
    fn stroke_width(&self) -> f32 {
        self[0].stroke_width()
    }
    fn apply_stroke_func(
        &mut self,
        f: impl for<'a> Fn(&'a mut [crate::components::width::Width]),
    ) -> &mut Self {
        self.iter_mut().for_each(|x| {
            x.apply_stroke_func(&f);
        });
        self
    }
    fn stroke_width_unit(&self) -> StrokeWidthUnit {
        self.first()
            .map_or(StrokeWidthUnit::World, StrokeWidth::stroke_width_unit)
    }
    fn set_stroke_width_unit(&mut self, unit: StrokeWidthUnit) -> &mut Self {
        self.iter_mut().for_each(|x| {
            x.set_stroke_width_unit(unit);
        });
        self
    }
}

// MARK: Color
/// A trait for items that have both fill color and stroke color
///
/// This trait is auto implemented for items that implement [`FillColor`] and [`StrokeColor`].
pub trait Color: FillColor + StrokeColor {
    /// Setting color(rgba) of an item
    fn set_color(&mut self, color: AlphaColor<Srgb>) -> &mut Self {
        self.set_fill_color(color);
        self.set_stroke_color(color);
        self
    }
}

impl<T: FillColor + StrokeColor + ?Sized> Color for T {}

// MARK: PointsFunc
/// A trait for items that can apply points function.
pub trait PointsFunc {
    /// Applying points function to an item
    fn apply_points_func(&mut self, f: impl for<'a> Fn(&'a mut [DVec3])) -> &mut Self;

    /// Applying affine transform in xy plane to an item
    fn apply_affine2(&mut self, affine: DAffine2) -> &mut Self {
        self.apply_point_func(|p| {
            let transformed = affine.transform_point2(p.xy());
            p.x = transformed.x;
            p.y = transformed.y;
        });
        self
    }

    /// Applying affine transform to an item
    fn apply_affine3(&mut self, affine: DAffine3) -> &mut Self {
        self.apply_point_func(|p| *p = affine.transform_point3(*p));
        self
    }

    /// Applying point function to an item
    fn apply_point_func(&mut self, f: impl Fn(&mut DVec3)) -> &mut Self {
        self.apply_points_func(|points| {
            points.iter_mut().for_each(&f);
        });
        self
    }
    /// Applying point function to an item
    fn apply_point_map(&mut self, f: impl Fn(DVec3) -> DVec3) -> &mut Self {
        self.apply_points_func(|points| {
            points.iter_mut().for_each(|p| *p = f(*p));
        });
        self
    }

    /// Applying complex function to an item.
    ///
    /// The point's x and y coordinates will be used as real and imaginary parts of a complex number.
    fn apply_complex_func(&mut self, f: impl Fn(&mut Complex64)) -> &mut Self {
        self.apply_point_func(|p| {
            let mut c = Complex64::new(p.x, p.y);
            f(&mut c);
            p.x = c.re;
            p.y = c.im;
        });
        self
    }
    /// Applying complex function to an item.
    ///
    /// The point's x and y coordinates will be used as real and imaginary parts of a complex number.
    fn apply_complex_map(&mut self, f: impl Fn(Complex64) -> Complex64) -> &mut Self {
        self.apply_complex_func(|p| {
            *p = f(*p);
        });
        self
    }
}

impl PointsFunc for DVec3 {
    fn apply_points_func(&mut self, f: impl for<'a> Fn(&'a mut [DVec3])) -> &mut Self {
        f(std::slice::from_mut(self));
        self
    }
}

impl<T: PointsFunc> PointsFunc for [T] {
    fn apply_points_func(&mut self, f: impl for<'a> Fn(&'a mut [DVec3])) -> &mut Self {
        self.iter_mut()
            .for_each(|x| x.apply_points_func(&f).discard());
        self
    }
}

// MARK: Align
/// Align a slice of items
pub trait AlignSlice<T: ShiftTransformExt>: AsMut<[T]> {
    /// Align items' anchors in a given axis, based on the first item.
    fn align_anchor<A>(&mut self, axis: DVec3, anchor: A) -> &mut Self
    where
        A: Locate<T> + Clone,
    {
        let Some(dir) = axis.try_normalize() else {
            return self;
        };
        let Some(point) = self.as_mut().iter().find_map(|x| anchor.locate(x)) else {
            return self;
        };

        self.as_mut().iter_mut().for_each(|x| {
            let Some(p) = anchor.locate(x) else {
                return;
            };

            let v = p - point;
            let proj = dir * v.dot(dir);
            let closest = point + proj;
            let displacement = closest - p;
            x.shift(displacement);
        });
        self
    }
    /// Align items' centers in a given axis, based on the first item.
    fn align(&mut self, axis: DVec3) -> &mut Self
    where
        T: Aabb,
    {
        self.align_anchor(axis, AabbPoint::CENTER)
    }
}

// MARK: Arrange
/// A trait for arranging operations.
pub trait ArrangeSlice<T: ShiftTransformExt>: AsMut<[T]> {
    /// Arrange the items by a given function.
    ///
    /// The `pos_func` takes index as input and output the center position.
    fn arrange_with(&mut self, pos_func: impl Fn(usize) -> DVec3)
    where
        AabbPoint: Locate<T>,
    {
        self.as_mut().iter_mut().enumerate().for_each(|(i, x)| {
            x.move_to(pos_func(i));
        });
    }
    /// Arrange the items in a col
    fn arrange_in_y(&mut self, gap: f64)
    where
        T: Aabb,
        AabbPoint: Locate<T>,
    {
        let Some(mut bbox) = self.as_mut().iter().find_map(Aabb::aabb) else {
            return;
        };

        self.as_mut().iter_mut().for_each(|x| {
            x.move_next_to_padded(bbox.as_slice(), AabbPoint(DVec3::Y), gap);
            if let Some(next_bbox) = x.aabb() {
                bbox = next_bbox;
            }
        });
    }
    /// Arrange the items in a grid.
    fn arrange_in_grid(&mut self, cell_cnt: USizeVec3, cell_size: DVec3, gap: DVec3) -> &mut Self
    where
        AabbPoint: Locate<T>,
    {
        // x -> y -> z
        let pos_func = |idx: usize| {
            let x = idx % cell_cnt.x;
            let temp = idx / cell_cnt.x;

            let y = temp % cell_cnt.y;
            let z = temp / cell_cnt.y;
            dvec3(x as f64, y as f64, z as f64) * cell_size
                + gap * dvec3(x as f64, y as f64, z as f64)
        };
        self.arrange_with(pos_func);
        self
    }
    /// Arrange the items in a grid with given number of columns.
    ///
    /// The `pos_func` takes row and column index as input and output the center position.
    fn arrange_in_cols_with(&mut self, ncols: usize, pos_func: impl Fn(usize, usize) -> DVec3)
    where
        AabbPoint: Locate<T>,
    {
        let pos_func = |idx: usize| {
            let row = idx / ncols;
            let col = idx % ncols;
            pos_func(row, col)
        };
        self.arrange_with(pos_func);
    }
    /// Arrange the items in a grid with given number of rows.
    ///
    /// The `pos_func` takes row and column index as input and output the center position.
    fn arrange_in_rows_with(&mut self, nrows: usize, pos_func: impl Fn(usize, usize) -> DVec3)
    where
        AabbPoint: Locate<T>,
    {
        let ncols = self.as_mut().len().div_ceil(nrows);
        self.arrange_in_cols_with(ncols, pos_func);
    }
}

impl<T: ShiftTransformExt, E: AsMut<[T]>> ArrangeSlice<T> for E {}
