use std::fmt::Debug;

use derive_more::{Deref, DerefMut};
use glam::DAffine3;
use smallvec::{SmallVec, smallvec};

use crate::{
    traits::{Alignable, ApplyTransform, Interpolatable, Partial},
    utils::{math::interpolate_usize, resize_preserving_order},
};

/// A collection of pointwise data backed by `SmallVec<[T; 1]>`.
///
/// Storing a single uniform value (`len == 1`) stays inline on the stack with
/// zero heap allocation, while multi-point gradients or vertex arrays spill to
/// the heap only when `len > 1`.
#[derive(Debug, PartialEq, Eq, Deref, DerefMut)]
pub struct PointVec<T>(pub SmallVec<[T; 1]>);

impl<T> Default for PointVec<T> {
    fn default() -> Self {
        Self(SmallVec::new())
    }
}

impl<T> PointVec<T> {
    /// Construct a single-element uniform [`PointVec`] inline on the stack (zero heap allocation).
    pub fn uniform(value: T) -> Self {
        Self(smallvec![value])
    }

    /// Replace this collection with a single inline uniform value, releasing any spilled heap buffer.
    pub fn set_uniform(&mut self, value: T) {
        *self = Self(smallvec![value]);
    }

    /// Returns `true` when this [`PointVec`] stores a single uniform value (`len == 1`).
    pub fn is_uniform(&self) -> bool {
        self.0.len() == 1
    }
}

impl<T> From<SmallVec<[T; 1]>> for PointVec<T> {
    fn from(values: SmallVec<[T; 1]>) -> Self {
        Self(values)
    }
}

impl<T> From<Vec<T>> for PointVec<T> {
    fn from(values: Vec<T>) -> Self {
        Self(SmallVec::from_vec(values))
    }
}

impl<T> From<T> for PointVec<T> {
    fn from(value: T) -> Self {
        Self::uniform(value)
    }
}

impl<T> FromIterator<T> for PointVec<T> {
    fn from_iter<I: IntoIterator<Item = T>>(iter: I) -> Self {
        Self(iter.into_iter().collect())
    }
}

impl<T> IntoIterator for PointVec<T> {
    type Item = T;
    type IntoIter = smallvec::IntoIter<[T; 1]>;

    fn into_iter(self) -> Self::IntoIter {
        self.0.into_iter()
    }
}

impl<'a, T> IntoIterator for &'a PointVec<T> {
    type Item = &'a T;
    type IntoIter = std::slice::Iter<'a, T>;

    fn into_iter(self) -> Self::IntoIter {
        self.0.iter()
    }
}

impl<'a, T> IntoIterator for &'a mut PointVec<T> {
    type Item = &'a mut T;
    type IntoIter = std::slice::IterMut<'a, T>;

    fn into_iter(self) -> Self::IntoIter {
        self.0.iter_mut()
    }
}

impl<T: Copy + Default> PointVec<T> {
    /// Expand this [`PointVec`] into a contiguous `Vec<T>` of length `len` for GPU upload.
    ///
    /// - `len == 0`: returns an empty vector.
    /// - Empty `self`: fills with `T::default()`.
    /// - `self.len() == 1`: repeats the single inline value `len` times.
    /// - `self.len() == len`: copies directly.
    /// - Otherwise: resamples while preserving order.
    pub fn expand_to_len(&self, len: usize) -> Vec<T> {
        let mut out = Vec::with_capacity(len);
        self.write_to_vec(len, &mut out);
        out
    }

    /// Append `len` expanded elements directly into `out`, avoiding a temporary allocation.
    pub fn write_to_vec(&self, len: usize, out: &mut Vec<T>) {
        if len == 0 {
            return;
        }
        match self.0.len() {
            0 => out.extend(std::iter::repeat_n(T::default(), len)),
            1 => out.extend(std::iter::repeat_n(self.0[0], len)),
            n if n == len => out.extend_from_slice(&self.0),
            src_len => out.extend((0..len).map(|i| self.0[i * src_len / len])),
        }
    }
}

fn resize_smallvec_preserving_order<T: Component>(sv: &mut SmallVec<[T; 1]>, target_len: usize) {
    if sv.len() == target_len {
        return;
    }
    if target_len == 0 {
        sv.clear();
        return;
    }
    if sv.is_empty() {
        sv.resize(target_len, T::default());
        return;
    }
    if sv.len() == 1 {
        let v = sv[0].clone();
        *sv = SmallVec::from_elem(v, target_len);
        return;
    }
    *sv = SmallVec::from_vec(resize_preserving_order(sv, target_len));
}

