//! Scoped timeline modifiers (`Scoped` nodes).
//!
//! A [`ScopeDef`] attaches a static or time-varying [`ApplyScope`] modifier
//! (such as [`WorldTransform`], `VStyle`, `MStyle`, or `BillboardMode`) to an
//! animation subtree without modifying leaf geometry or breaking entity
//! identities.
//!
//! At runtime, [`ScopeTrack`] evaluates its modifier on its own local time
//! window inside the enclosing `Scoped` node's content coordinates:
//!
//! - Before the window: **Identity** (the scope is not pushed).
//! - Inside the window: evaluates at local `alpha` (with optional rate
//!   function) and applies the scope around the wrapped child.
//! - After the window: when `hold_after` is `true` (the default), evaluates at
//!   `alpha = 1.0` and keeps applying the terminal scope; when `false`, returns
//!   to Identity.
//! - Static scopes without an explicit `.at(...)` or `.with_duration(...)`
//!   apply unconditionally across the child's entire span.

use std::{any::Any, ops::Range};

use glam::{DAffine3, DQuat, DVec3};

use crate::{
    lower::{ApplyScope, LowerContext, WorldTransform},
    traits::{Interpolatable, Translation},
    utils::rate_functions::linear,
};

use super::{
    def_node::AnimDefRate,
    eval::{Eval, pure::Pure},
};

/// Object-safe runtime scope evaluator held inside [`ScopeTrack`].
pub(in crate::animation) trait ScopeEvalDyn {
    fn eval_and_apply(
        &self,
        alpha: f64,
        ctx: &mut LowerContext<'_>,
        body: &mut dyn FnMut(&mut LowerContext<'_>),
    );
}

impl<E> ScopeEvalDyn for E
where
    E: Eval,
    E::Output: ApplyScope,
{
    fn eval_and_apply(
        &self,
        alpha: f64,
        ctx: &mut LowerContext<'_>,
        body: &mut dyn FnMut(&mut LowerContext<'_>),
    ) {
        self.eval_alpha(alpha).apply_scope(ctx, body);
    }
}

/// Opaque compiled scope evaluator returned by [`DynScopeDef::build`].
pub struct CompiledScope(pub(in crate::animation) Box<dyn ScopeEvalDyn>);

impl CompiledScope {
    /// Erase any [`Eval`] whose output implements [`ApplyScope`].
    pub fn from_eval<E>(eval: E) -> Self
    where
        E: Eval + 'static,
        E::Output: ApplyScope,
    {
        Self(Box::new(eval))
    }
}

/// Type-erased retained scope definition.
pub trait DynScopeDef: Any {
    /// Concrete author-facing scope name before type erasure.
    fn scope_name(&self) -> &'static str {
        std::any::type_name::<Self>()
    }

    /// Build a fresh compiled scope evaluator without consuming this definition.
    fn build(&self) -> CompiledScope;
}

impl dyn DynScopeDef {
    /// Borrow the concrete scope definition for inspection or editing.
    pub fn downcast_ref<D: Any>(&self) -> Option<&D> {
        (self as &dyn Any).downcast_ref()
    }

