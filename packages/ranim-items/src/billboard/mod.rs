//! Camera-facing billboard modifier and its optional render plugin.
//!
//! Wrapping any lowerable item in [`Billboard`] splits the transform hierarchy
//! around the billboard boundary:
//!
//! - Transforms **outside** [`Billboard`] determine the world-space anchor and
//!   scale (their rotation is replaced by the camera-facing orientation).
//! - Transforms **inside** [`Billboard`] apply in billboard-local space (for
//!   example local offset, in-plane spin, or local scaling).
//!
//! Because resolution updates `RenderTransform` generically after extraction,
//! every item type that consumes `RenderTransform` (vector items, meshes, and
//! custom render plugins alike) supports billboarding automatically.

#[cfg(feature = "render")]
mod render;
#[cfg(feature = "render")]
pub use render::{BillboardPlugin, RenderBillboard};

use std::{any::TypeId, ops::Range};

use ranim_core::{
    anchor::{Aabb, Centroid, Locate},
    animation::refs::{Sampled, SampledNode},
    color::{AlphaColor, Srgb},
    components::width::{StrokeWidthUnit, Width},
    glam::{DAffine3, DVec3},
    lower::{
        ApplyScope, LeafEmitter, Lower, LowerContext, LowerScope, ScopeSnapshot, WorldTransform,
    },
    traits::{
        Alignable, ApplyTransform, Empty, FillColor, Interpolatable, Opacity, Partial, StrokeColor,
        StrokeWidth,
    },
};

/// Orientation policy used to align a [`Billboard`] with the active camera.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum BillboardMode {
    /// Align strictly parallel to the camera's image plane (screen-aligned).
    ///
    /// Behaves identically under orthographic and perspective projections with
    /// no geometric singularities.
    #[default]
    ViewPlane,
    /// Orient the billboard's `+Z` face directly toward the camera eye point
    /// (`cam_pos - anchor`).
    ///
    /// Under orthographic or transitional cameras, automatically blends toward
    /// [`Self::ViewPlane`] according to `camera.perspective_blend` (matching
    /// `ViewPlane` exactly when `perspective_blend == 0.0`, avoiding origin
    /// coincidence or back-face flips). Safely falls back to an orthonormal
    /// frame derived from camera right when the view ray approaches `±cam_up`.
    Spherical,
    /// Rotate only around a fixed world-space axis (for example `DVec3::Y` in
    /// Y-up scenes or `DVec3::Z` in Z-up scenes) so local `+Y` remains aligned
    /// with the normalized axis while local `+Z` faces the camera as closely as
    /// possible.
    ///
    /// Degenerate inputs are handled without producing singular matrices:
    /// - A zero or non-finite axis falls back to [`Self::ViewPlane`].
    /// - When the view direction is collinear with the axis (such as looking
    ///   straight down the axis), local `+X` falls back to the camera right
    ///   vector projected perpendicular to the axis.
    Cylindrical(DVec3),
}

impl Interpolatable for BillboardMode {
    fn lerp(&self, target: &Self, t: f64) -> Self {
        match (*self, *target) {
            (Self::Cylindrical(a), Self::Cylindrical(b)) => Self::Cylindrical(a.lerp(b, t)),
            _ => {
                if t < 0.5 {
                    *self
                } else {
                    *target
                }
            }
        }
    }
}

/// Evaluated billboard state emitted onto each leaf lowered inside [`Billboard`].
///
/// When billboards are nested, the inner [`BillboardMode`] overrides the outer
/// mode while enclosing outer transforms accumulate
/// (`parent.outer_transform * child.outer_transform`), preserving placement
/// and scale from outer wrappers.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BillboardState {
    /// Active orientation mode for this leaf.
    pub mode: BillboardMode,
    /// World transform captured outside the enclosing [`Billboard`] wrapper(s).
    pub outer_transform: DAffine3,
}

impl LowerScope for BillboardState {
    fn compose(parent: &Self, child: Self) -> Self {
        Self {
            mode: child.mode,
            outer_transform: parent.outer_transform * child.outer_transform,
        }
    }

    fn emit_to(&self, leaf: &mut LeafEmitter<'_>) {
        leaf.insert(*self);
    }
}

/// Extension methods for inspecting [`BillboardState`] and outer billboard
/// anchors on [`ScopeSnapshot`], [`Sampled`], and [`SampledNode`].
pub trait BillboardScopeExt {
    /// Return the active [`BillboardState`] when inside a [`Billboard`] scope.
    fn billboard_state(&self) -> Option<&BillboardState>;