impl<T: Component> PointVec<T> {
    /// Align `self` and `other` to an explicit `target_len`.
    ///
    /// When both sides are single-element uniform values (`len == 1`), both stay
    /// inline at `len == 1` without unnecessary expansion.
    pub fn align_to_len(&mut self, other: &mut Self, target_len: usize) {
        if self.len() == 1 && other.len() == 1 {
            return;
        }
        resize_smallvec_preserving_order(&mut self.0, target_len);
        resize_smallvec_preserving_order(&mut other.0, target_len);
    }
}

impl<T: Interpolatable> Interpolatable for PointVec<T> {
    fn lerp(&self, target: &Self, t: f64) -> Self {
        match (self.0.len(), target.0.len()) {
            (1, 1) => Self(smallvec![self.0[0].lerp(&target.0[0], t)]),
            (1, n) if n > 1 => Self(target.0.iter().map(|b| self.0[0].lerp(b, t)).collect()),
            (n, 1) if n > 1 => Self(self.0.iter().map(|a| a.lerp(&target.0[0], t)).collect()),
            _ => Self(
                self.0
                    .iter()
                    .zip(target.0.iter())
                    .map(|(a, b)| a.lerp(b, t))
                    .collect(),
            ),
        }
    }
}

impl<T: Clone> Clone for PointVec<T> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

impl<G: Copy + Into<DAffine3>, T: ApplyTransform<G>> ApplyTransform<G> for PointVec<T> {
    fn apply(&mut self, transform: G) -> &mut Self {
        self.0.as_mut_slice().apply(transform);
        self
    }
}

impl<T: Component + Interpolatable> PointVec<T> {
    /// Get a partial [`PointVec`] within a specified range.
    ///
    /// For `len <= 1`, returns `self.clone()` directly (zero heap allocation).
    /// For `len >= 2`, interpolates boundary values and preserves intermediate samples.
    pub fn get_partial(&self, range: std::ops::Range<f64>) -> Self {
        if self.len() < 2 {
            return self.clone();
        }
        let max_idx = self.len() - 1;

        let (start_index, start_residue) = interpolate_usize(0, max_idx, range.start);
        let (end_index, end_residue) = interpolate_usize(0, max_idx, range.end);
        if start_index == end_index {
            if start_index == max_idx {
                let last = self[max_idx].clone();
                return vec![last.clone(), last].into();
            }
            let start_v = self[start_index].lerp(&self[start_index + 1], start_residue);
            let end_v = self[end_index].lerp(&self[end_index + 1], end_residue);
            vec![start_v, end_v]
        } else {
            let start_v = self[start_index].lerp(&self[start_index + 1], start_residue);

            let mut partial = Vec::with_capacity(end_index - start_index + 2);
            partial.push(start_v);
            partial.extend_from_slice(&self[start_index + 1..=end_index]);
            if end_residue != 0.0 {
                let end_v = self[end_index].lerp(&self[end_index + 1], end_residue);
                partial.push(end_v);
            }
            partial
        }
        .into()
    }
}

impl<T: Component + Interpolatable> Partial for PointVec<T> {
    fn get_partial(&self, range: std::ops::Range<f64>) -> Self {
        PointVec::get_partial(self, range)
    }

    fn get_partial_closed(&self, range: std::ops::Range<f64>) -> Self {
        PointVec::get_partial(self, range)
    }
}

/// Point
pub mod point;
/// Rgba
pub mod rgba;
/// Vpoint
pub mod vpoint;
/// Width
pub mod width;

/// An component
pub trait Component: Debug + Default + Clone + PartialEq {}

impl<T: Debug + Default + Clone + PartialEq> Component for T {}

/// Vec resizing utils
pub trait VecResizeTrait {
    /// Resize with default value
    fn resize_with_default(&mut self, new_len: usize);
    /// Resize with last element
    fn resize_with_last(&mut self, new_len: usize);
    /// Resize preserved order
    fn resize_preserving_order(&mut self, new_len: usize);
}

impl<T: Component> VecResizeTrait for Vec<T> {
    /// Resize with default value
    fn resize_with_default(&mut self, new_len: usize) {
        self.resize(new_len, Default::default());
    }
    /// Resize with last element
    fn resize_with_last(&mut self, new_len: usize) {
        let last = self.last().cloned().unwrap_or_default();
        self.resize(new_len, last);
    }
    /// Resize preserved order
    fn resize_preserving_order(&mut self, new_len: usize) {
        *self = resize_preserving_order(self, new_len);
    }
}