    /// Mutably borrow the concrete scope definition before rebuilding.
    pub fn downcast_mut<D: Any>(&mut self) -> Option<&mut D> {
        (self as &mut dyn Any).downcast_mut()
    }
}

/// Runtime scope track owned by `NodeContent::Scoped`.
pub(in crate::animation) struct ScopeTrack {
    eval: Box<dyn ScopeEvalDyn>,
    /// `None` means always active (unwindowed static scope).
    /// `Some(start..end)` means windowed evaluation in the `Scoped` node's
    /// local content coordinates.
    pub(in crate::animation) window: Option<Range<f64>>,
    /// Whether `window.end` was auto-derived from the enclosing `Scoped` node's
    /// content duration (so it should grow if an inner `Derived` `auto_range`
    /// expands the wrapper at seal time).
    pub(in crate::animation) auto_window_end: bool,
    rate_func: Option<fn(f64) -> f64>,
    hold_after: bool,
    #[allow(dead_code)]
    scope_name: &'static str,
}

impl ScopeTrack {
    /// Evaluate the scope at `sec` (in the enclosing `Scoped` node's local
    /// content seconds, spanning `0.0..extent`) and invoke `body`.
    pub(in crate::animation) fn eval_with(
        &self,
        sec: f64,
        extent: f64,
        ctx: &mut LowerContext<'_>,
        body: &mut dyn FnMut(&mut LowerContext<'_>),
    ) {
        let Some(window) = &self.window else {
            let alpha = self.rate_func.map_or(1.0, |rate| rate(1.0));
            self.eval.eval_and_apply(alpha, ctx, body);
            return;
        };
        if sec < window.start {
            body(ctx);
            return;
        }
        let duration = window.end - window.start;
        if sec > window.end
            || (!self.hold_after && duration > 0.0 && sec == window.end && sec < extent)
        {
            if self.hold_after {
                let alpha = self.rate_func.map_or(1.0, |rate| rate(1.0));
                self.eval.eval_and_apply(alpha, ctx, body);
            } else {
                body(ctx);
            }
            return;
        }
        let raw = if duration == 0.0 {
            1.0
        } else {
            ((sec - window.start) / duration).clamp(0.0, 1.0)
        };
        let alpha = self.rate_func.map_or(raw, |rate| rate(raw));
        self.eval.eval_and_apply(alpha, ctx, body);
    }
}

/// Retained scope modifier definition attached to a `Scoped` node.
///
/// Supports independent timing configuration inside the wrapped child's local
/// content time via [`at`](Self::at), [`with_duration`](Self::with_duration),
/// [`with_rate_func`](Self::with_rate_func),
/// [`with_linear_rate`](Self::with_linear_rate), and
/// [`with_hold_after`](Self::with_hold_after).
pub struct ScopeDef {
    def: Box<dyn DynScopeDef>,
    is_static: bool,
    /// Optional start offset in the enclosing `Scoped` node's content seconds.
    pub offset_sec: Option<f64>,
    /// Optional duration in the enclosing `Scoped` node's content seconds.
    pub duration_secs: Option<f64>,
    /// Optional rate override for this scope track.
    pub rate_func: Option<AnimDefRate>,
    /// Whether to keep applying the `alpha = 1.0` state after the scope window ends.
    /// Defaults to `true`.
    pub hold_after: bool,
    /// Optional explicit display name.
    pub scope_name: Option<&'static str>,
}

impl ScopeDef {
    /// Construct a dynamic scope definition from any cloneable [`Eval`] whose
    /// output implements [`ApplyScope`].
    pub fn from_eval<E>(eval: E) -> Self
    where
        E: Eval + Clone + 'static,
        E::Output: ApplyScope,
    {
        Self {
            def: Box::new(ScopeEval(eval)),
            is_static: false,
            offset_sec: None,
            duration_secs: None,
            rate_func: None,
            hold_after: true,
            scope_name: None,
        }
    }

    /// Construct a static scope definition that applies `scope` across the
    /// wrapped child's entire span (unless windowed with [`Self::at`] or
    /// [`Self::with_duration`]).
    pub fn constant<S>(scope: S) -> Self
    where
        S: ApplyScope + Clone + 'static,
    {
        Self {
            def: Box::new(StaticScope(scope)),
            is_static: true,
            offset_sec: None,
            duration_secs: None,
            rate_func: None,
            hold_after: true,
            scope_name: Some(std::any::type_name::<S>()),
        }
    }

    /// Set the scope's start offset in the enclosing `Scoped` node's local
    /// content seconds.
    ///
    /// # Panics
    ///
    /// Panics if `offset_sec` is not finite.
    pub fn at(mut self, offset_sec: f64) -> Self {
        assert!(offset_sec.is_finite(), "scope offset must be finite");
        self.offset_sec = Some(offset_sec);
        self
    }

    /// Set the scope's playback duration in the enclosing `Scoped` node's local
    /// content seconds.
    ///
    /// # Panics
    ///
    /// Panics if `secs` is negative or non-finite.
    pub fn with_duration(mut self, secs: f64) -> Self {
        assert!(
            secs.is_finite() && secs >= 0.0,
            "scope duration must be finite and non-negative"
        );
        self.duration_secs = Some(secs);
        self
    }

    /// Set the scope's progress rate function.
    pub fn with_rate_func(mut self, rate: fn(f64) -> f64) -> Self {
        self.rate_func = Some(AnimDefRate::Function(rate));
        self
    }

    /// Explicitly use structural linear progress mapping for this scope.
    pub fn with_linear_rate(mut self) -> Self {
        self.rate_func = Some(AnimDefRate::Linear);
        self
    }

    /// Configure whether the scope holds its `alpha = 1.0` state after its
    /// window ends (defaults to `true`).
    pub fn with_hold_after(mut self, hold_after: bool) -> Self {
        self.hold_after = hold_after;
        self
    }

