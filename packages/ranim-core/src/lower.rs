//! Pure-CPU lowering from arbitrary scene values into SoA [`EvaluatedFrame`] columns.
//!
//! Every evaluated animation output implements [`Lower`]. Composite containers
//! (`Vec`, `Option`, `[T; N]`, tuples, user structs with `#[derive(Lower)]`)
//! recursively lower their children under deterministic nested [`FrameItemId`]s,
//! while modifiers (such as [`Transformed`]) push ambient [`LowerScope`] state
//! (such as [`WorldTransform`]) onto [`LowerContext`]. When lowering reaches a
//! leaf, [`LowerContext::emit_leaf`] spawns one logical entity in
//! [`EvaluatedFrame`] and lets every active scope emit its components onto that
//! same entity.

use std::{
    any::{Any, TypeId},
    fmt,
    hash::{Hash, Hasher},
    sync::Arc,
};

use glam::{DAffine3, DMat4, DQuat, DVec2, DVec3, DVec4, Mat4, Quat, Vec2, Vec3, Vec4};

use crate::{
    animation::refs::TagId,
    color::{AlphaColor, ClearColor, Srgb},
    frame::{EvaluatedFrame, FrameItemId},
    transformed::Transformed,
};

pub use crate::frame::LeafEmitter;

/// High-bit marker distinguishing nested composite IDs from top-level root parts.
pub const NESTED_ID_MASK: u64 = 1u64 << 63;

const FNV_OFFSET_BASIS: u64 = 0xcbf29ce484222325;
const FNV_PRIME: u64 = 0x00000100000001b3;

/// Deterministic 64-bit FNV-1a hasher with fixed-width little-endian integers,
/// producing identical hashes on `wasm32` and 64-bit platforms.
struct Fnv64Hasher(u64);

impl Fnv64Hasher {
    #[inline]
    fn new(seed: u64) -> Self {
        Self(seed)
    }

    #[inline]
    fn write_byte(&mut self, byte: u8) {
        self.0 ^= u64::from(byte);
        self.0 = self.0.wrapping_mul(FNV_PRIME);
    }
}

impl Hasher for Fnv64Hasher {
    #[inline]
    fn finish(&self) -> u64 {
        self.0
    }

    #[inline]
    fn write(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            self.write_byte(byte);
        }
    }

    #[inline]
    fn write_u16(&mut self, i: u16) {
        self.write(&i.to_le_bytes());
    }

    #[inline]
    fn write_u32(&mut self, i: u32) {
        self.write(&i.to_le_bytes());
    }

    #[inline]
    fn write_u64(&mut self, i: u64) {
        self.write(&i.to_le_bytes());
    }

    #[inline]
    fn write_u128(&mut self, i: u128) {
        self.write(&i.to_le_bytes());
    }

    #[inline]
    fn write_usize(&mut self, i: usize) {
        self.write(&(i as u64).to_le_bytes());
    }

    #[inline]
    fn write_i16(&mut self, i: i16) {
        self.write(&i.to_le_bytes());
    }

    #[inline]
    fn write_i32(&mut self, i: i32) {
        self.write(&i.to_le_bytes());
    }

    #[inline]
    fn write_i64(&mut self, i: i64) {
        self.write(&i.to_le_bytes());
    }

    #[inline]
    fn write_i128(&mut self, i: i128) {
        self.write(&i.to_le_bytes());
    }

    #[inline]
    fn write_isize(&mut self, i: isize) {
        self.write(&(i as i64).to_le_bytes());
    }
}

/// Ambient scoped state propagated top-down during [`Lower::lower`].
///
/// Scopes live on [`LowerContext`] in a flat slot stack keyed by
/// [`LowerScope::slot_id`]. Nesting a scope of the same concrete type composes
/// via [`LowerScope::compose`]; nesting a different concrete type sharing the
/// same `slot_id()` overrides the outer scope cleanly and restores the previous
/// entry on exit.
pub trait LowerScope: Send + Sync + 'static {
    /// Slot identifier used for nesting composition and cross-type override.
    ///
    /// Defaults to `TypeId::of::<Self>()`. Mutually exclusive modifiers of
    /// different concrete types can return a shared marker slot `TypeId` so
    /// an inner modifier overrides an outer one across types.
    fn slot_id() -> TypeId
    where
        Self: Sized,
    {
        TypeId::of::<Self>()
    }

    /// Combine an outer (`parent`) value with an inner (`child`) value of the
    /// same concrete type in the same slot. Defaults to inner-overrides-outer.
    fn compose(parent: &Self, child: Self) -> Self
    where
        Self: Sized,
    {
        let _ = parent;
        child
    }

    /// Emit zero, one, or more components onto the logical entity created for
    /// a leaf.
    fn emit_to(&self, leaf: &mut LeafEmitter<'_>);
}