impl<T: Component> VecResizeTrait for PointVec<T> {
    fn resize_with_default(&mut self, new_len: usize) {
        self.0.resize(new_len, Default::default());
    }

    fn resize_with_last(&mut self, new_len: usize) {
        let last = self.0.last().cloned().unwrap_or_default();
        self.0.resize(new_len, last);
    }

    fn resize_preserving_order(&mut self, new_len: usize) {
        resize_smallvec_preserving_order(&mut self.0, new_len);
    }
}

impl<T: Component> Alignable for PointVec<T> {
    fn is_aligned(&self, other: &Self) -> bool {
        self.len() == other.len()
    }

    fn align_with(&mut self, other: &mut Self) {
        if self.len() == other.len() {
            return;
        }
        let target_len = self.len().max(other.len());
        resize_smallvec_preserving_order(&mut self.0, target_len);
        resize_smallvec_preserving_order(&mut other.0, target_len);
    }
}

// MARK: Test
#[cfg(test)]
mod test {
    use glam::{DVec3, dvec3};

    use crate::{
        anchor::{Aabb, AabbPoint, Locate},
        components::{PointVec, vpoint::VPointVec, width::Width},
        traits::{Alignable, Interpolatable, Partial, ScaleTransform, ShiftTransformExt},
    };

    #[test]
    fn test_bounding_box() {
        // 5 points = 2 bezier segments: [P0,P1,P2] and [P2,P3,P4]
        // P3 == P2 signals a subpath break, so 2nd segment is a line from P2 to P4.
        let points: VPointVec = VPointVec(vec![
            dvec3(-100.0, -100.0, 0.0),
            dvec3(-100.0, 100.0, 0.0),
            dvec3(100.0, 100.0, 0.0),
            dvec3(100.0, 100.0, 0.0),
            dvec3(100.0, -200.0, 0.0),
        ]);
        assert_eq!(
            points.aabb(),
            Some([dvec3(-100.0, -200.0, 0.0), dvec3(100.0, 100.0, 0.0)])
        );
        assert_eq!(
            Some(dvec3(0.0, -50.0, 0.0)),
            AabbPoint(dvec3(0.0, 0.0, 0.0)).locate(&points)
        );
        assert_eq!(
            Some(dvec3(-100.0, -200.0, 0.0)),
            AabbPoint(dvec3(-1.0, -1.0, 0.0)).locate(&points)
        );
        assert_eq!(
            Some(dvec3(-100.0, 100.0, 0.0)),
            AabbPoint(dvec3(-1.0, 1.0, 0.0)).locate(&points)
        );
        assert_eq!(
            Some(dvec3(100.0, -200.0, 0.0)),
            AabbPoint(dvec3(1.0, -1.0, 0.0)).locate(&points)
        );
        assert_eq!(
            Some(dvec3(100.0, 100.0, 0.0)),
            AabbPoint(dvec3(1.0, 1.0, 0.0)).locate(&points)
        );
    }

    #[test]
    fn test_transform() {
        let square = vec![
            dvec3(-1.0, -1.0, 0.0),
            dvec3(2.0, -2.0, 0.0),
            dvec3(0.5, 1.0, 0.0),
            dvec3(-3.0, 3.0, 0.0),
            dvec3(4.0, 4.0, 0.0),
        ];
        let mut scale_origin = VPointVec(square.clone());
        // Bezier-aware AABB center: ((-1+4)/2, (-1.25+4)/2, 0) = (1.5, 1.375, 0)
        assert_eq!(
            AabbPoint(DVec3::ZERO).locate(&scale_origin),
            Some(dvec3(1.5, 1.375, 0.0))
        );
        scale_origin.with_origin(AabbPoint::CENTER, |x| {
            x.scale(DVec3::splat(3.0));
        });

        let ans = VPointVec(vec![
            dvec3(-6.0, -5.75, 0.0),
            dvec3(3.0, -8.75, 0.0),
            dvec3(-1.5, 0.25, 0.0),
            dvec3(-12.0, 6.25, 0.0),
            dvec3(9.0, 9.25, 0.0),
        ]);
        assert_eq!(scale_origin, ans);
    }