    /// Override the scope's display name for inspection and timeline tooling.
    pub fn with_name(mut self, name: &'static str) -> Self {
        self.scope_name = Some(name);
        self
    }

    /// Borrow the underlying type-erased scope definition.
    pub fn definition(&self) -> &dyn DynScopeDef {
        self.def.as_ref()
    }

    /// Mutably borrow the underlying type-erased scope definition.
    pub fn definition_mut(&mut self) -> &mut dyn DynScopeDef {
        self.def.as_mut()
    }

    /// Display name of this scope modifier.
    pub fn scope_name(&self) -> &'static str {
        self.scope_name.unwrap_or_else(|| self.def.scope_name())
    }

    /// Whether this scope applies unconditionally across the child's entire span.
    pub fn is_static(&self) -> bool {
        self.is_static && self.offset_sec.is_none() && self.duration_secs.is_none()
    }

    /// Whether this scope holds its terminal state after its window ends.
    pub fn hold_after(&self) -> bool {
        self.hold_after
    }

    /// Effective rate function for this scope.
    pub fn rate_func(&self) -> fn(f64) -> f64 {
        match self.rate_func {
            Some(AnimDefRate::Function(rate)) => rate,
            Some(AnimDefRate::Linear) | None => linear,
        }
    }

    /// Resolve this scope's local window against the enclosing `Scoped` node's
    /// `content_duration_secs`.
    ///
    /// Returns `None` for unwindowed static scopes (active across the entire
    /// child span).
    pub fn resolved_window(&self, content_duration_secs: f64) -> Option<Range<f64>> {
        if self.is_static() {
            return None;
        }
        let start = self.offset_sec.unwrap_or(0.0);
        let end = match self.duration_secs {
            Some(duration) => start + duration,
            None => {
                if self.is_static {
                    start
                } else {
                    content_duration_secs.max(start)
                }
            }
        };
        assert!(
            start.is_finite() && end.is_finite() && (end - start).is_finite() && start <= end,
            "scope window must have finite bounds and non-negative duration"
        );
        Some(start..end)
    }

    /// Build a runtime [`ScopeTrack`] resolved against `content_duration_secs`.
    pub(in crate::animation) fn build(&self, content_duration_secs: f64) -> ScopeTrack {
        let window = self.resolved_window(content_duration_secs);
        let auto_window_end = !self.is_static && self.duration_secs.is_none();
        let rate_func = match self.rate_func {
            Some(AnimDefRate::Function(rate)) => Some(rate),
            Some(AnimDefRate::Linear) | None => None,
        };
        ScopeTrack {
            eval: self.def.build().0,
            window,
            auto_window_end,
            rate_func,
            hold_after: self.hold_after,
            scope_name: self.scope_name(),
        }
    }
}

/// Wrapper adapting any cloneable [`Eval`] producing an [`ApplyScope`] into a [`DynScopeDef`].
#[derive(Clone)]
pub struct ScopeEval<E>(pub E);

impl<E> DynScopeDef for ScopeEval<E>
where
    E: Eval + Clone + 'static,
    E::Output: ApplyScope,
{
    fn scope_name(&self) -> &'static str {
        std::any::type_name::<E>()
    }

    fn build(&self) -> CompiledScope {
        CompiledScope::from_eval(self.0.clone())
    }
}

/// Static scope modifier that applies `self.0.clone()` unconditionally.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StaticScope<S>(pub S);

impl<S: Clone> Eval for StaticScope<S> {
    type Output = S;

    fn eval_alpha(&self, _alpha: f64) -> S {
        self.0.clone()
    }
}

impl<S> DynScopeDef for StaticScope<S>
where
    S: ApplyScope + Clone + 'static,
{
    fn scope_name(&self) -> &'static str {
        std::any::type_name::<S>()
    }

    fn build(&self) -> CompiledScope {
        CompiledScope::from_eval(self.clone())
    }
}

/// Conversions accepted by [`PlaybackExt::with_scope`](super::build::PlaybackExt::with_scope).
///
/// Implemented for [`ScopeDef`], any static [`ApplyScope`] value directly
/// (such as [`WorldTransform`], `VStyle`, `MStyle`, `BillboardMode`),
/// [`StaticScope`], [`ScopeEval`], and [`Pure`] closures returning an
/// [`ApplyScope`].
pub trait IntoScopeDef {
    /// Convert into a retained [`ScopeDef`].
    fn into_scope_def(self) -> ScopeDef;
}