/// Generic scope-application protocol used by timeline
/// [`Scoped`](crate::animation::def_node::AnimDefNodeContent::Scoped) modifiers
/// and composite wrappers.
///
/// Every [`LowerScope`] implements `ApplyScope` automatically via
/// [`LowerContext::with_scope`]. Multi-slot modifiers (such as `BillboardMode`,
/// which resets [`WorldTransform`] while pushing `BillboardState`) implement
/// `ApplyScope` directly to push multiple coordinated scopes around `body`.
pub trait ApplyScope: Sized {
    /// Apply this scope to `ctx` for the duration of `body`.
    fn apply_scope(self, ctx: &mut LowerContext<'_>, body: &mut dyn FnMut(&mut LowerContext<'_>));
}

impl<S: LowerScope> ApplyScope for S {
    fn apply_scope(self, ctx: &mut LowerContext<'_>, body: &mut dyn FnMut(&mut LowerContext<'_>)) {
        ctx.with_scope(self, |ctx| body(ctx));
    }
}

/// Object-safe wrapper stored in [`LowerContext`]'s reusable scope stack.
trait ScopeEntry: Send + Sync {
    fn as_any(&self) -> &dyn Any;
    fn emit_to(&self, leaf: &mut LeafEmitter<'_>);
}

impl<S: LowerScope> ScopeEntry for S {
    fn as_any(&self) -> &dyn Any {
        self
    }

    fn emit_to(&self, leaf: &mut LeafEmitter<'_>) {
        LowerScope::emit_to(self, leaf);
    }
}

/// Reusable scope-stack storage for [`LowerContext`] so session drivers can
/// avoid reallocating the scope `Vec` on every frame.
#[derive(Default)]
pub(crate) struct LowerScopeBuf {
    scopes: Vec<(TypeId, Arc<dyn ScopeEntry>)>,
}

/// Immutable snapshot of the active [`LowerScope`] stack at a point in the scene tree.
///
/// Cloning a `ScopeSnapshot` is cheap (shallow `Arc` refcount increments).
#[derive(Clone, Default)]
pub struct ScopeSnapshot {
    scopes: Vec<(TypeId, Arc<dyn ScopeEntry>)>,
}

impl ScopeSnapshot {
    /// Read the active scope of concrete type `S`, if present in its slot.
    ///
    /// Looks up by [`LowerScope::slot_id`] and safely downcasts to `S`,
    /// returning `None` if another concrete type currently occupies the same
    /// slot (for example, `ResetWorldTransform` inside a `Billboard`).
    pub fn get<S: LowerScope>(&self) -> Option<&S> {
        let slot = S::slot_id();
        self.scopes
            .iter()
            .find(|(id, _)| *id == slot)
            .and_then(|(_, entry)| entry.as_any().downcast_ref::<S>())
    }

    /// Return the accumulated [`WorldTransform`] in this snapshot, or
    /// [`DAffine3::IDENTITY`] when absent.
    ///
    /// Note: inside a `Billboard` modifier, the [`WorldTransform`] slot is
    /// occupied by `ResetWorldTransform`, so this returns [`DAffine3::IDENTITY`]
    /// (or any billboard-local transform); the outer world anchor lives in
    /// `BillboardState`.
    pub fn world_transform(&self) -> DAffine3 {
        self.get::<WorldTransform>()
            .map_or(DAffine3::IDENTITY, |wt| wt.0)
    }
}

impl fmt::Debug for ScopeSnapshot {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ScopeSnapshot")
            .field("scope_count", &self.scopes.len())
            .finish()
    }
}

