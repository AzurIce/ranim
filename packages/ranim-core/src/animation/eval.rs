//! Evaluation protocols and the standard author-facing adapters.
//!
//! [`Eval`] is the single visual leaf protocol;
//! [`EvalExt`] adds build-time conveniences;
//! [`pure::Pure`] adapts a closure
//! and [`iterative::Iterative`]
//! adapts a stepping function into that protocol. `EvalDyn` is the
//! runtime-erased leaf dispatch held by `LeafContent::Anim`.

use crate::lower::{ApplyScope, Lower, LowerContext};

use super::{
    build::{Paramed, PlaybackExt},
    scope::ScopeDef,
};

/// Iterative (stateful, stepped) evaluation.
pub mod iterative;
/// Pure (closed-form) evaluation adapters.
pub mod pure;

/// The general animation segment protocol: what the runtime can do with a segment.
///
/// An animation's content is immutable once defined: it is a pure function of
/// its own normalized progress `alpha ∈ [0, 1]`. The protocol exposes a single
/// entry — `eval_alpha` — and it is a **pure query** on `&self` (evaluating
/// the same `alpha` always yields the same `Output`, regardless of call order
/// or repetition). No evaluator sees seconds or the scene clock; the owning
/// cell remaps time to progress before calling in.
///
/// Stateful (iterative) segments memoize their integration behind a snapshot so
/// repeated queries are cheap; pure segments are a closed form. The standard
/// author-facing adapters live here too:
/// [`Iterative`](crate::animation::eval::iterative::Iterative) turns an
/// [`IterativeEval`](crate::animation::eval::iterative::IterativeEval) step
/// function into an `Eval`, and
/// [`Pure`](crate::animation::eval::pure::Pure) wraps a raw closure
/// `Fn(f64) -> T`. Implementing `Eval` directly remains the path for
/// exotic segments.
///
/// Implementing this trait alone does not select a playback duration:
///
/// ```compile_fail
/// use ranim_core::prelude::*;
/// struct Content;
/// impl Eval for Content {
///     type Output = f64;
///     fn eval_alpha(&self, alpha: f64) -> f64 { alpha }
/// }
/// let _ = Content.with_duration(2.0);
/// ```
///
/// Use `content.into_animation()` for the explicit one-second adapter, or
/// `AnimNode::from_eval(content, duration_secs)` for an explicit window.
pub trait Eval {
    /// Value produced by this evaluator.
    ///
    /// Playback requires [`Lower`]. Each sample is lowered directly into the
    /// SoA [`EvaluatedFrame`](crate::frame::EvaluatedFrame) columns through
    /// [`LowerContext`].
    type Output;

    /// Evaluate the segment's content at normalized progress `alpha`.
    fn eval_alpha(&self, alpha: f64) -> Self::Output;

    /// The content resolution declared by iterative segments: `1/N` progress
    /// per integration step (`N` declared via
    /// [`Iterative::with_steps`](crate::animation::eval::iterative::Iterative::with_steps)).
    ///
    /// `None` for non-iterative segments. This is an introspection query for
    /// tooling (e.g. `ranim inspect tree`); it does not affect evaluation.
    fn sim_step(&self) -> Option<f64> {
        None
    }
}

/// Convenience helpers for working directly with prepared [`Eval`] implementations,
/// split out so [`Eval`] stays a single primitive (`eval_alpha`).
///
/// Built-in item animations use [`ItemAnimExt`](super::def_node::ItemAnimExt)
/// (`anim`, `anim_ref`, `anim_mut`) and [`AnimWriteBack`](super::AnimWriteBack)
/// instead; these methods are for custom evaluators (such as [`Pure`](pure::Pure)
/// or hand-written [`Eval`] structs) that opt into the one-second playback
/// adapter or write a sampled state back to a local variable.
pub trait EvalExt: Eval + Sized {
    /// Explicitly opt a custom evaluator into the one-second playback adapter.
    fn into_animation(self) -> EvalAnim<Self> {
        EvalAnim(self)
    }