    /// Return the outer world transform captured outside the enclosing
    /// [`Billboard`], or `None` if not inside a billboard scope.
    fn billboard_outer_transform(&self) -> Option<DAffine3> {
        self.billboard_state().map(|state| state.outer_transform)
    }

    /// Return the effective world-space anchor transform: if inside a
    /// [`Billboard`], returns [`BillboardState::outer_transform`]; otherwise
    /// returns the accumulated [`WorldTransform`] (or [`DAffine3::IDENTITY`]).
    fn effective_world_transform(&self) -> DAffine3;
}

impl BillboardScopeExt for ScopeSnapshot {
    fn billboard_state(&self) -> Option<&BillboardState> {
        self.get::<BillboardState>()
    }

    fn effective_world_transform(&self) -> DAffine3 {
        self.billboard_outer_transform()
            .unwrap_or_else(|| self.world_transform())
    }
}

impl<T: 'static> BillboardScopeExt for Sampled<'_, T> {
    fn billboard_state(&self) -> Option<&BillboardState> {
        self.scopes().billboard_state()
    }

    fn effective_world_transform(&self) -> DAffine3 {
        self.scopes().effective_world_transform()
    }
}

impl BillboardScopeExt for SampledNode<'_> {
    fn billboard_state(&self) -> Option<&BillboardState> {
        self.scopes().billboard_state()
    }

    fn effective_world_transform(&self) -> DAffine3 {
        self.scopes().effective_world_transform()
    }
}

/// Private scope occupying the [`WorldTransform`] slot inside [`Billboard`].
///
/// Resets the inner subtree's accumulated [`WorldTransform`] to identity (so
/// inner [`Transformed`](ranim_core::transformed::Transformed) wrappers start
/// cleanly in billboard-local space) while explicitly emitting
/// `WorldTransform(DAffine3::IDENTITY)` when no inner transform is present.
/// Emitting identity explicitly ensures `ExtractPlugin<WorldTransform>` resets
/// `RenderTransform` to the clean local transform every frame before billboard
/// resolution overwrites it in place.
struct ResetWorldTransform;

impl LowerScope for ResetWorldTransform {
    fn slot_id() -> TypeId {
        TypeId::of::<WorldTransform>()
    }

    fn emit_to(&self, leaf: &mut LeafEmitter<'_>) {
        leaf.insert(WorldTransform::default());
    }
}

/// A wrapper that orients `inner` toward the active camera at render time.
///
/// Like [`Transformed`](ranim_core::transformed::Transformed),
/// [`VStyled`](crate::vitem::VStyled), and [`MStyled`](crate::mesh::MStyled),
/// [`Billboard`] does not implement `Deref` / `DerefMut`: access the wrapped
/// value via [`Self::inner`] and the orientation mode via [`Self::mode`].
#[derive(Debug, Clone, PartialEq)]
pub struct Billboard<T> {
    /// The wrapped item or composite container in billboard-local coordinates.
    pub inner: T,
    /// Orientation mode used when resolving the billboard against the camera.
    pub mode: BillboardMode,
}

impl<T> Billboard<T> {
    /// Wrap `inner` in a [`Billboard`] using [`BillboardMode::ViewPlane`].
    pub fn new(inner: T) -> Self {
        Self {
            inner,
            mode: BillboardMode::default(),
        }
    }

    /// Wrap `inner` in a [`Billboard`] using an explicit [`BillboardMode`].
    pub fn with_mode(inner: T, mode: BillboardMode) -> Self {
        Self { inner, mode }
    }

    /// Map the wrapped item while keeping [`Self::mode`] unchanged.
    pub fn map_inner<U>(self, f: impl FnOnce(T) -> U) -> Billboard<U> {
        Billboard {
            inner: f(self.inner),
            mode: self.mode,
        }
    }
}

/// Extension methods for wrapping a value in [`Billboard`].
pub trait BillboardExt: Sized {
    /// Wrap `self` in a [`Billboard`] using the default [`BillboardMode::ViewPlane`].
    fn billboard(self) -> Billboard<Self> {
        Billboard::new(self)
    }

    /// Wrap `self` in a [`Billboard`] using an explicit [`BillboardMode`].
    fn billboard_with(self, mode: BillboardMode) -> Billboard<Self> {
        Billboard::with_mode(self, mode)
    }
}

impl<T> BillboardExt for T {}

