use glam::DVec3;

use crate::anchor::{Aabb, AabbPoint, Locate};

/// Shifting operations.
///
/// This trait is blanket-implemented for all `T: ApplyTransform<Translation>`
/// (see [`super::ApplyTransform`]).
pub trait ShiftTransform {
    /// Shift the item by a given vector.
    fn shift(&mut self, offset: DVec3) -> &mut Self;
}

/// Useful extensions for shifting operations.
///
/// This trait is implemented automatically for types that implement [`ShiftTransform`], you should not implement it yourself.
pub trait ShiftTransformExt: ShiftTransform {
    /// Do something with the origin of the item.
    ///
    /// No-ops if `p` cannot be located on `self`.
    /// See [`crate::anchor`]'s [`Locate`] for more details.
    fn with_origin(&mut self, p: impl Locate<Self>, f: impl FnOnce(&mut Self)) -> &mut Self {
        let Some(p) = p.locate(self) else {
            return self;
        };
        self.shift(-p);
        f(self);
        self.shift(p)
    }
    /// Put anchor at a given point.
    ///
    /// No-ops if `anchor` cannot be located on `self`.
    /// See [`crate::anchor`]'s [`Locate`] for more details.
    fn move_anchor_to<A>(&mut self, anchor: A, point: DVec3) -> &mut Self
    where
        A: Locate<Self>,
    {
        let Some(anchor_pos) = anchor.locate(self) else {
            return self;
        };
        self.shift(point - anchor_pos);
        self
    }
    /// Put pivot at a given point.
    fn move_to(&mut self, point: DVec3) -> &mut Self
    where
        AabbPoint: Locate<Self>,
    {
        self.move_anchor_to(AabbPoint::CENTER, point)
    }
    /// Put negative anchor of self on anchor of target
    fn move_next_to<T: Aabb + ?Sized>(&mut self, target: &T, anchor: AabbPoint) -> &mut Self
    where
        AabbPoint: Locate<Self>,
    {
        self.move_next_to_padded(target, anchor, 0.0)
    }
    /// Put negative anchor of self on anchor of target, with a distance of `padding`.
    ///
    /// No-ops if either `target` or `self` has no AABB.
    fn move_next_to_padded<T: Aabb + ?Sized>(
        &mut self,
        target: &T,
        anchor: AabbPoint,
        padding: f64,
    ) -> &mut Self
    where
        AabbPoint: Locate<Self>,
    {
        let Some(target_pos) = Locate::<T>::locate(&anchor, target) else {
            return self;
        };
        let neg_anchor = AabbPoint(-anchor.0);
        self.move_anchor_to(neg_anchor, target_pos + anchor.0.normalize() * padding)
    }
}

impl<T: ShiftTransform + ?Sized> ShiftTransformExt for T {}