impl IntoScopeDef for ScopeDef {
    fn into_scope_def(self) -> ScopeDef {
        self
    }
}

impl<S> IntoScopeDef for S
where
    S: ApplyScope + Clone + 'static,
{
    fn into_scope_def(self) -> ScopeDef {
        ScopeDef::constant(self)
    }
}

impl<S> IntoScopeDef for StaticScope<S>
where
    S: ApplyScope + Clone + 'static,
{
    fn into_scope_def(self) -> ScopeDef {
        ScopeDef::constant(self.0)
    }
}

impl<E> IntoScopeDef for ScopeEval<E>
where
    E: Eval + Clone + 'static,
    E::Output: ApplyScope,
{
    fn into_scope_def(self) -> ScopeDef {
        ScopeDef::from_eval(self.0)
    }
}

impl<S, F> IntoScopeDef for Pure<F>
where
    F: Fn(f64) -> S + Clone + 'static,
    S: ApplyScope,
{
    fn into_scope_def(self) -> ScopeDef {
        ScopeDef::from_eval(self)
    }
}

// MARK: Built-in scope evaluators & constructors

/// Dynamic translation scope evaluator: interpolates `0 -> delta`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ShiftScope {
    /// Target displacement at `alpha = 1.0`.
    pub delta: DVec3,
}

impl Eval for ShiftScope {
    type Output = WorldTransform;

    fn eval_alpha(&self, alpha: f64) -> WorldTransform {
        WorldTransform(DAffine3::from_translation(self.delta * alpha))
    }
}

/// Dynamic scaling scope evaluator around an explicit pivot: interpolates
/// `(1, 1, 1) -> factor`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScaleScope {
    /// Target per-axis scale factor at `alpha = 1.0`.
    pub factor: DVec3,
    /// Fixed point in local coordinates around which scaling occurs.
    pub pivot: DVec3,
}

impl Eval for ScaleScope {
    type Output = WorldTransform;

    fn eval_alpha(&self, alpha: f64) -> WorldTransform {
        let s = DVec3::ONE.lerp(self.factor, alpha);
        let tf = DAffine3::from_translation(self.pivot)
            * DAffine3::from_scale(s)
            * DAffine3::from_translation(-self.pivot);
        WorldTransform(tf)
    }
}

/// Dynamic rotation scope evaluator around an axis through an explicit pivot:
/// interpolates `0 -> angle`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RotateScope {
    /// Target rotation angle in radians at `alpha = 1.0`.
    pub angle: f64,
    /// Unit rotation axis.
    pub axis: DVec3,
    /// Fixed point in local coordinates through which the axis passes.
    pub pivot: DVec3,
}

impl Eval for RotateScope {
    type Output = WorldTransform;

    fn eval_alpha(&self, alpha: f64) -> WorldTransform {
        let q = DQuat::from_axis_angle(self.axis, self.angle * alpha);
        let tf = DAffine3::from_translation(self.pivot)
            * DAffine3::from_quat(q)
            * DAffine3::from_translation(-self.pivot);
        WorldTransform(tf)
    }
}

/// Dynamic transform interpolation scope evaluator: interpolates `from -> to`
/// and lowers the result as [`WorldTransform`].
#[derive(Debug, Clone, PartialEq)]
pub struct TransformLerpScope<G> {
    /// Start transform at `alpha = 0.0`.
    pub from: G,
    /// End transform at `alpha = 1.0`.
    pub to: G,
}

impl<G> Eval for TransformLerpScope<G>
where
    G: Interpolatable + Into<DAffine3>,
{
    type Output = WorldTransform;

    fn eval_alpha(&self, alpha: f64) -> WorldTransform {
        WorldTransform(self.from.lerp(&self.to, alpha).into())
    }
}

/// Adapter lifting any [`Eval`] whose output embeds into [`DAffine3`] into a
/// [`WorldTransform`] scope evaluator.
#[derive(Debug, Clone)]
pub struct TransformEvalScope<E>(pub E);

impl<G, E> Eval for TransformEvalScope<E>
where
    E: Eval<Output = G>,
    G: Into<DAffine3>,
{
    type Output = WorldTransform;

    fn eval_alpha(&self, alpha: f64) -> WorldTransform {
        WorldTransform(self.0.eval_alpha(alpha).into())
    }
}

