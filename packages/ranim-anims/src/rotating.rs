//! Rotation parameters, bound to an input through `ItemAnimExt`.

use ranim_core::{
    animation::{AnimWriteBack, EvalRecipe, eval::Eval},
    glam::DVec3,
    traits::{
        AabbPoint, Locate,
        transform::{RotateTransform, ShiftTransformExt},
    },
};

/// Item capabilities needed for rotation around a located point.
pub trait RotatingRequirement: RotateTransform + ShiftTransformExt + Clone {}
impl<T: RotateTransform + ShiftTransformExt + Clone> RotatingRequirement for T {}

/// Rotation inputs. The pivot is resolved against the original input at build time.
#[derive(Clone)]
pub struct Rotate<A = AabbPoint> {
    /// Rotation angle, in radians.
    pub angle: f64,
    /// Rotation axis.
    pub axis: DVec3,
    /// Pivot locator, such as `AabbPoint::CENTER` or an explicit `DVec3`.
    pub point: A,
}

impl Rotate {
    /// Rotate around the input's bounding-box center.
    pub fn new(angle: f64, axis: DVec3) -> Self {
        Self {
            angle,
            axis,
            point: AabbPoint::CENTER,
        }
    }
}

impl<A> Rotate<A> {
    /// Rotate around an explicit point or locator.
    pub fn at(angle: f64, axis: DVec3, point: A) -> Self {
        Self { angle, axis, point }
    }
}

/// Prepared rotation with a resolved pivot.
pub struct RotateEval<T> {
    src: T,
    angle: f64,
    axis: DVec3,
    point: Option<DVec3>,
}

impl<T: RotatingRequirement, A: Locate<T>> EvalRecipe<T> for Rotate<A> {
    type Eval = RotateEval<T>;

    fn prepare(&self, input: &T) -> RotateEval<T> {
        RotateEval {
            src: input.clone(),
            angle: self.angle,
            axis: self.axis,
            point: self.point.locate(input),
        }
    }
}

impl<T: RotatingRequirement, A: Locate<T>> AnimWriteBack<T> for Rotate<A> {
    fn end_value(&self, input: &T) -> T {
        EvalRecipe::prepare(self, input).eval_alpha(1.0)
    }
}

impl<T: RotatingRequirement> Eval for RotateEval<T> {
    type Output = T;
    fn eval_alpha(&self, alpha: f64) -> T {
        let mut result = self.src.clone();
        if let Some(point) = self.point {
            result.with_origin(point, |x| {
                x.rotate_on_axis(self.axis, self.angle * alpha);
            });
        }
        result
    }
}