/// Accumulated tag identifiers propagated as a [`LowerScope`] whenever lowering
/// descends through `.tagged(...)` nodes.
///
/// Nesting merges parent and child tags in outer-to-inner order without
/// overwriting outer tags, so every emitted leaf carries all enclosing tag IDs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ItemTags(pub Vec<TagId>);

impl LowerScope for ItemTags {
    fn compose(parent: &Self, child: Self) -> Self {
        let mut tags = parent.0.clone();
        for tag in child.0 {
            if !tags.contains(&tag) {
                tags.push(tag);
            }
        }
        Self(tags)
    }

    fn emit_to(&self, leaf: &mut LeafEmitter<'_>) {
        leaf.insert(self.clone());
    }
}

/// Accumulated local-to-world affine transform propagated as a [`LowerScope`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WorldTransform(pub DAffine3);

impl WorldTransform {
    /// Construct a [`WorldTransform`] from any transform embedding into [`DAffine3`].
    pub fn new(transform: impl Into<DAffine3>) -> Self {
        Self(transform.into())
    }
}

impl Default for WorldTransform {
    fn default() -> Self {
        Self(DAffine3::IDENTITY)
    }
}

impl crate::traits::Interpolatable for WorldTransform {
    fn lerp(&self, target: &Self, t: f64) -> Self {
        Self(self.0.lerp(&target.0, t))
    }
}

impl LowerScope for WorldTransform {
    fn compose(parent: &Self, child: Self) -> Self {
        Self(parent.0 * child.0)
    }

    fn emit_to(&self, leaf: &mut LeafEmitter<'_>) {
        leaf.insert(*self);
    }
}

/// Stateful lowering context bridging evaluated animation values and
/// [`EvaluatedFrame`].
///
/// Holds a reusable scope stack (`Vec` without per-leaf `HashMap` allocations)
/// and tracks deterministic nested [`FrameItemId`]s.
pub struct LowerContext<'a> {
    frame: &'a mut EvaluatedFrame,
    source_id: usize,
    root_part: u64,
    nested_hash: Option<u64>,
    scopes: Vec<(TypeId, Arc<dyn ScopeEntry>)>,
}

impl<'a> LowerContext<'a> {
    /// Create a lowering context targeting `frame` at `(source_id, root_part)`.
    pub fn new(frame: &'a mut EvaluatedFrame, source_id: usize, root_part: u64) -> Self {
        Self {
            frame,
            source_id,
            root_part,
            nested_hash: None,
            scopes: Vec::new(),
        }
    }

    /// Create a lowering context reusing a previously allocated [`LowerScopeBuf`].
    pub(crate) fn with_buf(
        frame: &'a mut EvaluatedFrame,
        source_id: usize,
        root_part: u64,
        mut buf: LowerScopeBuf,
    ) -> Self {
        buf.scopes.clear();
        Self {
            frame,
            source_id,
            root_part,
            nested_hash: None,
            scopes: buf.scopes,
        }
    }

    /// Consume this context and return its scope buffer for reuse on later frames.
    pub(crate) fn into_buf(mut self) -> LowerScopeBuf {
        debug_assert!(
            self.scopes.is_empty(),
            "LowerContext scopes must be balanced before returning buffer"
        );
        self.scopes.clear();
        LowerScopeBuf {
            scopes: self.scopes,
        }
    }

    /// Current top-level animation source index.
    pub fn source_id(&self) -> usize {
        self.source_id
    }

    /// Re-target this context to a new `(source_id, root_part)` while reusing
    /// its internal scope buffer across leaves and sources within a frame.
    pub fn set_root(&mut self, source_id: usize, root_part: u64) {
        debug_assert!(
            self.scopes.is_empty(),
            "LowerContext scopes must be balanced before switching roots"
        );
        debug_assert!(
            self.nested_hash.is_none(),
            "LowerContext nested id must be balanced before switching roots"
        );
        self.source_id = source_id;
        self.root_part = root_part;
    }