    #[test]
    fn point_vec_get_partial_matches_vpoint_anchor_count() {
        for num_segs in [1usize, 2, 4] {
            let vpoints = VPointVec(
                (0..=num_segs * 2)
                    .map(|i| dvec3(i as f64, 0.0, 0.0))
                    .collect(),
            );
            let attrs: PointVec<Width> = (0..=num_segs)
                .map(|i| Width(1.0 + i as f32))
                .collect::<Vec<_>>()
                .into();

            for (a, b) in [
                (0.0, 0.25),
                (0.0, 0.5),
                (0.0, 0.75),
                (0.0, 0.99),
                (0.0, 1.0),
                (0.25, 0.75),
                (0.5, 1.0),
            ] {
                let pv = vpoints.get_partial(a..b);
                let pa = attrs.get_partial(a..b);
                assert_eq!(
                    pa.len(),
                    pv.len().div_ceil(2),
                    "anchor mismatch for num_segs={num_segs}, range={a}..{b}"
                );
            }
        }
    }

    #[test]
    fn point_vec_uniform_inline_broadcast_and_gpu_expansion() {
        // len == 1 stays inline on the stack (no heap spill).
        let u = PointVec::uniform(Width(2.0));
        assert!(u.is_uniform());
        assert!(!u.0.spilled());

        // (1, 1) lerp and Partial stay inline without heap allocation.
        let mid = u.lerp(&PointVec::uniform(Width(6.0)), 0.5);
        assert_eq!(mid, PointVec::uniform(Width(4.0)));
        assert!(!mid.0.spilled());
        let part = <PointVec<Width> as Partial>::get_partial(&u, 0.2..0.8);
        assert_eq!(part, u);
        assert!(!part.0.spilled());

        // (1, n) and (n, 1) lerp broadcast the single element without truncating.
        let grad = PointVec::from(vec![Width(0.0), Width(4.0), Width(8.0)]);
        assert!(grad.0.spilled());
        assert_eq!(
            u.lerp(&grad, 0.5),
            PointVec::from(vec![Width(1.0), Width(3.0), Width(5.0)])
        );
        assert_eq!(
            grad.lerp(&u, 0.5),
            PointVec::from(vec![Width(1.0), Width(3.0), Width(5.0)])
        );

        // set_uniform reclaims the spilled heap buffer and returns inline.
        let mut reclaimed = grad.clone();
        assert!(reclaimed.0.spilled());
        reclaimed.set_uniform(Width(1.5));
        assert_eq!(reclaimed, PointVec::uniform(Width(1.5)));
        assert!(!reclaimed.0.spilled());

        // Alignable: (1, 1) no-op, (1, n) broadcasts, (n, m) resizes preserving order.
        let mut u1 = PointVec::uniform(Width(1.0));
        let mut u2 = PointVec::uniform(Width(3.0));
        assert!(u1.is_aligned(&u2));
        u1.align_with(&mut u2);
        assert!(!u1.0.spilled() && !u2.0.spilled());
        u1.align_to_len(&mut u2, 5);
        assert_eq!(u1.len(), 1);
        assert_eq!(u2.len(), 1);

        let mut a = PointVec::uniform(Width(1.0));
        let mut b = grad.clone();
        assert!(!a.is_aligned(&b));
        a.align_with(&mut b);
        assert!(a.is_aligned(&b));
        assert_eq!(a, PointVec::from(vec![Width(1.0); 3]));

        let mut p1: PointVec<Width> = vec![Width(1.0), Width(3.0)].into();
        let mut p2: PointVec<Width> = vec![Width(10.0), Width(20.0), Width(30.0)].into();
        p1.align_to_len(&mut p2, 4);
        assert_eq!(
            p1,
            PointVec::<Width>::from(vec![Width(1.0), Width(1.0), Width(3.0), Width(3.0)])
        );
        assert_eq!(
            p2,
            PointVec::<Width>::from(vec![Width(10.0), Width(10.0), Width(20.0), Width(30.0)])
        );

        // GPU write_to_vec / expand_to_len handles empty, len == 0, len == 1, exact, and resample.
        assert_eq!(u.expand_to_len(0), vec![]);
        assert_eq!(u.expand_to_len(4), vec![Width(2.0); 4]);
        assert_eq!(
            PointVec::<Width>::default().expand_to_len(3),
            vec![Width::default(); 3]
        );
        let mut buf = Vec::new();
        PointVec::<Width>::from(vec![Width(1.0), Width(5.0)]).write_to_vec(4, &mut buf);
        assert_eq!(buf, vec![Width(1.0), Width(1.0), Width(5.0), Width(5.0)]);
    }
}