impl ApplyScope for BillboardMode {
    fn apply_scope(self, ctx: &mut LowerContext<'_>, body: &mut dyn FnMut(&mut LowerContext<'_>)) {
        let outer_transform = ctx
            .get::<WorldTransform>()
            .map_or(DAffine3::IDENTITY, |wt| wt.0);
        let state = BillboardState {
            mode: self,
            outer_transform,
        };
        ctx.with_scope(ResetWorldTransform, |ctx| {
            ctx.with_scope(state, |ctx| body(ctx));
        });
    }
}

impl<T: Lower> Lower for Billboard<T> {
    fn lower(self, ctx: &mut LowerContext<'_>) {
        let mut inner = Some(self.inner);
        self.mode.apply_scope(ctx, &mut |ctx| {
            if let Some(inner) = inner.take() {
                inner.lower(ctx);
            }
        });
    }
}

impl<T: Interpolatable> Interpolatable for Billboard<T> {
    fn lerp(&self, target: &Self, t: f64) -> Self {
        Self {
            inner: self.inner.lerp(&target.inner, t),
            mode: self.mode.lerp(&target.mode, t),
        }
    }
}

impl<T: Alignable> Alignable for Billboard<T> {
    fn is_aligned(&self, other: &Self) -> bool {
        self.inner.is_aligned(&other.inner)
    }

    fn align_with(&mut self, other: &mut Self) {
        self.inner.align_with(&mut other.inner);
    }
}

impl<T: Opacity> Opacity for Billboard<T> {
    fn set_opacity(&mut self, opacity: f32) -> &mut Self {
        self.inner.set_opacity(opacity);
        self
    }
}

impl<T: FillColor> FillColor for Billboard<T> {
    fn fill_color(&self) -> AlphaColor<Srgb> {
        self.inner.fill_color()
    }

    fn set_fill_color(&mut self, color: AlphaColor<Srgb>) -> &mut Self {
        self.inner.set_fill_color(color);
        self
    }

    fn set_fill_opacity(&mut self, opacity: f32) -> &mut Self {
        self.inner.set_fill_opacity(opacity);
        self
    }
}

impl<T: StrokeColor> StrokeColor for Billboard<T> {
    fn stroke_color(&self) -> AlphaColor<Srgb> {
        self.inner.stroke_color()
    }

    fn set_stroke_color(&mut self, color: AlphaColor<Srgb>) -> &mut Self {
        self.inner.set_stroke_color(color);
        self
    }

    fn set_stroke_opacity(&mut self, opacity: f32) -> &mut Self {
        self.inner.set_stroke_opacity(opacity);
        self
    }
}

impl<T: StrokeWidth> StrokeWidth for Billboard<T> {
    fn stroke_width(&self) -> f32 {
        self.inner.stroke_width()
    }

    fn apply_stroke_func(&mut self, f: impl for<'a> Fn(&'a mut [Width])) -> &mut Self {
        self.inner.apply_stroke_func(f);
        self
    }

    fn set_stroke_width(&mut self, width: f32) -> &mut Self {
        self.inner.set_stroke_width(width);
        self
    }

    fn stroke_width_unit(&self) -> StrokeWidthUnit {
        self.inner.stroke_width_unit()
    }

    fn set_stroke_width_unit(&mut self, unit: StrokeWidthUnit) -> &mut Self {
        self.inner.set_stroke_width_unit(unit);
        self
    }
}

impl<T: Partial> Partial for Billboard<T> {
    fn get_partial(&self, range: Range<f64>) -> Self {
        Self {
            inner: self.inner.get_partial(range),
            mode: self.mode,
        }
    }

    fn get_partial_closed(&self, range: Range<f64>) -> Self {
        Self {
            inner: self.inner.get_partial_closed(range),
            mode: self.mode,
        }
    }
}

impl<T: Empty> Empty for Billboard<T> {
    fn empty() -> Self {
        Self::new(T::empty())
    }
}

impl<T: Aabb> Aabb for Billboard<T> {
    fn aabb(&self) -> Option<[DVec3; 2]> {
        self.inner.aabb()
    }
}

impl<T> Locate<Billboard<T>> for Centroid
where
    Centroid: Locate<T>,
{
    fn locate(&self, target: &Billboard<T>) -> Option<DVec3> {
        self.locate(&target.inner)
    }
}

impl<T> Locate<Billboard<T>> for f64
where
    f64: Locate<T>,
{
    fn locate(&self, target: &Billboard<T>) -> Option<DVec3> {
        self.locate(&target.inner)
    }
}