/// Generic interpolation scope evaluator for any [`Interpolatable`] + [`ApplyScope`] type
/// (such as `VStyle`, `MStyle`, `BillboardMode`, or [`WorldTransform`]).
#[derive(Debug, Clone, PartialEq)]
pub struct LerpScope<S> {
    /// Start scope value at `alpha = 0.0`.
    pub from: S,
    /// End scope value at `alpha = 1.0`.
    pub to: S,
}

impl<S: Interpolatable> Eval for LerpScope<S> {
    type Output = S;

    fn eval_alpha(&self, alpha: f64) -> S {
        self.from.lerp(&self.to, alpha)
    }
}

/// Create a static [`ScopeDef`] from any [`ApplyScope`] value.
///
/// Useful when you want to configure `.at(...)`, `.with_duration(...)`, or
/// `.with_hold_after(...)` on a static scope; otherwise static scopes can be
/// passed directly to `.with_scope(value)`.
pub fn constant<S: ApplyScope + Clone + 'static>(scope: S) -> ScopeDef {
    ScopeDef::constant(scope)
}

/// Create a dynamic [`ScopeDef`] from any [`Eval`] whose output implements
/// [`ApplyScope`].
pub fn eval<E>(eval: E) -> ScopeDef
where
    E: Eval + Clone + 'static,
    E::Output: ApplyScope,
{
    ScopeDef::from_eval(eval)
}

/// Create a dynamic [`ScopeDef`] interpolating between two [`ApplyScope`]
/// values (such as `VStyle`, `MStyle`, `BillboardMode`, or [`WorldTransform`]).
pub fn lerp<S>(from: S, to: S) -> ScopeDef
where
    S: Interpolatable + ApplyScope + Clone + 'static,
{
    ScopeDef::from_eval(LerpScope { from, to })
}

/// Create a static [`WorldTransform`] scope from any transform embedding into
/// [`DAffine3`] (`Translation`, `Rigid`, `Similarity`, `Diag`, `DAffine3`).
pub fn transform(tf: impl Into<DAffine3>) -> ScopeDef {
    ScopeDef::constant(WorldTransform(tf.into()))
}

/// Create a dynamic translation scope interpolating from `0` to `delta`.
///
/// Accepts both [`DVec3`] and [`Translation`].
pub fn shift(delta: impl Into<Translation>) -> ScopeDef {
    ScopeDef::from_eval(ShiftScope {
        delta: delta.into().0,
    })
}

/// Create a dynamic per-axis scaling scope around `pivot`, interpolating from
/// `(1, 1, 1)` to `factor`.
pub fn scale(factor: DVec3, pivot: DVec3) -> ScopeDef {
    ScopeDef::from_eval(ScaleScope { factor, pivot })
}

/// Create a dynamic uniform scaling scope around `pivot`, interpolating from
/// `1.0` to `factor`.
pub fn scale_uniform(factor: f64, pivot: DVec3) -> ScopeDef {
    scale(DVec3::splat(factor), pivot)
}

/// Create a dynamic rotation scope of `angle` radians around `axis` passing
/// through `pivot`, interpolating from `0` to `angle`.
///
/// # Panics
///
/// Panics if `axis` cannot be normalized (zero or non-finite).
pub fn rotate(angle: f64, axis: DVec3, pivot: DVec3) -> ScopeDef {
    let axis = axis
        .try_normalize()
        .expect("rotation scope axis must be non-zero and finite");
    ScopeDef::from_eval(RotateScope { angle, axis, pivot })
}

/// Create a dynamic [`WorldTransform`] scope interpolating between two
/// transform values (`Translation`, `Rigid`, `Similarity`, `Diag`, or
/// `DAffine3`).
pub fn transform_lerp<G>(from: G, to: G) -> ScopeDef
where
    G: Interpolatable + Into<DAffine3> + Clone + 'static,
{
    ScopeDef::from_eval(TransformLerpScope { from, to })
}

/// Create a dynamic [`WorldTransform`] scope from any [`Eval`] producing a
/// transform embedding into [`DAffine3`].
pub fn transform_eval<G, E>(eval: E) -> ScopeDef
where
    G: Into<DAffine3>,
    E: Eval<Output = G> + Clone + 'static,
{
    ScopeDef::from_eval(TransformEvalScope(eval))
}

#[cfg(test)]
mod tests {
    use std::f64::consts::FRAC_PI_2;

    use glam::{DAffine3, DVec3, dvec3};