    /// Wrap this evaluator as a dynamic [`ScopeDef`] when its output implements
    /// [`ApplyScope`].
    fn into_scope(self) -> ScopeDef
    where
        Self: Clone + 'static,
        Self::Output: ApplyScope,
    {
        ScopeDef::from_eval(self)
    }
    /// Write the state at progress `alpha` into `item` and return this
    /// evaluator (defined through `eval_alpha`).
    fn apply_alpha_to(self, item: &mut Self::Output, alpha: f64) -> Self {
        *item = self.eval_alpha(alpha);
        self
    }

    /// Write the end state (`alpha == 1.0`) into `item` and return this
    /// evaluator (defined through [`EvalExt::apply_alpha_to`]).
    fn apply_to(self, item: &mut Self::Output) -> Self {
        self.apply_alpha_to(item, 1.0)
    }
}

impl<E: Eval + Sized> EvalExt for E {}

/// Explicit playback adapter for a prepared custom evaluator.
///
/// This definition retains a cloneable evaluator template and explicitly selects
/// a one-second default window. Each build clones a fresh execution instance.
pub struct EvalAnim<E>(pub E);

impl<E> super::build::Unplaced for EvalAnim<E>
where
    E: Eval + Clone + 'static,
    E::Output: Lower,
{
}

impl<E> From<EvalAnim<E>> for super::def_node::AnimDefNode
where
    E: Eval + Clone + 'static,
    E::Output: Lower,
{
    fn from(definition: EvalAnim<E>) -> Self {
        Self::leaf(definition)
    }
}
impl<E> super::def_node::DynAnimDef for EvalAnim<E>
where
    E: Eval + Clone + 'static,
    E::Output: Lower,
{
    fn anim_name(&self) -> &'static str {
        std::any::type_name::<E>()
    }
    fn build(&self) -> super::node::AnimNode {
        super::node::AnimNode::from_eval(self.0.clone(), 1.0)
    }
}

impl<T: Lower + Clone + 'static> super::build::Unplaced for Static<T> {}
impl<T: Lower + Clone + 'static> From<Static<T>> for super::def_node::AnimDefNode {
    fn from(definition: Static<T>) -> Self {
        Self::leaf(definition)
    }
}
impl<T: Lower + Clone + 'static> super::def_node::DynAnimDef for Static<T> {
    fn build(&self) -> super::node::AnimNode {
        super::node::AnimNode::from_eval(self.clone(), 1.0)
    }
}

/// The erased visual-leaf protocol held by the runtime tree.
///
/// Ordinary sampling lowers each typed output directly into [`LowerContext`].
pub(super) trait EvalDyn {
    fn eval_frame(&self, alpha: f64, ctx: &mut LowerContext<'_>);

    /// The iterative content step, if this leaf is an iterative segment.
    fn sim_step(&self) -> Option<f64> {
        None
    }
}

impl<E> EvalDyn for E
where
    E: Eval,
    E::Output: Lower,
{
    fn eval_frame(&self, alpha: f64, ctx: &mut LowerContext<'_>) {
        self.eval_alpha(alpha).lower(ctx);
    }

    fn sim_step(&self) -> Option<f64> {
        Eval::sim_step(self)
    }
}

/// A constant evaluator.
#[derive(Clone)]
pub struct Static<T: Clone>(pub T);

impl<T: Clone> Eval for Static<T> {
    type Output = T;

    fn eval_alpha(&self, _alpha: f64) -> Self::Output {
        self.0.clone()
    }
}

/// Requirement for [`StaticAnim`].
pub trait StaticAnimRequirement: Lower + Clone + 'static {}

impl<T: Lower + Clone + 'static> StaticAnimRequirement for T {}

/// Convenience methods for zero-duration static animations.
pub trait StaticAnim: StaticAnimRequirement + Sized {
    /// Show this value.
    fn show(&self) -> Paramed<Static<Self>>;
    /// Hide this value.
    fn hide(&self) -> Paramed<Static<Self>>;
}

impl<T: StaticAnimRequirement + 'static> StaticAnim for T {
    fn show(&self) -> Paramed<Static<Self>> {
        Static(self.clone()).with_duration(0.0)
    }

    fn hide(&self) -> Paramed<Static<Self>> {
        Static(self.clone()).with_enabled(false).with_duration(0.0)
    }
}