impl<T, G> ApplyTransform<G> for Billboard<T>
where
    T: ApplyTransform<G>,
{
    fn apply(&mut self, transform: G) -> &mut Self {
        self.inner.apply(transform);
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ranim_core::{
        frame::EvaluatedFrame,
        glam::{DQuat, dvec3},
        traits::{Rigid, Translation},
        transformed::TransformedExt,
    };

    #[test]
    fn lower_splits_outer_and_inner_transforms_and_restores_siblings() {
        let outer = DAffine3::from_translation(dvec3(10.0, 2.0, -3.0));
        let inner = DAffine3::from_scale(dvec3(2.0, 3.0, 1.0));

        let mut frame = EvaluatedFrame::new();
        let mut ctx = LowerContext::new(&mut frame, 0, 0);

        // Tuple under outer:
        // 0: bare billboard (no inner transform -> emits identity WorldTransform)
        // 1: inner-transformed billboard (emits inner WorldTransform)
        // 2: plain sibling outside billboard (must see restored outer WorldTransform and no BillboardState)
        (
            1_u32.billboard(),
            2_u32
                .transformed(inner)
                .billboard_with(BillboardMode::Spherical),
            3_u32,
        )
            .transformed(outer)
            .lower(&mut ctx);

        let leaves = frame.column::<u32>();
        let wts = frame.column::<WorldTransform>();
        let bbs = frame.column::<BillboardState>();

        assert_eq!(leaves.len(), 3);
        assert_eq!(wts.len(), 3);
        assert_eq!(bbs.len(), 2);

        // Leaf 0: identity local WorldTransform + outer captured in BillboardState.
        assert_eq!(wts[0], (leaves[0].0, WorldTransform(DAffine3::IDENTITY)));
        assert_eq!(
            bbs[0],
            (
                leaves[0].0,
                BillboardState {
                    mode: BillboardMode::ViewPlane,
                    outer_transform: outer,
                }
            )
        );

        // Leaf 1: inner local WorldTransform + outer captured in BillboardState.
        assert_eq!(wts[1], (leaves[1].0, WorldTransform(inner)));
        assert_eq!(
            bbs[1],
            (
                leaves[1].0,
                BillboardState {
                    mode: BillboardMode::Spherical,
                    outer_transform: outer,
                }
            )
        );

        // Leaf 2 (sibling): restored outer WorldTransform, no BillboardState.
        assert_eq!(wts[2], (leaves[2].0, WorldTransform(outer)));
    }

    #[test]
    fn nested_billboards_override_mode_compose_outer_and_restore_siblings() {
        let outer = DAffine3::from(Translation(dvec3(5.0, 0.0, 0.0)));
        let mid = DAffine3::from(Rigid {
            rotation: DQuat::from_axis_angle(DVec3::Z, 0.5),
            translation: DVec3::Y,
        });
        let inner = DAffine3::from_scale(DVec3::splat(0.5));

        let mut frame = EvaluatedFrame::new();
        let mut ctx = LowerContext::new(&mut frame, 1, 0);

        (
            10_u32.billboard_with(BillboardMode::Cylindrical(DVec3::Z)),
            20_u32
                .transformed(inner)
                .billboard_with(BillboardMode::Spherical)
                .transformed(mid),
            30_u32,
        )
            .billboard_with(BillboardMode::ViewPlane)
            .transformed(outer)
            .lower(&mut ctx);

        let leaves = frame.column::<u32>();
        let wts = frame.column::<WorldTransform>();
        let bbs = frame.column::<BillboardState>();

        assert_eq!(leaves.len(), 3);
        assert_eq!(wts.len(), 3);
        assert_eq!(bbs.len(), 3);

        // Child 0: directly nested billboard keeps outer_transform, overrides mode.
        assert_eq!(wts[0].1, WorldTransform(DAffine3::IDENTITY));
        assert_eq!(
            bbs[0].1,
            BillboardState {
                mode: BillboardMode::Cylindrical(DVec3::Z),
                outer_transform: outer,
            }
        );

        // Child 1: intermediate `mid` composes onto outer_transform; `inner` stays local.
        assert_eq!(wts[1].1, WorldTransform(inner));
        assert_eq!(bbs[1].1.mode, BillboardMode::Spherical);
        assert!(bbs[1].1.outer_transform.abs_diff_eq(outer * mid, 1e-12));

        // Child 2: sibling restores outer ViewPlane + outer_transform + identity inner WT.
        assert_eq!(wts[2].1, WorldTransform(DAffine3::IDENTITY));
        assert_eq!(
            bbs[2].1,
            BillboardState {
                mode: BillboardMode::ViewPlane,
                outer_transform: outer,
            }
        );

        // Smoke-check BillboardMode::lerp for Cylindrical and mixed modes.
        let a = BillboardMode::Cylindrical(DVec3::Y);
        let b = BillboardMode::Cylindrical(DVec3::Z);
        assert_eq!(
            a.lerp(&b, 0.5),
            BillboardMode::Cylindrical(dvec3(0.0, 0.5, 0.5))
        );
        assert_eq!(
            BillboardMode::ViewPlane.lerp(&BillboardMode::Spherical, 0.25),
            BillboardMode::ViewPlane
        );
        assert_eq!(
            BillboardMode::ViewPlane.lerp(&BillboardMode::Spherical, 0.75),
            BillboardMode::Spherical
        );

        // Verify ApplyTransform forwards to inner.
        let mut wrapped = dvec3(1.0, 0.0, 0.0).billboard();
        wrapped.apply(DAffine3::from_rotation_translation(
            DQuat::from_rotation_z(std::f64::consts::FRAC_PI_2),
            dvec3(0.0, 2.0, 0.0),
        ));
        assert!(wrapped.inner.abs_diff_eq(dvec3(0.0, 3.0, 0.0), 1e-12));
    }

    #[test]
    fn scoped_vstyle_mstyle_and_billboard_mode_compose_on_timelines() {
        use crate::{
            mesh::{MStyle, Sphere},
            vitem::{VPath, VStyle, geometry::Square},
        };
        use ranim_core::{
            RanimScene,
            animation::{build::PlaybackExt, eval::Static, scope},
            color::palettes::manim,
            stack,
        };

        let outer_pos = dvec3(4.0, 2.0, 1.0);
        let inner_scale = DAffine3::from_scale(dvec3(2.0, 2.0, 1.0));

        let v_a = VStyle::default().with_fill_color(manim::BLUE_C);
        let v_b = VStyle::default().with_fill_color(manim::RED_C);
        let m_style = MStyle::default()
            .with_color(manim::GREEN_C)
            .with_flat_shading(true);

        let mut scene = RanimScene::new();
        scene.play(
            stack![
                Static(Square::new(1.0).transformed(inner_scale))
                    .with_duration(2.0)
                    .with_scope(BillboardMode::Spherical)
                    .with_scope(scope::lerp(v_a.clone(), v_b.clone())),
                Static(Sphere::new(0.5))
                    .with_duration(2.0)
                    .with_scope(m_style.clone()),
            ]
            .with_scope(scope::transform(Translation(outer_pos))),
        );

        let mut frame = EvaluatedFrame::new();
        scene.seal().eval_at_sec(1.0, &mut frame);

        // Square received VStyle (midpoint lerp), reset local WorldTransform (inner_scale),
        // and BillboardState capturing outer_pos.
        let vpaths = frame.column::<VPath>();
        assert_eq!(vpaths.len(), 1);
        let sq_id = vpaths[0].0;
        let sq_style = frame
            .column::<VStyle>()
            .iter()
            .find(|(id, _)| *id == sq_id)
            .expect("vstyle present")
            .1
            .clone();
        assert_eq!(sq_style, v_a.lerp(&v_b, 0.5));
        let sq_bb = frame
            .column::<BillboardState>()
            .iter()
            .find(|(id, _)| *id == sq_id)
            .expect("billboard state present")
            .1;
        assert_eq!(sq_bb.mode, BillboardMode::Spherical);
        assert!(
            sq_bb
                .outer_transform
                .abs_diff_eq(DAffine3::from_translation(outer_pos), 1e-12)
        );
        let sq_wt = frame
            .column::<WorldTransform>()
            .iter()
            .find(|(id, _)| *id == sq_id)
            .expect("local world transform present")
            .1;
        assert!(sq_wt.0.abs_diff_eq(inner_scale, 1e-12));

        // Sibling Sphere was NOT polluted by BillboardState and received outer_pos + MStyle.
        let meshes = frame.column::<crate::mesh::Mesh>();
        assert_eq!(meshes.len(), 1);
        let sp_id = meshes[0].0;
        assert!(
            frame
                .column::<BillboardState>()
                .iter()
                .all(|(id, _)| *id != sp_id)
        );
        let sp_mstyle = &frame
            .column::<MStyle>()
            .iter()
            .find(|(id, _)| *id == sp_id)
            .expect("mstyle present")
            .1;
        assert_eq!(*sp_mstyle, m_style);
        let sp_wt = frame
            .column::<WorldTransform>()
            .iter()
            .find(|(id, _)| *id == sp_id)
            .expect("sphere world transform present")
            .1;
        assert!(
            sp_wt
                .0
                .abs_diff_eq(DAffine3::from_translation(outer_pos), 1e-12)
        );
    }
}