    use crate::{
        RanimScene,
        animation::{
            build::{PlaybackExt, Unplaced},
            compose::{lagged::LaggedFill, sequence::AnimSequence},
            eval::{Static, pure::Pure},
            scope,
            sound::Sound,
        },
        audio::{AudioClip, MASTER_SAMPLE_RATE},
        frame::EvaluatedFrame,
        lagged,
        lower::WorldTransform,
        seq, stack,
        traits::{Rigid, Translation},
        transformed::TransformedExt,
        utils::rate_functions::ease_in_quad,
    };

    fn assert_affine_eq(actual: DAffine3, expected: DAffine3) {
        assert!(
            actual.abs_diff_eq(expected, 1e-9),
            "affine mismatch:\n  actual:   {actual:?}\n  expected: {expected:?}"
        );
    }

    #[test]
    fn stack_sibling_ids_stay_stable_when_other_siblings_enter_and_leave_windows() {
        let mut scene = RanimScene::new();
        scene.play(stack![
            Static(1_u32).with_duration(1.0),
            Static(2_u32).with_duration(2.0).at(0.5),
            Static(3_u32).with_duration(1.5).at(1.5),
        ]);
        let sealed = scene.seal();
        let mut frame = EvaluatedFrame::new();

        let id_of_two = |t: f64, frame: &mut EvaluatedFrame| {
            sealed.eval_at_sec(t, frame);
            frame
                .column::<u32>()
                .iter()
                .find(|(_, v)| *v == 2)
                .map(|(id, _)| *id)
                .expect("track 2 should be active")
        };

        let id_a = id_of_two(0.75, &mut frame); // tracks 0 + 1 active
        let id_b = id_of_two(1.25, &mut frame); // only track 1 active
        let id_c = id_of_two(2.0, &mut frame); // tracks 1 + 2 active
        assert_eq!(id_a, id_b);
        assert_eq!(id_b, id_c);
    }

    #[test]
    fn sequence_preserves_stable_frame_item_id_across_consecutive_segments_and_holds() {
        let mut s = AnimSequence::new();
        s.push(Static(10_u32).with_duration(1.0))
            .hold(1.0)
            .push(Static(20_u32).with_duration(1.0))
            .hold(1.0);
        let mut scene = RanimScene::new();
        scene.play(s);
        let sealed = scene.seal();
        let mut frame = EvaluatedFrame::new();

        let mut expected_id = None;
        for (t, expected_val) in [(0.5, 10), (1.5, 10), (2.5, 20), (3.5, 20)] {
            sealed.eval_at_sec(t, &mut frame);
            let col = frame.column::<u32>();
            assert_eq!(col.len(), 1);
            assert_eq!(col[0].1, expected_val);
            assert_eq!(frame.entities()[0].order, 0);
            match expected_id {
                Some(id) => assert_eq!(col[0].0, id, "id drifted at t={t}"),
                None => expected_id = Some(col[0].0),
            }
        }
    }