    /// Return the current deterministic [`FrameItemId`].
    ///
    /// Without nesting, returns `(source_id, root_part)`. Inside one or more
    /// [`Self::with_id`] calls, returns `(source_id, hash | NESTED_ID_MASK)`.
    pub fn current_id(&self) -> FrameItemId {
        match self.nested_hash {
            Some(hash) => (self.source_id, hash | NESTED_ID_MASK),
            None => (self.source_id, self.root_part),
        }
    }

    /// Run `f` under a child identity derived deterministically from `key`.
    pub fn with_id<K: Hash, R>(&mut self, key: K, f: impl FnOnce(&mut Self) -> R) -> R {
        let prev = self.nested_hash;
        let mut hasher = match prev {
            Some(hash) => {
                let mut h = Fnv64Hasher::new(hash);
                h.write_byte(0xff);
                h
            }
            None => {
                let mut h = Fnv64Hasher::new(FNV_OFFSET_BASIS);
                h.write(&self.root_part.to_le_bytes());
                h.write_byte(0xff);
                h
            }
        };
        key.hash(&mut hasher);
        hasher.write_byte(0xfe);
        self.nested_hash = Some(hasher.finish());
        let result = f(self);
        self.nested_hash = prev;
        result
    }

    /// Push or compose a [`LowerScope`] for the duration of `f`, restoring the
    /// exact previous slot entry upon return (even for non-invertible values or
    /// cross-type slot overrides).
    pub fn with_scope<S: LowerScope, R>(&mut self, child: S, f: impl FnOnce(&mut Self) -> R) -> R {
        let slot = S::slot_id();
        if let Some(pos) = self.scopes.iter().position(|(id, _)| *id == slot) {
            let next: Arc<dyn ScopeEntry> =
                if let Some(parent) = self.scopes[pos].1.as_any().downcast_ref::<S>() {
                    Arc::new(S::compose(parent, child))
                } else {
                    Arc::new(child)
                };
            let prev = std::mem::replace(&mut self.scopes[pos].1, next);
            let result = f(self);
            self.scopes[pos].1 = prev;
            result
        } else {
            self.scopes.push((slot, Arc::new(child)));
            let result = f(self);
            self.scopes.pop();
            result
        }
    }

    /// Capture an immutable [`ScopeSnapshot`] of the currently active scope stack.
    pub fn snapshot_scopes(&self) -> ScopeSnapshot {
        ScopeSnapshot {
            scopes: self.scopes.clone(),
        }
    }

    /// Temporarily replace the active scope stack with `snapshot` for the
    /// duration of `f`, restoring the exact previous stack on exit.
    pub(crate) fn with_scope_snapshot<R>(
        &mut self,
        snapshot: &ScopeSnapshot,
        f: impl FnOnce(&mut Self) -> R,
    ) -> R {
        let prev = std::mem::replace(&mut self.scopes, snapshot.scopes.clone());
        let result = f(self);
        self.scopes = prev;
        result
    }

    /// Construct a child context targeting `frame` with the same identity path
    /// and a shallow clone of the currently active scopes.
    pub(crate) fn rebind_frame<'b>(&self, frame: &'b mut EvaluatedFrame) -> LowerContext<'b> {
        LowerContext {
            frame,
            source_id: self.source_id,
            root_part: self.root_part,
            nested_hash: self.nested_hash,
            scopes: self.scopes.clone(),
        }
    }

    /// Read the active scope of concrete type `S`, if present in its slot.
    pub fn get<S: LowerScope>(&self) -> Option<&S> {
        let slot = S::slot_id();
        self.scopes
            .iter()
            .find(|(id, _)| *id == slot)
            .and_then(|(_, entry)| entry.as_any().downcast_ref::<S>())
    }

    /// Emit all entities and columns of `frame` directly into the underlying
    /// target [`EvaluatedFrame`] (zero-clone move).
    pub(crate) fn append_frame(&mut self, frame: EvaluatedFrame) {
        self.frame.append(frame);
    }

    /// Take the currently accumulated [`EvaluatedFrame`] out of this context,
    /// leaving a fresh empty frame in its place for subsequent chunked writes.
    pub(crate) fn take_frame(&mut self) -> EvaluatedFrame {
        std::mem::take(self.frame)
    }

    /// Spawn a logical entity at [`Self::current_id`], insert `leaf_item`, and
    /// let every active [`LowerScope`] emit its components onto the same entity.
    pub fn emit_leaf<T: Send + Sync + 'static>(&mut self, leaf_item: T) {
        let id = self.current_id();
        let mut leaf = self.frame.spawn(id);
        leaf.insert(leaf_item);
        for (_, scope) in &self.scopes {
            scope.emit_to(&mut leaf);
        }
    }

    /// Spawn a logical entity at [`Self::current_id`] and insert only `value`,
    /// without invoking [`LowerScope::emit_to`] on active scopes.
    pub fn emit_raw<T: Send + Sync + 'static>(&mut self, value: T) {
        let id = self.current_id();
        let mut leaf = self.frame.spawn(id);
        leaf.insert(value);
    }
}