    #[test]
    fn scoped_world_transform_handles_windows_nesting_leaf_transforms_and_singular_restore() {
        // Inner leaf transform + nested Scoped (rotate around pivot + outer shift) +
        // pre-window identity + post-window hold_after(true vs false) + singular scale=0 sibling isolation.
        let leaf = 1_u32.transformed(Translation(dvec3(1.0, 0.0, 0.0)));
        let pivot = dvec3(2.0, 0.0, 0.0);

        let scoped = Static(leaf)
            .with_duration(4.0)
            .with_scope(
                scope::rotate(FRAC_PI_2, DVec3::Z, pivot)
                    .at(1.0)
                    .with_duration(2.0),
            )
            .with_scope(
                scope::shift(dvec3(0.0, 10.0, 0.0))
                    .at(1.0)
                    .with_duration(2.0),
            );

        let no_hold_scoped = Static(2_u32).with_duration(3.0).with_scope(
            scope::shift(dvec3(5.0, 0.0, 0.0))
                .at(0.5)
                .with_duration(1.0)
                .with_hold_after(false),
        );

        let singular_branch = Static(3_u32)
            .with_duration(4.0)
            .with_scope(scope::scale(DVec3::ZERO, DVec3::ZERO).with_duration(0.0));

        let outer = stack![singular_branch, scoped, no_hold_scoped]
            .with_scope(scope::transform(Translation(dvec3(0.0, 0.0, 7.0))));

        let mut scene = RanimScene::new();
        scene.play(outer);
        let sealed = scene.seal();
        let mut frame = EvaluatedFrame::new();

        let tf_for = |frame: &EvaluatedFrame, tag: u32| -> DAffine3 {
            let id = frame
                .column::<u32>()
                .iter()
                .find(|(_, v)| *v == tag)
                .expect("tag present")
                .0;
            frame
                .column::<WorldTransform>()
                .iter()
                .find(|(tid, _)| *tid == id)
                .map(|(_, wt)| wt.0)
                .unwrap_or(DAffine3::IDENTITY)
        };

        // t = 0.25: pre-window -> inner scopes are Identity, only outer Z+7 and leaf X+1 apply.
        // Singular sibling (tag 3) is scale=0, must NOT corrupt tag 1 or tag 2.
        sealed.eval_at_sec(0.25, &mut frame);
        assert_affine_eq(
            tf_for(&frame, 1),
            DAffine3::from_translation(dvec3(1.0, 0.0, 7.0)),
        );
        assert_affine_eq(
            tf_for(&frame, 2),
            DAffine3::from_translation(dvec3(0.0, 0.0, 7.0)),
        );
        assert_eq!(
            tf_for(&frame, 3).transform_point3(dvec3(5.0, 6.0, 7.0)),
            dvec3(0.0, 0.0, 7.0)
        );

        // t = 3.5: post-window -> tag 1 holds full rotate(PI/2 around pivot (2,0,0)) + shift(Y*10);
        // tag 2 has hold_after=false so its shift snaps back to Identity (only outer Z+7 remains).
        sealed.eval_at_sec(3.5, &mut frame);
        let expected_tag1 = DAffine3::from_translation(dvec3(0.0, 0.0, 7.0))
            * DAffine3::from_translation(dvec3(0.0, 10.0, 0.0))
            * DAffine3::from_translation(pivot)
            * DAffine3::from_rotation_z(FRAC_PI_2)
            * DAffine3::from_translation(-pivot)
            * DAffine3::from_translation(dvec3(1.0, 0.0, 0.0));
        assert_affine_eq(tf_for(&frame, 1), expected_tag1);
        // Local origin (0,0,0) -> leaf (1,0,0) -> rotate +90deg around (2,0,0) => (2,-1,0) -> +Y*10 +Z*7 => (2,9,7).
        assert!(
            tf_for(&frame, 1)
                .transform_point3(DVec3::ZERO)
                .abs_diff_eq(dvec3(2.0, 9.0, 7.0), 1e-9)
        );

        sealed.eval_at_sec(2.0, &mut frame);
        assert_affine_eq(
            tf_for(&frame, 2),
            DAffine3::from_translation(dvec3(0.0, 0.0, 7.0)),
        );
    }

    #[test]
    fn scoped_interacts_cleanly_with_holds_lagged_and_outer_time_overrides() {
        // 1. Scoped inside AnimSequence::hold + outer Scoped wrapping the whole sequence.
        let mut seq = AnimSequence::new();
        seq.push(
            Static(1_u32)
                .with_duration(1.0)
                .with_scope(scope::shift(DVec3::X * 2.0)),
        )
        .hold(1.0);
        let wrapped = seq
            .with_scope(
                scope::scale_uniform(3.0, DVec3::ZERO)
                    .at(0.5)
                    .with_duration(1.0),
            )
            .with_duration(4.0) // remaps 0..2 -> 0..4
            .with_rate_func(ease_in_quad)
            .at(1.0); // places at 1..5

        let mut scene = RanimScene::new();
        scene.play(wrapped);
        let sealed = scene.seal();
        let mut frame = EvaluatedFrame::new();

        // At t = 4.0: local u = (4-1)/4 = 0.75, ease_in_quad(0.75) = 0.5625, content = 2 * 0.5625 = 1.125.
        // Inside seq: child is in hold_after (clamped to 1.0 -> inner shift = 2X).
        // Outer scale window is 0.5..1.5 -> at content 1.125, scale alpha = 0.625 -> factor = 1 + 2*0.625 = 2.25.
        sealed.eval_at_sec(4.0, &mut frame);
        let wt = frame.column::<WorldTransform>()[0].1.0;
        let expected =
            DAffine3::from_scale(DVec3::splat(2.25)) * DAffine3::from_translation(DVec3::X * 2.0);
        assert_affine_eq(wt, expected);

        // 2. Scoped wrapping AnimLagged: outer scope applies during leading and trailing holds.
        let lagged_scoped = lagged![
            0.5;
            Static(10_u32).with_duration(1.0),
            Static(20_u32).with_duration(1.0),
        ]
        .with_leading(LaggedFill::Hold)
        .with_trailing(LaggedFill::Hold)
        .with_scope(scope::transform_lerp(
            Rigid::IDENTITY,
            Rigid::from_translation(dvec3(0.0, 3.0, 0.0)),
        ));
        let mut scene = RanimScene::new();
        scene.play(lagged_scoped);
        let sealed = scene.seal();
        sealed.eval_at_sec(0.25, &mut frame);
        assert_eq!(frame.column::<u32>().len(), 2);
        // Both child 0 (body) and child 1 (leading hold) receive Y = 3 * (0.25 / 1.5) = 0.5.
        for (_, wt) in frame.column::<WorldTransform>() {
            assert_affine_eq(wt.0, DAffine3::from_translation(dvec3(0.0, 0.5, 0.0)));
        }

        // 3. Disabled Scoped node emits nothing.
        let mut scene = RanimScene::new();
        scene.play(
            Static(1_u32)
                .with_duration(1.0)
                .with_scope(scope::shift(DVec3::X))
                .with_enabled(false),
        );
        scene.seal().eval_at_sec(0.5, &mut frame);
        assert!(frame.is_empty());

        // 4. Pure closure returning WorldTransform directly via IntoScopeDef.
        let mut scene = RanimScene::new();
        scene.play(Static(1_u32).with_duration(2.0).with_scope(Pure::new(|a| {
            WorldTransform::new(Translation(DVec3::Y * a))
        })));
        scene.seal().eval_at_sec(1.0, &mut frame);
        assert_affine_eq(
            frame.column::<WorldTransform>()[0].1.0,
            DAffine3::from_translation(dvec3(0.0, 0.5, 0.0)),
        );
    }