/// Pure-CPU lowering from a scene value into an [`EvaluatedFrame`].
///
/// Composite types recurse with [`LowerContext::with_id`] and
/// [`LowerContext::with_scope`]; leaf items emit themselves with
/// [`LowerContext::emit_leaf`].
pub trait Lower: Sized {
    /// Lower this value into `ctx`.
    fn lower(self, ctx: &mut LowerContext<'_>);
}

// MARK: Container Lower impls

impl Lower for () {
    fn lower(self, _ctx: &mut LowerContext<'_>) {}
}

impl<T: Lower> Lower for Option<T> {
    fn lower(self, ctx: &mut LowerContext<'_>) {
        if let Some(inner) = self {
            ctx.with_id(0u8, |ctx| inner.lower(ctx));
        }
    }
}

impl<T: Lower> Lower for Vec<T> {
    fn lower(self, ctx: &mut LowerContext<'_>) {
        for (idx, item) in self.into_iter().enumerate() {
            ctx.with_id(idx, |ctx| item.lower(ctx));
        }
    }
}

impl<T: Lower, const N: usize> Lower for [T; N] {
    fn lower(self, ctx: &mut LowerContext<'_>) {
        for (idx, item) in self.into_iter().enumerate() {
            ctx.with_id(idx, |ctx| item.lower(ctx));
        }
    }
}

impl<T: Lower> Lower for Box<T> {
    fn lower(self, ctx: &mut LowerContext<'_>) {
        (*self).lower(ctx);
    }
}

macro_rules! impl_lower_for_tuple {
    ($(($T:ident, $value:ident)),*) => {
        impl<$($T: Lower),*> Lower for ($($T,)*) {
            #[allow(unused_assignments)]
            fn lower(self, ctx: &mut LowerContext<'_>) {
                let ($($value,)*) = self;
                let mut idx: usize = 0;
                $(
                    ctx.with_id(idx, |ctx| $value.lower(ctx));
                    idx += 1;
                )*
            }
        }
    };
}

variadics_please::all_tuples!(impl_lower_for_tuple, 1, 15, T, value);

// MARK: Transformed Lower impl

impl<T: Lower, G: Into<DAffine3>> Lower for Transformed<T, G> {
    fn lower(self, ctx: &mut LowerContext<'_>) {
        ctx.with_scope(WorldTransform(self.transform.into()), |ctx| {
            self.inner.lower(ctx)
        });
    }
}

// MARK: Core leaf & scalar Lower impls

macro_rules! impl_lower_leaf {
    ($($ty:ty),* $(,)?) => {
        $(
            impl Lower for $ty {
                fn lower(self, ctx: &mut LowerContext<'_>) {
                    ctx.emit_leaf(self);
                }
            }
        )*
    };
}

impl_lower_leaf!(
    bool,
    char,
    i8,
    i16,
    i32,
    i64,
    i128,
    isize,
    u8,
    u16,
    u32,
    u64,
    u128,
    usize,
    f32,
    f64,
    String,
    Vec4,
    DVec4,
    DAffine3,
    Mat4,
    DMat4,
    Quat,
    DQuat,
    AlphaColor<Srgb>,
    ClearColor,
);

// MARK: Math point Lower impls (CPU-transformed via WorldTransform, emitted raw)

impl Lower for DVec3 {
    fn lower(self, ctx: &mut LowerContext<'_>) {
        let point = match ctx.get::<WorldTransform>() {
            Some(tf) => tf.0.transform_point3(self),
            None => self,
        };
        ctx.emit_raw(point);
    }
}

impl Lower for DVec2 {
    fn lower(self, ctx: &mut LowerContext<'_>) {
        let point = match ctx.get::<WorldTransform>() {
            Some(tf) => tf.0.transform_point3(self.extend(0.0)).truncate(),
            None => self,
        };
        ctx.emit_raw(point);
    }
}

impl Lower for Vec3 {
    fn lower(self, ctx: &mut LowerContext<'_>) {
        let point = match ctx.get::<WorldTransform>() {
            Some(tf) => tf.0.transform_point3(self.as_dvec3()).as_vec3(),
            None => self,
        };
        ctx.emit_raw(point);
    }
}

impl Lower for Vec2 {
    fn lower(self, ctx: &mut LowerContext<'_>) {
        let point = match ctx.get::<WorldTransform>() {
            Some(tf) => {
                tf.0.transform_point3(self.as_dvec2().extend(0.0))
                    .truncate()
                    .as_vec2()
            }
            None => self,
        };
        ctx.emit_raw(point);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::transformed::TransformedExt;
    use glam::{dvec2, dvec3, vec2, vec3};

    #[test]
    fn nested_transforms_compose_and_restore_across_singular_scale_zero() {
        let mut frame = EvaluatedFrame::new();
        let mut ctx = LowerContext::new(&mut frame, 0, 0);

        let outer = DAffine3::from_translation(dvec3(10.0, 0.0, 0.0));
        let singular = DAffine3::from_scale(DVec3::ZERO);
        let inner = DAffine3::from_translation(dvec3(0.0, 5.0, 0.0));

        ctx.with_scope(WorldTransform(outer), |ctx| {
            // Child 0: nested under singular scale = 0 (non-invertible!)
            ctx.with_id(0usize, |ctx| {
                ctx.with_scope(WorldTransform(singular), |ctx| {
                    ctx.with_scope(WorldTransform(inner), |ctx| {
                        1_u32.lower(ctx);
                    });
                });
            });
            // Sibling 1: must receive the exact restored `outer` transform, not NaN or zero!
            ctx.with_id(1usize, |ctx| {
                2_u32.lower(ctx);
            });
        });
        // Outside outer scope: no WorldTransform emitted.
        ctx.with_id(2usize, |ctx| {
            3_u32.lower(ctx);
        });

        let vals = frame.column::<u32>();
        let tfs = frame.column::<WorldTransform>();
        assert_eq!(vals.len(), 3);
        assert_eq!(tfs.len(), 2);

        let expected_singular = outer * singular * inner;
        assert_eq!(tfs[0].0, vals[0].0);
        assert!(tfs[0].1.0.abs_diff_eq(expected_singular, 1e-12));
        assert_eq!(
            tfs[0].1.0.transform_point3(dvec3(1.0, 2.0, 3.0)),
            dvec3(10.0, 0.0, 0.0)
        );

        assert_eq!(tfs[1].0, vals[1].0);
        assert!(tfs[1].1.0.abs_diff_eq(outer, 1e-12));
    }

    #[test]
    fn cross_type_shared_slot_overrides_and_restores_sibling_branch() {
        struct MaterialSlot;

        #[derive(Debug, Clone, Copy, PartialEq)]
        struct MatA(u32);

        #[derive(Debug, Clone, Copy, PartialEq)]
        struct MatB(u32);

        impl LowerScope for MatA {
            fn slot_id() -> TypeId {
                TypeId::of::<MaterialSlot>()
            }

            fn emit_to(&self, leaf: &mut LeafEmitter<'_>) {
                leaf.insert(*self);
            }
        }

        impl LowerScope for MatB {
            fn slot_id() -> TypeId {
                TypeId::of::<MaterialSlot>()
            }

            fn emit_to(&self, leaf: &mut LeafEmitter<'_>) {
                leaf.insert(*self);
            }
        }

        let mut frame = EvaluatedFrame::new();
        let mut ctx = LowerContext::new(&mut frame, 3, 0);

        ctx.with_scope(MatA(1), |ctx| {
            ctx.with_id(0usize, |ctx| {
                // Inner MatB shares MaterialSlot -> overrides MatA cleanly.
                ctx.with_scope(MatB(2), |ctx| {
                    assert!(ctx.get::<MatA>().is_none());
                    assert_eq!(ctx.get::<MatB>(), Some(&MatB(2)));
                    10_u32.lower(ctx);
                });
            });
            // Sibling branch restores MatA(1) without loss.
            ctx.with_id(1usize, |ctx| {
                assert_eq!(ctx.get::<MatA>(), Some(&MatA(1)));
                assert!(ctx.get::<MatB>().is_none());
                20_u32.lower(ctx);
            });
        });

        let vals = frame.column::<u32>();
        assert_eq!(vals.len(), 2);
        assert_eq!(frame.column::<MatB>(), &[(vals[0].0, MatB(2))]);
        assert_eq!(frame.column::<MatA>(), &[(vals[1].0, MatA(1))]);
    }

    #[test]
    fn math_points_apply_world_transform_on_cpu_and_emit_raw() {
        let mut frame = EvaluatedFrame::new();
        let mut ctx = LowerContext::new(&mut frame, 0, 0);

        let tf = DAffine3::from_translation(dvec3(2.0, 3.0, 4.0));
        (
            dvec3(1.0, 0.0, 0.0),
            dvec2(1.0, 2.0),
            vec3(0.0, 1.0, 0.0),
            vec2(3.0, 4.0),
        )
            .transformed(tf)
            .lower(&mut ctx);

        assert_eq!(frame.len(), 4);
        assert!(frame.column::<WorldTransform>().is_empty());
        assert_eq!(frame.column::<DVec3>()[0].1, dvec3(3.0, 3.0, 4.0));
        assert_eq!(frame.column::<DVec2>()[0].1, dvec2(3.0, 5.0));
        assert_eq!(frame.column::<Vec3>()[0].1, vec3(2.0, 4.0, 4.0));
        assert_eq!(frame.column::<Vec2>()[0].1, vec2(5.0, 7.0));
    }

    #[test]
    fn derive_lower_supports_composite_and_leaf_forms() {
        use ranim_macros::Lower;

        #[derive(Lower)]
        #[lower(leaf)]
        #[derive(Debug, PartialEq)]
        struct LeafTag<T>(T);

        #[derive(Lower)]
        struct NamedComposite<T> {
            first: T,
            second: Option<u32>,
        }

        #[derive(Lower)]
        struct TupleComposite(u32, u32);

        #[derive(Lower)]
        struct UnitComposite;

        #[derive(Lower)]
        enum Choice {
            Empty,
            One(u32),
            Pair { a: u32, b: u32 },
        }

        let mut frame = EvaluatedFrame::new();
        let mut ctx = LowerContext::new(&mut frame, 1, 0);

        NamedComposite {
            first: LeafTag(42_u8),
            second: Some(7),
        }
        .transformed(DAffine3::from_translation(DVec3::X))
        .lower(&mut ctx);

        ctx.set_root(1, 1);
        TupleComposite(10, 20).lower(&mut ctx);

        ctx.set_root(1, 2);
        UnitComposite.lower(&mut ctx);

        ctx.set_root(1, 3);
        vec![
            Choice::Empty,
            Choice::One(100),
            Choice::Pair { a: 200, b: 300 },
        ]
        .lower(&mut ctx);

        assert_eq!(frame.column::<LeafTag<u8>>().len(), 1);
        assert_eq!(frame.column::<LeafTag<u8>>()[0].1, LeafTag(42));
        // Both fields of NamedComposite inherited WorldTransform.
        assert_eq!(frame.column::<WorldTransform>().len(), 2);

        let u32s: Vec<u32> = frame.column::<u32>().iter().map(|(_, v)| *v).collect();
        assert_eq!(u32s, vec![7, 10, 20, 100, 200, 300]);

        // All entity IDs must be unique and nested ones must set NESTED_ID_MASK.
        let ids: std::collections::HashSet<_> = frame.entities().iter().map(|e| e.id).collect();
        assert_eq!(ids.len(), frame.len());
        assert!(
            frame
                .entities()
                .iter()
                .all(|e| e.id.1 & NESTED_ID_MASK != 0)
        );
    }
}