    #[test]
    fn bake_audio_passes_through_scoped_and_never_plays_during_holds() {
        let tone = |secs: f64| {
            let pcm = vec![0.5_f32; (secs * MASTER_SAMPLE_RATE as f64) as usize];
            AudioClip::from_pcm(pcm, MASTER_SAMPLE_RATE, 1)
        };

        let audible_bounds = |scene: RanimScene| -> (f64, f64) {
            let sealed = scene.seal();
            let total = sealed.total_secs();
            let buf = sealed
                .into_evaluator(120.0)
                .mix_audio(total, MASTER_SAMPLE_RATE);
            let first = buf.iter().position(|s| s.abs() > 1e-4).expect("audible");
            let last = buf.len() - 1 - buf.iter().rev().position(|s| s.abs() > 1e-4).unwrap();
            (
                first as f64 / 2.0 / MASTER_SAMPLE_RATE as f64,
                last as f64 / 2.0 / MASTER_SAMPLE_RATE as f64,
            )
        };

        // Audio inside a Scoped container (shifted + duration-remapped + rate-warped).
        let mut scene = RanimScene::new();
        scene.play(
            seq![Static(1_u8).with_duration(1.0), Sound::new(tone(1.0))]
                .with_scope(scope::shift(DVec3::X))
                .with_rate_func(ease_in_quad)
                .at(0.5),
        );
        let (start, end) = audible_bounds(scene);
        let expected_start = 0.5 + 2.0 * 0.5_f64.sqrt();
        assert!((start - expected_start).abs() < 0.01, "start={start}");
        assert!((end - 2.5).abs() < 0.01, "end={end}");

        // Audio followed by AnimSequence::hold must NOT play during hold_after.
        let mut s = AnimSequence::new();
        s.push(stack![
            Static(1_u8).with_duration(1.0),
            Sound::new(tone(1.0)),
        ])
        .hold(2.0);
        let mut scene = RanimScene::new();
        scene.play(s);
        let (start, end) = audible_bounds(scene);
        assert!(start < 0.01, "start={start}");
        assert!(
            (end - 1.0).abs() < 0.01,
            "audio leaked into hold_after: end={end}"
        );

        // Audio inside AnimLagged with leading+trailing Hold must ONLY play in its body window [0.5, 1.5].
        let mut scene = RanimScene::new();
        scene.play(
            lagged![
                0.5;
                Static(1_u8).with_duration(1.0),
                Sound::new(tone(1.0)),
                Static(2_u8).with_duration(1.0),
            ]
            .with_leading(LaggedFill::Hold)
            .with_trailing(LaggedFill::Hold),
        );
        let (start, end) = audible_bounds(scene);
        assert!(
            (start - 0.5).abs() < 0.01,
            "audio leaked into hold_before: start={start}"
        );
        assert!(
            (end - 1.5).abs() < 0.01,
            "audio leaked into hold_after: end={end}"
        );
    }
}
