//! Cross-item references ([`ItemRef`], [`NodeRef`]), [`Derived`] nodes, and
//! [`DerivedScopeDef`] modifiers.
//!
//! This module provides declarative, dependency-tracked cross-item references
//! evaluated in two passes:
//!
//! 1. **Pass 1 (topological order)**: referenced tags ([`ItemRef<T>`],
//!    [`NodeRef`]), [`Derived`] nodes, and [`DerivedScopeDef`] tracks are
//!    evaluated in static dependency order into [`FrameRefStore`] without
//!    writing to the main [`EvaluatedFrame`].
//! 2. **Pass 2 (original tree order)**: the scene tree is walked in authored
//!    order, consuming cached [`CapturedValue`]s and moving pre-built
//!    `ChunkedSubFrame`s into the main [`EvaluatedFrame`] with zero cloning
//!    and exact `SceneOrder` preservation.
//!
//! Scenes containing no [`Derived`] or [`DerivedScopeDef`] nodes take the
//! `RefPlan::None` fast path (original single-pass evaluation with zero
//! overhead) while still validating tags and emitting [`ItemTags`].

use std::{
    any::TypeId,
    cell::RefCell,
    collections::{HashMap, HashSet, VecDeque},
    error::Error,
    fmt,
    hash::{Hash, Hasher},
    marker::PhantomData,
    ops::Range,
    rc::Rc,
    sync::atomic::{AtomicU64, Ordering},
};

use glam::{DAffine3, DVec3};

use crate::{
    anchor::Aabb,
    frame::{EvaluatedFrame, FrameEntity, FrameItemId},
    lower::{
        ApplyScope, ItemTags, Lower, LowerContext, LowerScope, LowerScopeBuf, ScopeSnapshot,
        WorldTransform,
    },
};

use super::{
    build::Unplaced,
    def_node::AnimDefNode,
    eval::CapturedValue,
    node::{AnimNode, LeafContent, NodeContent},
};

// MARK: TagId, ItemRef<T>, NodeRef, TagTarget

static NEXT_TAG_ID: AtomicU64 = AtomicU64::new(1);

/// Globally unique identifier for a tagged animation node.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TagId(u64);

impl TagId {
    /// Allocate a fresh globally unique tag identifier.
    pub fn new() -> Self {
        Self(NEXT_TAG_ID.fetch_add(1, Ordering::Relaxed))
    }

    /// Return the underlying raw numeric identifier.
    pub fn raw(self) -> u64 {
        self.0
    }
}

impl Default for TagId {
    fn default() -> Self {
        Self::new()
    }
}

impl fmt::Display for TagId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Tag#{}", self.0)
    }
}

/// Classification of a tag attached to a scene node.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TagKind {
    /// Strongly-typed single-value handle (`ItemRef<T>`).
    Item {
        /// Expected `TypeId` of the tagged leaf's `Eval::Output`.
        type_id: TypeId,
        /// Type name used in diagnostics and [`SealError::TypeMismatch`].
        type_name: &'static str,
    },
    /// Untyped lowered-subtree handle (`NodeRef`).
    Node,
}

/// Descriptor produced by handles accepted by `.tagged(...)`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TagSpec {
    /// Unique identifier of the tag.
    pub id: TagId,
    /// Whether the tag captures a typed single value or a lowered subtree.
    pub kind: TagKind,
}

/// Trait implemented by reference handles accepted by
/// [`PlaybackExt::tagged`](super::build::PlaybackExt::tagged) and
/// [`AnimDefNode::with_tag`].
pub trait TagTarget {
    /// Convert this handle into its [`TagSpec`].
    fn into_tag_spec(self) -> TagSpec;
}

/// Strongly-typed handle referencing a single evaluated value of type `T`
/// together with its enclosing [`ScopeSnapshot`].
///
/// `ItemRef<T>` implements `Clone`, `Copy`, `Debug`, `PartialEq`, `Eq`, and
/// `Hash` regardless of whether `T` implements those traits.
pub struct ItemRef<T: 'static> {
    id: TagId,
    _marker: PhantomData<fn() -> T>,
}

impl<T: 'static> ItemRef<T> {
    /// Create a new unique strongly-typed item reference handle.
    #[allow(clippy::new_without_default)]
    pub fn new() -> Self {
        Self {
            id: TagId::new(),
            _marker: PhantomData,
        }
    }

    /// Return this handle's unique [`TagId`].
    pub fn id(&self) -> TagId {
        self.id
    }
}

impl<T: 'static> Clone for ItemRef<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T: 'static> Copy for ItemRef<T> {}

impl<T: 'static> PartialEq for ItemRef<T> {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
    }
}

impl<T: 'static> Eq for ItemRef<T> {}

impl<T: 'static> Hash for ItemRef<T> {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.id.hash(state);
    }
}

impl<T: 'static> fmt::Debug for ItemRef<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "ItemRef<{}>({})", std::any::type_name::<T>(), self.id)
    }
}

impl<T: 'static> TagTarget for ItemRef<T> {
    fn into_tag_spec(self) -> TagSpec {
        TagSpec {
            id: self.id,
            kind: TagKind::Item {
                type_id: TypeId::of::<T>(),
                type_name: std::any::type_name::<T>(),
            },
        }
    }
}

/// Untyped handle referencing any animation subtree (`Leaf`, `Sequence`, `Stack`,
/// `Scoped`, etc.) and exposing its lowered [`EvaluatedFrame`] components and
/// enclosing [`ScopeSnapshot`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct NodeRef {
    id: TagId,
}

impl NodeRef {
    /// Create a new unique untyped subtree reference handle.
    #[allow(clippy::new_without_default)]
    pub fn new() -> Self {
        Self { id: TagId::new() }
    }

    /// Return this handle's unique [`TagId`].
    pub fn id(&self) -> TagId {
        self.id
    }
}

impl TagTarget for NodeRef {
    fn into_tag_spec(self) -> TagSpec {
        TagSpec {
            id: self.id,
            kind: TagKind::Node,
        }
    }
}

// MARK: Sampled & SampledNode

/// Read-only view of an active [`ItemRef<T>`] at the current frame.
pub struct Sampled<'a, T: 'static> {
    value: &'a T,
    scopes: &'a ScopeSnapshot,
}

impl<'a, T: 'static> Sampled<'a, T> {
    /// Borrow the evaluated value of the referenced item.
    pub fn value(&self) -> &'a T {
        self.value
    }

    /// Borrow the complete [`ScopeSnapshot`] active at the referenced item.
    pub fn scopes(&self) -> &'a ScopeSnapshot {
        self.scopes
    }

    /// Read a specific [`LowerScope`] from the referenced item's scope snapshot.
    pub fn scope<S: LowerScope>(&self) -> Option<&'a S> {
        self.scopes.get::<S>()
    }

    /// Return the accumulated [`WorldTransform`] at the referenced item, or
    /// [`DAffine3::IDENTITY`] when absent.
    ///
    /// See [`ScopeSnapshot::world_transform`] for behavior inside a `Billboard`.
    pub fn world_transform(&self) -> DAffine3 {
        self.scopes.world_transform()
    }
}

impl<T: 'static> Clone for Sampled<'_, T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T: 'static> Copy for Sampled<'_, T> {}

impl<T: fmt::Debug + 'static> fmt::Debug for Sampled<'_, T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Sampled")
            .field("value", self.value)
            .field("scopes", self.scopes)
            .finish()
    }
}

/// One segment of a [`ChunkedSubFrame`]: either a locally lowered
/// [`EvaluatedFrame`] chunk or a zero-copy link to an already-evaluated child
/// [`NodeRef`].
pub(crate) enum SubFrameChunk {
    Local(EvaluatedFrame),
    Link(TagId),
}

/// Chunked lowered output of a [`NodeRef`] subtree.
#[derive(Default)]
pub(crate) struct ChunkedSubFrame {
    chunks: Vec<SubFrameChunk>,
}

/// Zero-copy depth-first iterator over all local [`EvaluatedFrame`] chunks
/// belonging to a [`ChunkedSubFrame`], following nested `Link`s in tree order.
struct ChunkFrameIter<'a> {
    store: &'a FrameRefStore,
    stack: Vec<std::slice::Iter<'a, SubFrameChunk>>,
}

impl<'a> Iterator for ChunkFrameIter<'a> {
    type Item = &'a EvaluatedFrame;

    fn next(&mut self) -> Option<Self::Item> {
        while let Some(top) = self.stack.last_mut() {
            match top.next() {
                Some(SubFrameChunk::Local(frame)) => return Some(frame),
                Some(SubFrameChunk::Link(child_id)) => {
                    if let Some(child) = self.store.nodes.get(child_id) {
                        self.stack.push(child.subframe.chunks.iter());
                    }
                }
                None => {
                    self.stack.pop();
                }
            }
        }
        None
    }
}

/// O(E) zero-allocation iterator pairing each component `C` in an
/// [`EvaluatedFrame`] with the [`WorldTransform`] attached to the same logical
/// entity (or [`DAffine3::IDENTITY`] if none).
struct FrameColWithTransformIter<'a, C> {
    entities: &'a [FrameEntity],
    c_col: &'a [(FrameItemId, C)],
    tfs: &'a [(FrameItemId, WorldTransform)],
    e_idx: usize,
    c_idx: usize,
    tf_idx: usize,
    current_tf: DAffine3,
}

impl<'a, C: 'static> FrameColWithTransformIter<'a, C> {
    fn new(frame: &'a EvaluatedFrame) -> Self {
        Self {
            entities: frame.entities(),
            c_col: frame.column::<C>(),
            tfs: frame.column::<WorldTransform>(),
            e_idx: 0,
            c_idx: 0,
            tf_idx: 0,
            current_tf: DAffine3::IDENTITY,
        }
    }
}

impl<'a, C: 'static> Iterator for FrameColWithTransformIter<'a, C> {
    type Item = (&'a C, DAffine3);

    fn next(&mut self) -> Option<Self::Item> {
        if self.c_idx >= self.c_col.len() {
            return None;
        }
        if self.tfs.is_empty() {
            let item = &self.c_col[self.c_idx].1;
            self.c_idx += 1;
            return Some((item, DAffine3::IDENTITY));
        }
        loop {
            if let Some(prev_e) = self.e_idx.checked_sub(1).and_then(|i| self.entities.get(i))
                && self.c_col[self.c_idx].0 == prev_e.id
            {
                let item = &self.c_col[self.c_idx].1;
                self.c_idx += 1;
                return Some((item, self.current_tf));
            }
            let entity = self.entities.get(self.e_idx)?;
            self.e_idx += 1;
            if self.tf_idx < self.tfs.len() && self.tfs[self.tf_idx].0 == entity.id {
                self.current_tf = self.tfs[self.tf_idx].1.0;
                self.tf_idx += 1;
            } else {
                self.current_tf = DAffine3::IDENTITY;
            }
        }
    }
}

/// Transform a local axis-aligned bounding box `[min, max]` by an arbitrary
/// affine transform `tf`, returning the tight world-space AABB of the 8 corners.
fn transform_aabb(aabb: [DVec3; 2], tf: DAffine3) -> [DVec3; 2] {
    if tf == DAffine3::IDENTITY {
        return aabb;
    }
    let [min, max] = aabb;
    let mut out_min = DVec3::splat(f64::INFINITY);
    let mut out_max = DVec3::splat(f64::NEG_INFINITY);
    for x in [min.x, max.x] {
        for y in [min.y, max.y] {
            for z in [min.z, max.z] {
                let p = tf.transform_point3(DVec3::new(x, y, z));
                out_min = out_min.min(p);
                out_max = out_max.max(p);
            }
        }
    }
    [out_min, out_max]
}

/// Read-only view of an active [`NodeRef`] subtree at the current frame.
pub struct SampledNode<'a> {
    scopes: &'a ScopeSnapshot,
    subframe: &'a ChunkedSubFrame,
    store: &'a FrameRefStore,
}

impl<'a> SampledNode<'a> {
    /// Borrow the complete [`ScopeSnapshot`] active outside this node.
    pub fn scopes(&self) -> &'a ScopeSnapshot {
        self.scopes
    }

    /// Read a specific [`LowerScope`] from the outer scope snapshot.
    pub fn scope<S: LowerScope>(&self) -> Option<&'a S> {
        self.scopes.get::<S>()
    }

    /// Return the accumulated [`WorldTransform`] outside this node, or
    /// [`DAffine3::IDENTITY`] when absent.
    ///
    /// See [`ScopeSnapshot::world_transform`] for behavior inside a `Billboard`.
    pub fn world_transform(&self) -> DAffine3 {
        self.scopes.world_transform()
    }

    fn frames(&self) -> ChunkFrameIter<'a> {
        ChunkFrameIter {
            store: self.store,
            stack: vec![self.subframe.chunks.iter()],
        }
    }

    /// Zero-copy iterate over all lowered components of type `C` emitted inside
    /// this subtree in painter's order.
    pub fn iter<C: Send + Sync + 'static>(&self) -> impl Iterator<Item = (FrameItemId, &'a C)> {
        self.frames()
            .flat_map(|frame| frame.column::<C>().iter().map(|(id, c)| (*id, c)))
    }

    /// Zero-copy iterate over all lowered components of type `C` inside this
    /// subtree paired with each entity's accumulated [`WorldTransform`] (or
    /// [`DAffine3::IDENTITY`] when absent).
    pub fn iter_with_transform<C: Send + Sync + 'static>(
        &self,
    ) -> impl Iterator<Item = (&'a C, DAffine3)> {
        self.frames().flat_map(FrameColWithTransformIter::<C>::new)
    }

    /// Compute the merged world-space AABB across all components of type `C`
    /// in this subtree, transforming each entity's local AABB by its
    /// [`WorldTransform`].
    pub fn aabb_of<C: Aabb + Send + Sync + 'static>(&self) -> Option<[DVec3; 2]> {
        let mut acc: Option<[DVec3; 2]> = None;
        for (item, tf) in self.iter_with_transform::<C>() {
            let Some(local) = item.aabb() else {
                continue;
            };
            let world = transform_aabb(local, tf);
            acc = Some(match acc {
                Some([acc_min, acc_max]) => [acc_min.min(world[0]), acc_max.max(world[1])],
                None => world,
            });
        }
        acc
    }
}

impl Clone for SampledNode<'_> {
    fn clone(&self) -> Self {
        *self
    }
}

impl Copy for SampledNode<'_> {}

// MARK: FrameRefStore

enum CapturedItem {
    Owned {
        value: Option<CapturedValue>,
        scopes: ScopeSnapshot,
    },
    Alias {
        target: TagId,
        scopes: ScopeSnapshot,
    },
}

struct CapturedNode {
    scopes: ScopeSnapshot,
    subframe: ChunkedSubFrame,
}

/// Opaque per-frame store holding Pass 1 evaluated reference targets and caches.
///
/// Reused across frames by [`SceneEvaluator`](crate::SceneEvaluator) to avoid
/// reallocating internal tables. Passed to [`RefSet::resolve`] during Pass 1.
#[derive(Default)]
pub struct FrameRefStore {
    items: HashMap<TagId, CapturedItem>,
    nodes: HashMap<TagId, CapturedNode>,
    derived_cache: Vec<Option<CapturedValue>>,
    scope_cache: Vec<Option<ScopeSnapshot>>,
    scratch_frame: EvaluatedFrame,
}

impl FrameRefStore {
    /// Reset transient per-frame entries while retaining container capacities.
    pub(crate) fn clear(&mut self, num_derived: usize, num_derived_scopes: usize) {
        self.items.clear();
        self.nodes.clear();
        self.derived_cache.clear();
        self.derived_cache.resize_with(num_derived, || None);
        self.scope_cache.clear();
        self.scope_cache.resize_with(num_derived_scopes, || None);
        self.scratch_frame.clear();
    }

    /// Release per-frame payloads after Pass 2 finishes while keeping map/vec capacities.
    pub(crate) fn clear_transient(&mut self) {
        self.items.clear();
        self.nodes.clear();
        for slot in &mut self.derived_cache {
            *slot = None;
        }
        for slot in &mut self.scope_cache {
            *slot = None;
        }
        self.scratch_frame.clear();
    }

    fn resolve_item_ref<T: 'static>(&self, id: TagId) -> Option<Sampled<'_, T>> {
        let entry = self.items.get(&id)?;
        let (scopes, mut cur_id) = match entry {
            CapturedItem::Owned { value, scopes } => {
                let value = value.as_ref()?.downcast_ref::<T>()?;
                return Some(Sampled { value, scopes });
            }
            CapturedItem::Alias { target, scopes } => (scopes, *target),
        };
        loop {
            match self.items.get(&cur_id)? {
                CapturedItem::Owned { value, .. } => {
                    let value = value.as_ref()?.downcast_ref::<T>()?;
                    return Some(Sampled { value, scopes });
                }
                CapturedItem::Alias { target, .. } => cur_id = *target,
            }
        }
    }

    fn resolve_node_ref(&self, id: TagId) -> Option<SampledNode<'_>> {
        let entry = self.nodes.get(&id)?;
        Some(SampledNode {
            scopes: &entry.scopes,
            subframe: &entry.subframe,
            store: self,
        })
    }

    fn get_owned_item_value(&self, id: TagId) -> Option<&CapturedValue> {
        let mut cur = id;
        loop {
            match self.items.get(&cur)? {
                CapturedItem::Owned { value, .. } => return value.as_ref(),
                CapturedItem::Alias { target, .. } => cur = *target,
            }
        }
    }

    fn take_owned_item_value(&mut self, id: TagId) -> Option<CapturedValue> {
        let mut cur = id;
        loop {
            match self.items.get(&cur)? {
                CapturedItem::Owned { .. } => break,
                CapturedItem::Alias { target, .. } => cur = *target,
            }
        }
        match self.items.get_mut(&cur)? {
            CapturedItem::Owned { value, .. } => value.take(),
            CapturedItem::Alias { .. } => unreachable!(),
        }
    }
}

// MARK: RefSet

/// A set of one or more reference handles ([`ItemRef<T>`], [`NodeRef`], or
/// tuples of length 1..=8 mixing them freely) consumed by [`Derived`] or
/// [`DerivedScopeDef`].
pub trait RefSet: Clone + 'static {
    /// Sampled view passed to the derivation callback at frame evaluation time.
    type Sampled<'a>;

    /// Append all referenced [`TagId`]s into `out` for static dependency graph
    /// construction during [`RanimScene::try_seal`](crate::RanimScene::try_seal).
    fn collect_deps(&self, out: &mut Vec<TagId>);

    /// Resolve every referenced handle from `store`. Returns `None` if any
    /// dependency is inactive at the current frame.
    fn resolve<'a>(&self, store: &'a FrameRefStore) -> Option<Self::Sampled<'a>>;
}

impl<T: 'static> RefSet for ItemRef<T> {
    type Sampled<'a> = Sampled<'a, T>;

    fn collect_deps(&self, out: &mut Vec<TagId>) {
        out.push(self.id);
    }

    fn resolve<'a>(&self, store: &'a FrameRefStore) -> Option<Self::Sampled<'a>> {
        store.resolve_item_ref::<T>(self.id)
    }
}

impl RefSet for NodeRef {
    type Sampled<'a> = SampledNode<'a>;

    fn collect_deps(&self, out: &mut Vec<TagId>) {
        out.push(self.id);
    }

    fn resolve<'a>(&self, store: &'a FrameRefStore) -> Option<Self::Sampled<'a>> {
        store.resolve_node_ref(self.id)
    }
}

macro_rules! impl_ref_set_tuple {
    ($(($R:ident, $r:ident)),+ $(,)?) => {
        impl<$($R: RefSet),+> RefSet for ($($R,)+) {
            type Sampled<'a> = ($($R::Sampled<'a>,)+);

            fn collect_deps(&self, out: &mut Vec<TagId>) {
                let ($($r,)+) = self;
                $($r.collect_deps(out);)+
            }

            fn resolve<'a>(&self, store: &'a FrameRefStore) -> Option<Self::Sampled<'a>> {
                let ($($r,)+) = self;
                Some(($($r.resolve(store)?,)+))
            }
        }
    };
}

variadics_please::all_tuples!(impl_ref_set_tuple, 1, 8, R, r);

// MARK: Derived & DerivedScopeDef

trait DerivedEvalDyn {
    fn collect_deps(&self, out: &mut Vec<TagId>);
    fn output_type_id(&self) -> TypeId;
    fn output_type_name(&self) -> &'static str;
    fn eval_captured(&self, store: &FrameRefStore) -> Option<CapturedValue>;
}

trait DynDerivedDef {
    fn output_type_name(&self) -> &'static str;
    fn build(&self) -> Box<dyn DerivedEvalDyn>;
}

struct DerivedFromDef<R, O, F> {
    refs: R,
    f: Rc<F>,
    _marker: PhantomData<fn() -> O>,
}

struct DerivedFromRuntime<R, O, F> {
    refs: R,
    f: Rc<F>,
    _marker: PhantomData<fn() -> O>,
}

impl<R, O, F> DerivedEvalDyn for DerivedFromRuntime<R, O, F>
where
    R: RefSet,
    O: Lower + 'static,
    F: for<'a> Fn(R::Sampled<'a>) -> O + 'static,
{
    fn collect_deps(&self, out: &mut Vec<TagId>) {
        self.refs.collect_deps(out);
    }

    fn output_type_id(&self) -> TypeId {
        TypeId::of::<O>()
    }

    fn output_type_name(&self) -> &'static str {
        std::any::type_name::<O>()
    }

    fn eval_captured(&self, store: &FrameRefStore) -> Option<CapturedValue> {
        let sampled = self.refs.resolve(store)?;
        let out = (self.f)(sampled);
        Some(CapturedValue::new(out))
    }
}

impl<R, O, F> DynDerivedDef for DerivedFromDef<R, O, F>
where
    R: RefSet,
    O: Lower + 'static,
    F: for<'a> Fn(R::Sampled<'a>) -> O + 'static,
{
    fn output_type_name(&self) -> &'static str {
        std::any::type_name::<O>()
    }

    fn build(&self) -> Box<dyn DerivedEvalDyn> {
        Box::new(DerivedFromRuntime {
            refs: self.refs.clone(),
            f: Rc::clone(&self.f),
            _marker: PhantomData,
        })
    }
}

struct DerivedWithBaseDef<R, O, F> {
    refs: R,
    base: O,
    f: Rc<F>,
}

struct DerivedWithBaseRuntime<R, O, F> {
    refs: R,
    buf: RefCell<O>,
    f: Rc<F>,
}

impl<R, O, F> DerivedEvalDyn for DerivedWithBaseRuntime<R, O, F>
where
    R: RefSet,
    O: Lower + Clone + 'static,
    F: for<'a> Fn(&mut O, R::Sampled<'a>) + 'static,
{
    fn collect_deps(&self, out: &mut Vec<TagId>) {
        self.refs.collect_deps(out);
    }

    fn output_type_id(&self) -> TypeId {
        TypeId::of::<O>()
    }

    fn output_type_name(&self) -> &'static str {
        std::any::type_name::<O>()
    }

    fn eval_captured(&self, store: &FrameRefStore) -> Option<CapturedValue> {
        let sampled = self.refs.resolve(store)?;
        let mut buf = self.buf.borrow_mut();
        (self.f)(&mut buf, sampled);
        Some(CapturedValue::new_cloneable(buf.clone()))
    }
}

impl<R, O, F> DynDerivedDef for DerivedWithBaseDef<R, O, F>
where
    R: RefSet,
    O: Lower + Clone + 'static,
    F: for<'a> Fn(&mut O, R::Sampled<'a>) + 'static,
{
    fn output_type_name(&self) -> &'static str {
        std::any::type_name::<O>()
    }

    fn build(&self) -> Box<dyn DerivedEvalDyn> {
        Box::new(DerivedWithBaseRuntime {
            refs: self.refs.clone(),
            buf: RefCell::new(self.base.clone()),
            f: Rc::clone(&self.f),
        })
    }
}

/// Retained definition payload for [`AnimDefNodeContent::Derived`](super::def_node::AnimDefNodeContent::Derived).
pub struct DerivedDef {
    def: Box<dyn DynDerivedDef>,
}

impl DerivedDef {
    /// Display name of the derived output type.
    pub fn output_type_name(&self) -> &'static str {
        self.def.output_type_name()
    }

    pub(in crate::animation) fn build(&self) -> DerivedNode {
        DerivedNode {
            eval: self.def.build(),
            slot: 0,
        }
    }
}

/// Runtime payload for `NodeContent::Derived`.
pub(in crate::animation) struct DerivedNode {
    eval: Box<dyn DerivedEvalDyn>,
    pub(in crate::animation) slot: usize,
}

impl DerivedNode {
    pub(in crate::animation) fn collect_deps(&self, out: &mut Vec<TagId>) {
        self.eval.collect_deps(out);
    }

    pub(in crate::animation) fn output_type_id(&self) -> TypeId {
        self.eval.output_type_id()
    }

    pub(in crate::animation) fn output_type_name(&self) -> &'static str {
        self.eval.output_type_name()
    }

    pub(in crate::animation) fn eval_captured(
        &self,
        store: &FrameRefStore,
    ) -> Option<CapturedValue> {
        self.eval.eval_captured(store)
    }
}

/// A first-class derived animation node whose output is computed each frame
/// from one or more referenced items ([`ItemRef<T>`]) and/or subtrees
/// ([`NodeRef`]).
///
/// # Activity & Timing
///
/// - Whenever **any** referenced source is inactive at time `t`, the derived
///   node skips emission cleanly (disappearing together with its source).
///   During a source's `hold_before` / `hold_after`, the source remains active
///   and the derived node continues to follow it.
/// - Without an explicit `.with_duration(...)`, `.at(...)`, or placement in an
///   [`AnimSequence`](super::compose::sequence::AnimSequence), `Derived` uses
///   `auto_range`: [`RanimScene::try_seal`](crate::RanimScene::try_seal) sets
///   its window to the intersection of all referenced sources' active ranges
///   without artificially extending `total_secs`.
pub struct Derived {
    def: DerivedDef,
}

impl Derived {
    /// Construct a derived node that computes a fresh value `O` from `refs` on
    /// every active frame.
    pub fn from<R, O, F>(refs: R, f: F) -> Self
    where
        R: RefSet,
        O: Lower + 'static,
        F: for<'a> Fn(R::Sampled<'a>) -> O + 'static,
    {
        Self {
            def: DerivedDef {
                def: Box::new(DerivedFromDef {
                    refs,
                    f: Rc::new(f),
                    _marker: PhantomData,
                }),
            },
        }
    }

    /// Construct a derived node that retains a `base` template inside an
    /// internal `RefCell<O>` and updates it on every active frame.
    ///
    /// # Idempotence Contract
    ///
    /// The callback `f` **must** overwrite all derived state on `&mut O`
    /// idempotently from `sampled` rather than accumulating deltas across
    /// frames, because evaluation may jump arbitrarily forward or backward in
    /// time.
    pub fn with_base<R, O, F>(refs: R, base: O, f: F) -> Self
    where
        R: RefSet,
        O: Lower + Clone + 'static,
        F: for<'a> Fn(&mut O, R::Sampled<'a>) + 'static,
    {
        Self {
            def: DerivedDef {
                def: Box::new(DerivedWithBaseDef {
                    refs,
                    base,
                    f: Rc::new(f),
                }),
            },
        }
    }
}

impl Unplaced for Derived {}

impl From<Derived> for AnimDefNode {
    fn from(derived: Derived) -> Self {
        AnimDefNode::derived(derived.def)
    }
}

// MARK: DerivedScopeDef & DerivedScopeTrack

trait DerivedScopeEvalDyn {
    fn collect_deps(&self, out: &mut Vec<TagId>);
    fn scope_type_name(&self) -> &'static str;
    /// Evaluate the derived scope against `store`, apply it to `ctx`, and
    /// return the resulting composed [`ScopeSnapshot`] (or `None` if any
    /// dependency is inactive).
    fn eval_snapshot(
        &self,
        store: &FrameRefStore,
        ctx: &mut LowerContext<'_>,
    ) -> Option<ScopeSnapshot>;
}

trait DynDerivedScopeDef {
    fn scope_name(&self) -> &'static str;
    fn build(&self) -> Box<dyn DerivedScopeEvalDyn>;
}

struct DerivedScopeFnDef<R, S, F> {
    refs: R,
    f: Rc<F>,
    _marker: PhantomData<fn() -> S>,
}

struct DerivedScopeFnRuntime<R, S, F> {
    refs: R,
    f: Rc<F>,
    _marker: PhantomData<fn() -> S>,
}

impl<R, S, F> DerivedScopeEvalDyn for DerivedScopeFnRuntime<R, S, F>
where
    R: RefSet,
    S: ApplyScope + 'static,
    F: for<'a> Fn(R::Sampled<'a>) -> S + 'static,
{
    fn collect_deps(&self, out: &mut Vec<TagId>) {
        self.refs.collect_deps(out);
    }

    fn scope_type_name(&self) -> &'static str {
        std::any::type_name::<S>()
    }

    fn eval_snapshot(
        &self,
        store: &FrameRefStore,
        ctx: &mut LowerContext<'_>,
    ) -> Option<ScopeSnapshot> {
        let sampled = self.refs.resolve(store)?;
        let scope = (self.f)(sampled);
        let mut snapshot = None;
        scope.apply_scope(ctx, &mut |ctx| {
            snapshot = Some(ctx.snapshot_scopes());
        });
        snapshot
    }
}

impl<R, S, F> DynDerivedScopeDef for DerivedScopeFnDef<R, S, F>
where
    R: RefSet,
    S: ApplyScope + 'static,
    F: for<'a> Fn(R::Sampled<'a>) -> S + 'static,
{
    fn scope_name(&self) -> &'static str {
        std::any::type_name::<S>()
    }

    fn build(&self) -> Box<dyn DerivedScopeEvalDyn> {
        Box::new(DerivedScopeFnRuntime {
            refs: self.refs.clone(),
            f: Rc::clone(&self.f),
            _marker: PhantomData,
        })
    }
}

/// Retained definition for a derived scope modifier attached via
/// [`PlaybackExt::with_derived_scope`](super::build::PlaybackExt::with_derived_scope).
///
/// Shares [`ScopeDef`](super::scope::ScopeDef)'s window semantics: by default
/// active across the wrapped child's entire lifetime (`window: None`). When any
/// referenced source is inactive (or outside an explicit window), passes
/// through as **Identity** without hiding the wrapped child.
pub struct DerivedScopeDef {
    def: Box<dyn DynDerivedScopeDef>,
    /// Optional start offset in the enclosing `DerivedScoped` node's content seconds.
    pub offset_sec: Option<f64>,
    /// Optional duration in the enclosing `DerivedScoped` node's content seconds.
    pub duration_secs: Option<f64>,
    /// Whether to remain active after the explicit window ends (defaults to `true`).
    pub hold_after: bool,
    /// Optional explicit display name.
    pub scope_name: Option<&'static str>,
}

impl DerivedScopeDef {
    /// Create a derived scope definition from `refs` and a callback returning
    /// an [`ApplyScope`].
    pub fn new<R, S, F>(refs: R, f: F) -> Self
    where
        R: RefSet,
        S: ApplyScope + 'static,
        F: for<'a> Fn(R::Sampled<'a>) -> S + 'static,
    {
        Self {
            def: Box::new(DerivedScopeFnDef {
                refs,
                f: Rc::new(f),
                _marker: PhantomData,
            }),
            offset_sec: None,
            duration_secs: None,
            hold_after: true,
            scope_name: None,
        }
    }

    /// Set the scope's start offset in the enclosing node's local content seconds.
    pub fn at(mut self, offset_sec: f64) -> Self {
        assert!(
            offset_sec.is_finite(),
            "derived scope offset must be finite"
        );
        self.offset_sec = Some(offset_sec);
        self
    }

    /// Set the scope's active duration in the enclosing node's local content seconds.
    pub fn with_duration(mut self, secs: f64) -> Self {
        assert!(
            secs.is_finite() && secs >= 0.0,
            "derived scope duration must be finite and non-negative"
        );
        self.duration_secs = Some(secs);
        self
    }

    /// Configure whether the derived scope stays active after its explicit window ends.
    pub fn with_hold_after(mut self, hold_after: bool) -> Self {
        self.hold_after = hold_after;
        self
    }

    /// Override the scope's display name.
    pub fn with_name(mut self, name: &'static str) -> Self {
        self.scope_name = Some(name);
        self
    }

    /// Display name of this derived scope modifier.
    pub fn scope_name(&self) -> &'static str {
        self.scope_name.unwrap_or_else(|| self.def.scope_name())
    }

    /// Resolve this scope's local window against `content_duration_secs`.
    pub fn resolved_window(&self, content_duration_secs: f64) -> Option<Range<f64>> {
        if self.offset_sec.is_none() && self.duration_secs.is_none() {
            return None;
        }
        let start = self.offset_sec.unwrap_or(0.0);
        let end = match self.duration_secs {
            Some(duration) => start + duration,
            None => content_duration_secs.max(start),
        };
        assert!(
            start.is_finite() && end.is_finite() && (end - start).is_finite() && start <= end,
            "derived scope window must have finite bounds and non-negative duration"
        );
        Some(start..end)
    }

    pub(in crate::animation) fn build(&self, content_duration_secs: f64) -> DerivedScopeTrack {
        let window = self.resolved_window(content_duration_secs);
        let auto_window_end = self.offset_sec.is_some() && self.duration_secs.is_none();
        DerivedScopeTrack {
            eval: self.def.build(),
            window,
            auto_window_end,
            hold_after: self.hold_after,
            slot: 0,
        }
    }
}

/// Runtime payload for `NodeContent::DerivedScoped`.
pub(in crate::animation) struct DerivedScopeTrack {
    eval: Box<dyn DerivedScopeEvalDyn>,
    pub(in crate::animation) window: Option<Range<f64>>,
    pub(in crate::animation) auto_window_end: bool,
    hold_after: bool,
    pub(in crate::animation) slot: usize,
}

impl DerivedScopeTrack {
    pub(in crate::animation) fn collect_deps(&self, out: &mut Vec<TagId>) {
        self.eval.collect_deps(out);
    }

    pub(in crate::animation) fn scope_type_name(&self) -> &'static str {
        self.eval.scope_type_name()
    }

    fn window_active_at(&self, sec: f64, extent: f64) -> bool {
        let Some(window) = &self.window else {
            return true;
        };
        if sec < window.start {
            return false;
        }
        let duration = window.end - window.start;
        if sec > window.end
            || (!self.hold_after && duration > 0.0 && sec == window.end && sec < extent)
        {
            return self.hold_after;
        }
        true
    }

    fn eval_snapshot(
        &self,
        sec: f64,
        extent: f64,
        store: &FrameRefStore,
        ctx: &mut LowerContext<'_>,
    ) -> Option<ScopeSnapshot> {
        if !self.window_active_at(sec, extent) {
            return None;
        }
        self.eval.eval_snapshot(store, ctx)
    }
}

// MARK: SealError

/// Static validation errors returned by [`RanimScene::try_seal`](crate::RanimScene::try_seal).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SealError {
    /// A dependency cycle exists among tags, derived nodes, or derived scopes.
    Cycle {
        /// Ordered node descriptions tracing the detected cycle.
        chain: Vec<String>,
    },
    /// The same [`TagId`] was attached to more than one node in the scene tree.
    DuplicateTag {
        /// The duplicated tag identifier.
        id: TagId,
    },
    /// A [`Derived`] or [`DerivedScopeDef`] references a [`TagId`] not bound
    /// anywhere in the scene.
    DanglingRef {
        /// The unresolved tag identifier.
        id: TagId,
    },
    /// A strongly-typed [`ItemRef<T>`] was attached to a node whose output type
    /// does not match `T`.
    TypeMismatch {
        /// The mismatched tag identifier.
        id: TagId,
        /// Expected output type name from `ItemRef<T>`.
        expected: &'static str,
        /// Actual output type name encountered in the tagged subtree.
        found: &'static str,
    },
    /// A strongly-typed [`ItemRef<T>`] was attached to an ambiguous subtree
    /// (such as a multi-branch `Stack` or an empty/audio-only subtree).
    AmbiguousTypedTag {
        /// The ambiguous tag identifier.
        id: TagId,
    },
}

impl fmt::Display for SealError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SealError::Cycle { chain } => {
                write!(
                    f,
                    "dependency cycle detected while sealing scene: {}",
                    chain.join(" -> ")
                )
            }
            SealError::DuplicateTag { id } => {
                write!(f, "duplicate tag binding in scene: {id}")
            }
            SealError::DanglingRef { id } => {
                write!(f, "dangling reference to unbound tag in scene: {id}")
            }
            SealError::TypeMismatch {
                id,
                expected,
                found,
            } => {
                write!(
                    f,
                    "type mismatch on {id}: expected `{expected}`, found `{found}`"
                )
            }
            SealError::AmbiguousTypedTag { id } => {
                write!(
                    f,
                    "ambiguous strongly-typed tag {id}: ItemRef<T> cannot wrap a parallel multi-branch Stack or non-visual subtree (use NodeRef instead)"
                )
            }
        }
    }
}

impl Error for SealError {}

// MARK: Static Dependency Graph (RefPlan)

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct NodePath {
    source_id: usize,
    steps: Vec<usize>,
}

impl NodePath {
    fn is_strict_ancestor_of(&self, other: &Self) -> bool {
        self.source_id == other.source_id
            && self.steps.len() < other.steps.len()
            && other.steps.starts_with(&self.steps)
    }
}

#[derive(Clone, Copy, Debug)]
enum PlanNodeKind {
    ItemTag {
        tag_id: TagId,
        type_name: &'static str,
    },
    NodeTag {
        tag_id: TagId,
    },
    Derived {
        slot: usize,
        output_type_name: &'static str,
    },
    DerivedScope {
        slot: usize,
        scope_type_name: &'static str,
    },
}

struct PlanNode {
    path: NodePath,
    kind: PlanNodeKind,
    deps: Vec<TagId>,
}

impl PlanNode {
    fn label(&self) -> String {
        match self.kind {
            PlanNodeKind::ItemTag { tag_id, type_name } => {
                format!("ItemRef<{type_name}>({tag_id})")
            }
            PlanNodeKind::NodeTag { tag_id } => format!("NodeRef({tag_id})"),
            PlanNodeKind::Derived {
                output_type_name, ..
            } => format!("Derived<{output_type_name}>"),
            PlanNodeKind::DerivedScope {
                scope_type_name, ..
            } => format!("DerivedScope<{scope_type_name}>"),
        }
    }
}

pub(crate) struct RefGraph {
    nodes: Vec<PlanNode>,
    topo_order: Vec<usize>,
    /// Last topological step index at which any consumer reads a given `TagId`.
    /// Used so an enclosing `NodeRef` can move-consume an inner `ItemRef` when
    /// no later Pass 1 node needs to read it.
    last_consumer_step: HashMap<TagId, usize>,
    num_derived: usize,
    num_derived_scopes: usize,
}

/// Static evaluation plan produced by [`RanimScene::try_seal`](crate::RanimScene::try_seal).
pub(crate) enum RefPlan {
    /// No `Derived` or `DerivedScoped` nodes exist; use the zero-overhead
    /// single-pass `eval_at` fast path.
    None,
    /// Two-pass topological evaluation plan.
    Graph(RefGraph),
}

fn node_at<'a>(animations: &'a [AnimNode], path: &NodePath) -> &'a AnimNode {
    let mut cur = &animations[path.source_id];
    for &step in &path.steps {
        cur = &cur.children()[step];
    }
    cur
}

fn node_at_mut<'a>(animations: &'a mut [AnimNode], path: &NodePath) -> &'a mut AnimNode {
    let mut cur = &mut animations[path.source_id];
    for &step in &path.steps {
        cur = &mut cur.children_mut()[step];
    }
    cur
}

/// Validate that a subtree tagged with `ItemRef<T>` produces a single
/// unambiguous visual type matching `expected_id`.
fn validate_typed_tag_subtree(
    node: &AnimNode,
    tag_id: TagId,
    expected_id: TypeId,
    expected_name: &'static str,
) -> Result<bool, SealError> {
    match &node.content {
        NodeContent::Leaf(LeafContent::Anim(eval)) => {
            if eval.output_type_id() != expected_id {
                return Err(SealError::TypeMismatch {
                    id: tag_id,
                    expected: expected_name,
                    found: eval.output_type_name(),
                });
            }
            Ok(true)
        }
        NodeContent::Derived(d) => {
            if d.output_type_id() != expected_id {
                return Err(SealError::TypeMismatch {
                    id: tag_id,
                    expected: expected_name,
                    found: d.output_type_name(),
                });
            }
            Ok(true)
        }
        NodeContent::Leaf(LeafContent::Audio(_)) => Ok(false),
        NodeContent::Scoped { child, .. }
        | NodeContent::DerivedScoped { child, .. }
        | NodeContent::Tagged { child, .. } => {
            validate_typed_tag_subtree(child, tag_id, expected_id, expected_name)
        }
        NodeContent::Sequence(children) => {
            let mut has_visual = false;
            for child in children {
                if validate_typed_tag_subtree(child, tag_id, expected_id, expected_name)? {
                    has_visual = true;
                }
            }
            Ok(has_visual)
        }
        NodeContent::Stack(children) => {
            if children.len() != 1 {
                return Err(SealError::AmbiguousTypedTag { id: tag_id });
            }
            validate_typed_tag_subtree(&children[0], tag_id, expected_id, expected_name)
        }
    }
}

fn collect_plan_nodes(
    node: &mut AnimNode,
    source_id: usize,
    steps: &mut Vec<usize>,
    plan_nodes: &mut Vec<PlanNode>,
    tag_to_node: &mut HashMap<TagId, usize>,
    next_derived_slot: &mut usize,
    next_scope_slot: &mut usize,
) -> Result<(), SealError> {
    let path = NodePath {
        source_id,
        steps: steps.clone(),
    };
    match &mut node.content {
        NodeContent::Tagged { tag, child } => {
            let tag = *tag;
            if tag_to_node.contains_key(&tag.id) {
                return Err(SealError::DuplicateTag { id: tag.id });
            }
            let kind = match tag.kind {
                TagKind::Item { type_id, type_name } => {
                    let has_visual = validate_typed_tag_subtree(child, tag.id, type_id, type_name)?;
                    if !has_visual {
                        return Err(SealError::AmbiguousTypedTag { id: tag.id });
                    }
                    PlanNodeKind::ItemTag {
                        tag_id: tag.id,
                        type_name,
                    }
                }
                TagKind::Node => PlanNodeKind::NodeTag { tag_id: tag.id },
            };
            let idx = plan_nodes.len();
            tag_to_node.insert(tag.id, idx);
            plan_nodes.push(PlanNode {
                path,
                kind,
                deps: Vec::new(),
            });
            steps.push(0);
            collect_plan_nodes(
                child,
                source_id,
                steps,
                plan_nodes,
                tag_to_node,
                next_derived_slot,
                next_scope_slot,
            )?;
            steps.pop();
        }
        NodeContent::Derived(d) => {
            let slot = *next_derived_slot;
            *next_derived_slot += 1;
            d.slot = slot;
            let mut deps = Vec::new();
            d.collect_deps(&mut deps);
            plan_nodes.push(PlanNode {
                path,
                kind: PlanNodeKind::Derived {
                    slot,
                    output_type_name: d.output_type_name(),
                },
                deps,
            });
        }
        NodeContent::DerivedScoped { scope, child } => {
            let slot = *next_scope_slot;
            *next_scope_slot += 1;
            scope.slot = slot;
            let mut deps = Vec::new();
            scope.collect_deps(&mut deps);
            plan_nodes.push(PlanNode {
                path,
                kind: PlanNodeKind::DerivedScope {
                    slot,
                    scope_type_name: scope.scope_type_name(),
                },
                deps,
            });
            steps.push(0);
            collect_plan_nodes(
                child,
                source_id,
                steps,
                plan_nodes,
                tag_to_node,
                next_derived_slot,
                next_scope_slot,
            )?;
            steps.pop();
        }
        NodeContent::Scoped { child, .. } => {
            steps.push(0);
            collect_plan_nodes(
                child,
                source_id,
                steps,
                plan_nodes,
                tag_to_node,
                next_derived_slot,
                next_scope_slot,
            )?;
            steps.pop();
        }
        NodeContent::Stack(children) | NodeContent::Sequence(children) => {
            for (idx, child) in children.iter_mut().enumerate() {
                steps.push(idx);
                collect_plan_nodes(
                    child,
                    source_id,
                    steps,
                    plan_nodes,
                    tag_to_node,
                    next_derived_slot,
                    next_scope_slot,
                )?;
                steps.pop();
            }
        }
        NodeContent::Leaf(_) => {}
    }
    Ok(())
}

/// Extract an elementary cycle from directed adjacency list `depends_on`
/// (where `u -> v` means `u` depends on `v`) for diagnostics.
fn find_cycle_chain(plan_nodes: &[PlanNode], depends_on: &[Vec<usize>]) -> Vec<String> {
    let n = plan_nodes.len();
    // 0 = unvisited, 1 = on current stack, 2 = completely explored
    let mut color = vec![0u8; n];
    let mut stack = Vec::new();

    fn dfs(
        u: usize,
        depends_on: &[Vec<usize>],
        color: &mut [u8],
        stack: &mut Vec<usize>,
    ) -> Option<Vec<usize>> {
        color[u] = 1;
        stack.push(u);
        for &v in &depends_on[u] {
            if color[v] == 1 {
                let pos = stack.iter().position(|&x| x == v).unwrap();
                let mut cycle = stack[pos..].to_vec();
                cycle.push(v);
                return Some(cycle);
            }
            if color[v] == 0
                && let Some(cycle) = dfs(v, depends_on, color, stack)
            {
                return Some(cycle);
            }
        }
        stack.pop();
        color[u] = 2;
        None
    }

    for start in 0..n {
        if color[start] == 0
            && let Some(cycle) = dfs(start, depends_on, &mut color, &mut stack)
        {
            return cycle.into_iter().map(|i| plan_nodes[i].label()).collect();
        }
    }
    Vec::new()
}

/// Compute the active bounds of `node` in its parent's time coordinates,
/// tightening `Tagged`/`Scoped`/`DerivedScoped`/`Stack`/`Sequence` to their
/// active child extent when linear.
fn subtree_active_bounds(node: &AnimNode) -> Option<Range<f64>> {
    if !node.enabled {
        return None;
    }
    let own = node.active_range();
    if own.start == own.end && !node.end_inclusive {
        return None;
    }
    let map_child_bounds = |c_lo: f64, c_hi: f64| -> Range<f64> {
        if node.rate_func.is_some() || node.internal_time_secs <= 0.0 || node.duration_secs() <= 0.0
        {
            return own.clone();
        }
        let scale = node.duration_secs() / node.internal_time_secs;
        let lo = if c_lo <= 0.0 {
            node.time_range.start - node.hold_before
        } else {
            node.time_range.start + c_lo.min(node.internal_time_secs) * scale
        };
        let hi = if c_hi >= node.internal_time_secs {
            node.time_range.end + node.hold_after
        } else {
            node.time_range.start + c_hi.max(0.0) * scale
        };
        lo..hi
    };

    match &node.content {
        NodeContent::Leaf(_) | NodeContent::Derived(_) => Some(own),
        NodeContent::Tagged { child, .. }
        | NodeContent::Scoped { child, .. }
        | NodeContent::DerivedScoped { child, .. } => {
            let child_bounds = subtree_active_bounds(child)?;
            Some(map_child_bounds(child_bounds.start, child_bounds.end))
        }
        NodeContent::Stack(children) | NodeContent::Sequence(children) => {
            let mut min_start = f64::INFINITY;
            let mut max_end = f64::NEG_INFINITY;
            for child in children {
                if let Some(b) = subtree_active_bounds(child) {
                    min_start = min_start.min(b.start);
                    max_end = max_end.max(b.end);
                }
            }
            if min_start > max_end {
                return None;
            }
            Some(map_child_bounds(min_start, max_end))
        }
    }
}

/// Map the active bounds of the node at `path` up through all ancestors into
/// global scene seconds.
fn global_active_range(animations: &[AnimNode], path: &NodePath) -> Option<Range<f64>> {
    let mut range = subtree_active_bounds(node_at(animations, path))?;
    // Walk up from parent to root.
    for depth in (0..path.steps.len()).rev() {
        let anc_path = NodePath {
            source_id: path.source_id,
            steps: path.steps[..depth].to_vec(),
        };
        let anc = node_at(animations, &anc_path);
        if !anc.enabled {
            return None;
        }
        if anc.rate_func.is_some() || anc.internal_time_secs <= 0.0 || anc.duration_secs() <= 0.0 {
            range = anc.active_range();
        } else {
            let scale = anc.duration_secs() / anc.internal_time_secs;
            let lo = if range.start <= 0.0 {
                anc.time_range.start - anc.hold_before
            } else {
                anc.time_range.start + range.start.min(anc.internal_time_secs) * scale
            };
            let hi = if range.end >= anc.internal_time_secs {
                anc.time_range.end + anc.hold_after
            } else {
                anc.time_range.start + range.end.max(0.0) * scale
            };
            range = lo..hi;
        }
    }
    Some(range)
}

/// Map a global scene time range into the local content coordinates of the
/// parent of `path`.
fn global_to_parent_local(
    animations: &[AnimNode],
    path: &NodePath,
    global: Range<f64>,
) -> Range<f64> {
    let mut lo = global.start;
    let mut hi = global.end;
    let mut cur = &animations[path.source_id];
    for &step in &path.steps {
        if !cur.auto_range
            && cur.rate_func.is_none()
            && cur.duration_secs() > 0.0
            && cur.internal_time_secs > 0.0
        {
            let inv = cur.internal_time_secs / cur.duration_secs();
            lo = ((lo - cur.time_range.start) * inv).clamp(0.0, cur.internal_time_secs);
            hi = ((hi - cur.time_range.start) * inv).clamp(0.0, cur.internal_time_secs);
        }
        cur = &cur.children()[step];
    }
    lo..hi
}

/// After resolving an `auto_range` `Derived` node's window, expand any
/// enclosing auto-sized wrapper (`Scoped`, `Tagged`, `DerivedScoped`, `Stack`)
/// so the derived node is not clipped by an initial `0.0..0.0` wrapper span.
fn expand_auto_ancestors(animations: &mut [AnimNode], path: &NodePath, child_end: f64) {
    let mut required_end = child_end.max(0.0);
    for depth in (0..path.steps.len()).rev() {
        let anc_path = NodePath {
            source_id: path.source_id,
            steps: path.steps[..depth].to_vec(),
        };
        let anc = node_at_mut(animations, &anc_path);
        if !anc.auto_range {
            break;
        }
        if required_end > anc.time_range.end {
            anc.time_range.end = required_end;
        }
        if required_end > anc.internal_time_secs {
            anc.internal_time_secs = required_end;
        }
        let content_end = anc.internal_time_secs;
        match &mut anc.content {
            NodeContent::Scoped { scope, .. } => {
                if scope.auto_window_end
                    && let Some(window) = &mut scope.window
                {
                    window.end = content_end.max(window.start);
                }
            }
            NodeContent::DerivedScoped { scope, .. } => {
                if scope.auto_window_end
                    && let Some(window) = &mut scope.window
                {
                    window.end = content_end.max(window.start);
                }
            }
            _ => {}
        }
        required_end = anc.active_range().end.max(0.0);
    }
}

/// Analyze `animations`, validate all tag/reference constraints, resolve
/// `Derived` `auto_range` windows, and produce a [`RefPlan`].
pub(crate) fn build_ref_plan(animations: &mut [AnimNode]) -> Result<RefPlan, SealError> {
    let mut plan_nodes = Vec::new();
    let mut tag_to_node = HashMap::new();
    let mut next_derived_slot = 0usize;
    let mut next_scope_slot = 0usize;
    let mut steps = Vec::new();

    for (source_id, root) in animations.iter_mut().enumerate() {
        steps.clear();
        collect_plan_nodes(
            root,
            source_id,
            &mut steps,
            &mut plan_nodes,
            &mut tag_to_node,
            &mut next_derived_slot,
            &mut next_scope_slot,
        )?;
    }

    // No Derived / DerivedScope consumers -> single-pass fast path (tags were
    // still validated above, and `eval_at` still pushes `ItemTags`).
    if next_derived_slot == 0 && next_scope_slot == 0 {
        return Ok(RefPlan::None);
    }

    let n = plan_nodes.len();
    // `depends_on[u]` lists all `v` that MUST be evaluated BEFORE `u`.
    let mut depends_on: Vec<Vec<usize>> = vec![Vec::new(); n];
    // `dependents[v]` lists all `u` waiting on `v` (reverse edges for Kahn).
    let mut dependents: Vec<Vec<usize>> = vec![Vec::new(); n];
    let mut edge_set: HashSet<(usize, usize)> = HashSet::new();

    let mut add_dep = |u: usize, v: usize| {
        if edge_set.insert((u, v)) {
            depends_on[u].push(v);
            dependents[v].push(u);
        }
    };

    // Edge class 1: Derived / DerivedScope -> referenced TagIds.
    for (u, node) in plan_nodes.iter().enumerate() {
        for &dep_tag in &node.deps {
            let Some(&v) = tag_to_node.get(&dep_tag) else {
                return Err(SealError::DanglingRef { id: dep_tag });
            };
            add_dep(u, v);
        }
    }

    // Edge classes 2 & 3: containment relationships.
    // - Enclosing DerivedScope must run BEFORE any descendant PlanNode (edge 2).
    // - Enclosing NodeTag / ItemTag must run AFTER any descendant PlanNode (edge 3).
    for i in 0..n {
        for j in 0..n {
            if i == j {
                continue;
            }
            if plan_nodes[i]
                .path
                .is_strict_ancestor_of(&plan_nodes[j].path)
            {
                match plan_nodes[i].kind {
                    PlanNodeKind::DerivedScope { .. } => {
                        // Inner node `j` depends on outer DerivedScope `i`.
                        add_dep(j, i);
                    }
                    PlanNodeKind::NodeTag { .. } | PlanNodeKind::ItemTag { .. } => {
                        // Outer tag `i` depends on inner node `j`.
                        add_dep(i, j);
                    }
                    PlanNodeKind::Derived { .. } => {}
                }
            }
        }
    }

    // Kahn's topological sort. Prioritize non-NodeTag nodes ahead of NodeTags
    // when both are ready so consumers of an inner ItemRef run before its
    // enclosing NodeRef whenever possible (maximizing zero-clone moves).
    let mut in_degree: Vec<usize> = depends_on.iter().map(Vec::len).collect();
    let mut ready_fast: VecDeque<usize> = VecDeque::new();
    let mut ready_nodes: VecDeque<usize> = VecDeque::new();

    for (idx, &deg) in in_degree.iter().enumerate() {
        if deg == 0 {
            if matches!(plan_nodes[idx].kind, PlanNodeKind::NodeTag { .. }) {
                ready_nodes.push_back(idx);
            } else {
                ready_fast.push_back(idx);
            }
        }
    }

    let mut topo_order = Vec::with_capacity(n);
    while let Some(v) = ready_fast.pop_front().or_else(|| ready_nodes.pop_front()) {
        topo_order.push(v);
        for &u in &dependents[v] {
            in_degree[u] -= 1;
            if in_degree[u] == 0 {
                if matches!(plan_nodes[u].kind, PlanNodeKind::NodeTag { .. }) {
                    ready_nodes.push_back(u);
                } else {
                    ready_fast.push_back(u);
                }
            }
        }
    }

    if topo_order.len() < n {
        let chain = find_cycle_chain(&plan_nodes, &depends_on);
        return Err(SealError::Cycle { chain });
    }

    // Compute `last_consumer_step` for each TagId (including outer alias ItemTags).
    let mut last_consumer_step: HashMap<TagId, usize> = HashMap::new();
    for (step, &node_idx) in topo_order.iter().enumerate() {
        for &dep_tag in &plan_nodes[node_idx].deps {
            last_consumer_step
                .entry(dep_tag)
                .and_modify(|s| *s = (*s).max(step))
                .or_insert(step);
        }
    }
    // If an outer ItemTag wraps an inner ItemTag, propagate outer's last consumer
    // step to the inner ItemTag because the outer aliases the inner's value.
    for i in 0..n {
        if let PlanNodeKind::ItemTag {
            tag_id: outer_id, ..
        } = plan_nodes[i].kind
            && let Some(&outer_last) = last_consumer_step.get(&outer_id)
        {
            for j in 0..n {
                if let PlanNodeKind::ItemTag {
                    tag_id: inner_id, ..
                } = plan_nodes[j].kind
                    && plan_nodes[i]
                        .path
                        .is_strict_ancestor_of(&plan_nodes[j].path)
                {
                    last_consumer_step
                        .entry(inner_id)
                        .and_modify(|s| *s = (*s).max(outer_last))
                        .or_insert(outer_last);
                }
            }
        }
    }

    // Resolve `Derived` auto_range windows in topological order so chained
    // `Derived` nodes propagate resolved active windows cleanly.
    for &node_idx in &topo_order {
        if !matches!(plan_nodes[node_idx].kind, PlanNodeKind::Derived { .. }) {
            continue;
        }
        let path = &plan_nodes[node_idx].path;
        if !node_at(animations, path).auto_range {
            continue;
        }
        let mut inter_start = f64::NEG_INFINITY;
        let mut inter_end = f64::INFINITY;
        let mut all_active = true;
        for &dep_tag in &plan_nodes[node_idx].deps {
            let dep_node_idx = tag_to_node[&dep_tag];
            match global_active_range(animations, &plan_nodes[dep_node_idx].path) {
                Some(r) => {
                    inter_start = inter_start.max(r.start);
                    inter_end = inter_end.min(r.end);
                }
                None => {
                    all_active = false;
                    break;
                }
            }
        }
        if !all_active
            || inter_start > inter_end
            || !inter_start.is_finite()
            || !inter_end.is_finite()
        {
            let d_node = node_at_mut(animations, path);
            d_node.time_range = 0.0..0.0;
            d_node.end_inclusive = false;
        } else {
            let local = global_to_parent_local(animations, path, inter_start..inter_end);
            let active_end = {
                let d_node = node_at_mut(animations, path);
                d_node.time_range = local;
                d_node.end_inclusive = true;
                d_node.active_range().end
            };
            expand_auto_ancestors(animations, path, active_end);
        }
    }

    Ok(RefPlan::Graph(RefGraph {
        nodes: plan_nodes,
        topo_order,
        last_consumer_step,
        num_derived: next_derived_slot,
        num_derived_scopes: next_scope_slot,
    }))
}

// MARK: Two-Pass Evaluation

/// Walk from the scene root along `path` into `target_node`, applying every
/// ancestor's time remap, `with_id`, `ScopeTrack`, pre-evaluated
/// `DerivedScope`, and `ItemTags`. Invokes `on_target(target_node, sec, ctx)`
/// if and only if every ancestor and `target_node` itself is active.
fn walk_ancestors_to_target(
    node: &AnimNode,
    steps: &[usize],
    sec: f64,
    ctx: &mut LowerContext<'_>,
    scope_cache: &[Option<ScopeSnapshot>],
    on_target: &mut dyn FnMut(&AnimNode, f64, &mut LowerContext<'_>),
) {
    if !node.enabled || !node.active_at(sec) {
        return;
    }
    let Some((&step, rest)) = steps.split_first() else {
        on_target(node, sec, ctx);
        return;
    };
    let alpha = node.local_alpha(sec);
    let content = node.internal_time_secs * alpha;
    let extent = node.internal_time_secs;

    match &node.content {
        NodeContent::Stack(children) => {
            let child = &children[step];
            if child.contains_sec(content, extent) {
                ctx.with_id(step, |ctx| {
                    walk_ancestors_to_target(child, rest, content, ctx, scope_cache, on_target);
                });
            }
        }
        NodeContent::Sequence(children) => {
            let child = &children[step];
            if child.contains_sec(content, extent) {
                walk_ancestors_to_target(child, rest, content, ctx, scope_cache, on_target);
            }
        }
        NodeContent::Scoped { scope, child } => {
            if child.contains_sec(content, extent) {
                scope.eval_with(content, extent, ctx, &mut |ctx| {
                    walk_ancestors_to_target(child, rest, content, ctx, scope_cache, on_target);
                });
            }
        }
        NodeContent::DerivedScoped { scope, child } => {
            if child.contains_sec(content, extent) {
                if let Some(snapshot) = &scope_cache[scope.slot] {
                    ctx.with_scope_snapshot(snapshot, |ctx| {
                        walk_ancestors_to_target(child, rest, content, ctx, scope_cache, on_target);
                    });
                } else {
                    walk_ancestors_to_target(child, rest, content, ctx, scope_cache, on_target);
                }
            }
        }
        NodeContent::Tagged { tag, child } => {
            if child.contains_sec(content, extent) {
                ctx.with_scope(ItemTags(vec![tag.id]), |ctx| {
                    walk_ancestors_to_target(child, rest, content, ctx, scope_cache, on_target);
                });
            }
        }
        NodeContent::Leaf(_) | NodeContent::Derived(_) => {
            unreachable!("leaf/derived node cannot have child steps");
        }
    }
}

/// Descend inside an `ItemTag` to find its single active leaf or inner
/// `Derived` / inner `ItemTag`, applying any intermediate `Scoped` /
/// `DerivedScoped` / `Tagged` modifiers so `ScopeSnapshot` is exact.
fn capture_item_tag_inner(
    node: &AnimNode,
    sec: f64,
    ctx: &mut LowerContext<'_>,
    store: &mut FrameRefStore,
    scope_cache: &[Option<ScopeSnapshot>],
) -> Option<CapturedItem> {
    if !node.enabled || !node.active_at(sec) {
        return None;
    }
    let alpha = node.local_alpha(sec);
    let content = node.internal_time_secs * alpha;
    let extent = node.internal_time_secs;

    match &node.content {
        NodeContent::Leaf(LeafContent::Anim(eval)) => {
            let value = eval.eval_captured(alpha);
            let scopes = ctx.snapshot_scopes();
            Some(CapturedItem::Owned {
                value: Some(value),
                scopes,
            })
        }
        NodeContent::Derived(d) => {
            let value = store.derived_cache[d.slot].take()?;
            let scopes = ctx.snapshot_scopes();
            Some(CapturedItem::Owned {
                value: Some(value),
                scopes,
            })
        }
        NodeContent::Leaf(LeafContent::Audio(_)) => None,
        NodeContent::Tagged { tag, child } => {
            if !child.contains_sec(content, extent) {
                return None;
            }
            match tag.kind {
                TagKind::Item { .. } => {
                    if store.items.contains_key(&tag.id) {
                        let scopes = match store.items.get(&tag.id).unwrap() {
                            CapturedItem::Owned { scopes, .. }
                            | CapturedItem::Alias { scopes, .. } => scopes.clone(),
                        };
                        Some(CapturedItem::Alias {
                            target: tag.id,
                            scopes,
                        })
                    } else {
                        None
                    }
                }
                TagKind::Node => ctx.with_scope(ItemTags(vec![tag.id]), |ctx| {
                    capture_item_tag_inner(child, content, ctx, store, scope_cache)
                }),
            }
        }
        NodeContent::Scoped { scope, child } => {
            if !child.contains_sec(content, extent) {
                return None;
            }
            let mut result = None;
            scope.eval_with(content, extent, ctx, &mut |ctx| {
                result = capture_item_tag_inner(child, content, ctx, store, scope_cache);
            });
            result
        }
        NodeContent::DerivedScoped { scope, child } => {
            if !child.contains_sec(content, extent) {
                return None;
            }
            if let Some(snapshot) = &scope_cache[scope.slot] {
                ctx.with_scope_snapshot(snapshot, |ctx| {
                    capture_item_tag_inner(child, content, ctx, store, scope_cache)
                })
            } else {
                capture_item_tag_inner(child, content, ctx, store, scope_cache)
            }
        }
        NodeContent::Sequence(children) => {
            for child in children {
                if child.contains_sec(content, extent)
                    && let Some(captured) =
                        capture_item_tag_inner(child, content, ctx, store, scope_cache)
                {
                    return Some(captured);
                }
            }
            None
        }
        NodeContent::Stack(children) => {
            // Validated to have len == 1 for ItemTag.
            if let Some(child) = children.first()
                && child.contains_sec(content, extent)
            {
                ctx.with_id(0usize, |ctx| {
                    capture_item_tag_inner(child, content, ctx, store, scope_cache)
                })
            } else {
                None
            }
        }
    }
}

/// Evaluate a `NodeTag` subtree into a sequence of `Local` and `Link` chunks.
#[allow(clippy::too_many_arguments)]
fn eval_node_subtree_into_chunks(
    node: &AnimNode,
    sec: f64,
    ctx: &mut LowerContext<'_>,
    chunks: &mut Vec<SubFrameChunk>,
    store: &mut FrameRefStore,
    scope_cache: &[Option<ScopeSnapshot>],
    graph: &RefGraph,
    current_step: usize,
    active_item_tag: Option<TagId>,
) {
    if !node.enabled || !node.active_at(sec) {
        return;
    }
    let alpha = node.local_alpha(sec);
    let content = node.internal_time_secs * alpha;
    let extent = node.internal_time_secs;

    match &node.content {
        NodeContent::Stack(children) => {
            for (idx, child) in children.iter().enumerate() {
                if child.contains_sec(content, extent) {
                    ctx.with_id(idx, |ctx| {
                        eval_node_subtree_into_chunks(
                            child,
                            content,
                            ctx,
                            chunks,
                            store,
                            scope_cache,
                            graph,
                            current_step,
                            active_item_tag,
                        );
                    });
                }
            }
        }
        NodeContent::Sequence(children) => {
            for child in children {
                if child.contains_sec(content, extent) {
                    eval_node_subtree_into_chunks(
                        child,
                        content,
                        ctx,
                        chunks,
                        store,
                        scope_cache,
                        graph,
                        current_step,
                        active_item_tag,
                    );
                }
            }
        }
        NodeContent::Scoped { scope, child } => {
            if child.contains_sec(content, extent) {
                scope.eval_with(content, extent, ctx, &mut |ctx| {
                    eval_node_subtree_into_chunks(
                        child,
                        content,
                        ctx,
                        chunks,
                        store,
                        scope_cache,
                        graph,
                        current_step,
                        active_item_tag,
                    );
                });
            }
        }
        NodeContent::DerivedScoped { scope, child } => {
            if child.contains_sec(content, extent) {
                if let Some(snapshot) = &scope_cache[scope.slot] {
                    ctx.with_scope_snapshot(snapshot, |ctx| {
                        eval_node_subtree_into_chunks(
                            child,
                            content,
                            ctx,
                            chunks,
                            store,
                            scope_cache,
                            graph,
                            current_step,
                            active_item_tag,
                        );
                    });
                } else {
                    eval_node_subtree_into_chunks(
                        child,
                        content,
                        ctx,
                        chunks,
                        store,
                        scope_cache,
                        graph,
                        current_step,
                        active_item_tag,
                    );
                }
            }
        }
        NodeContent::Tagged { tag, child } => {
            if !child.contains_sec(content, extent) {
                return;
            }
            match tag.kind {
                TagKind::Node => {
                    // Flush preceding local chunk, then link child NodeRef zero-copy.
                    let prev = ctx.take_frame();
                    if !prev.is_empty() {
                        chunks.push(SubFrameChunk::Local(prev));
                    }
                    chunks.push(SubFrameChunk::Link(tag.id));
                }
                TagKind::Item { .. } => {
                    ctx.with_scope(ItemTags(vec![tag.id]), |ctx| {
                        eval_node_subtree_into_chunks(
                            child,
                            content,
                            ctx,
                            chunks,
                            store,
                            scope_cache,
                            graph,
                            current_step,
                            Some(tag.id),
                        );
                    });
                }
            }
        }
        NodeContent::Derived(d) => {
            if let Some(item_tag) = active_item_tag {
                let can_consume = graph
                    .last_consumer_step
                    .get(&item_tag)
                    .is_none_or(|&last| last < current_step);
                if can_consume {
                    if let Some(cap) = store.take_owned_item_value(item_tag) {
                        cap.lower(ctx);
                    }
                } else if let Some(cap) = store.get_owned_item_value(item_tag)
                    && !cap.try_clone_lower(ctx)
                    && let Some(fresh) = d.eval_captured(store)
                {
                    fresh.lower(ctx);
                }
            } else if let Some(cap) = store.derived_cache[d.slot].take() {
                cap.lower(ctx);
            }
        }
        NodeContent::Leaf(LeafContent::Anim(eval)) => {
            if let Some(item_tag) = active_item_tag {
                let can_consume = graph
                    .last_consumer_step
                    .get(&item_tag)
                    .is_none_or(|&last| last < current_step);
                if can_consume {
                    if let Some(cap) = store.take_owned_item_value(item_tag) {
                        cap.lower(ctx);
                    }
                } else if let Some(cap) = store.get_owned_item_value(item_tag)
                    && !cap.try_clone_lower(ctx)
                {
                    eval.eval_frame(alpha, ctx);
                }
            } else {
                eval.eval_frame(alpha, ctx);
            }
        }
        NodeContent::Leaf(LeafContent::Audio(_)) => {}
    }
}

/// Pass 2: walk the tree in authored order, consuming pre-evaluated items,
/// derived values, derived scopes, and chunked subframes.
pub(in crate::animation) fn eval_node_pass2(
    node: &AnimNode,
    sec: f64,
    ctx: &mut LowerContext<'_>,
    store: &mut FrameRefStore,
    active_item_tag: Option<TagId>,
) {
    if !node.enabled || !node.active_at(sec) {
        return;
    }
    let alpha = node.local_alpha(sec);
    let content = node.internal_time_secs * alpha;
    let extent = node.internal_time_secs;

    match &node.content {
        NodeContent::Stack(children) => {
            for (idx, child) in children.iter().enumerate() {
                if child.contains_sec(content, extent) {
                    ctx.with_id(idx, |ctx| {
                        eval_node_pass2(child, content, ctx, store, active_item_tag);
                    });
                }
            }
        }
        NodeContent::Sequence(children) => {
            for child in children {
                if child.contains_sec(content, extent) {
                    eval_node_pass2(child, content, ctx, store, active_item_tag);
                }
            }
        }
        NodeContent::Scoped { scope, child } => {
            if child.contains_sec(content, extent) {
                scope.eval_with(content, extent, ctx, &mut |ctx| {
                    eval_node_pass2(child, content, ctx, store, active_item_tag);
                });
            }
        }
        NodeContent::DerivedScoped { scope, child } => {
            if child.contains_sec(content, extent) {
                if let Some(snapshot) = store.scope_cache[scope.slot].clone() {
                    ctx.with_scope_snapshot(&snapshot, |ctx| {
                        eval_node_pass2(child, content, ctx, store, active_item_tag);
                    });
                } else {
                    eval_node_pass2(child, content, ctx, store, active_item_tag);
                }
            }
        }
        NodeContent::Tagged { tag, child } => {
            if !child.contains_sec(content, extent) {
                return;
            }
            match tag.kind {
                TagKind::Node => {
                    // Flush the pre-built ChunkedSubFrame once and do NOT
                    // recurse into children (preventing duplicate emission).
                    flush_node_ref(tag.id, ctx, store);
                }
                TagKind::Item { .. } => {
                    ctx.with_scope(ItemTags(vec![tag.id]), |ctx| {
                        eval_node_pass2(child, content, ctx, store, Some(tag.id));
                    });
                }
            }
        }
        NodeContent::Derived(d) => {
            if let Some(item_tag) = active_item_tag {
                if let Some(cap) = store.take_owned_item_value(item_tag) {
                    cap.lower(ctx);
                }
            } else if let Some(cap) = store.derived_cache[d.slot].take() {
                cap.lower(ctx);
            }
        }
        NodeContent::Leaf(LeafContent::Anim(eval)) => {
            if let Some(item_tag) = active_item_tag {
                if let Some(cap) = store.take_owned_item_value(item_tag) {
                    cap.lower(ctx);
                }
            } else {
                eval.eval_frame(alpha, ctx);
            }
        }
        NodeContent::Leaf(LeafContent::Audio(_)) => {}
    }
}

fn flush_node_ref(id: TagId, ctx: &mut LowerContext<'_>, store: &mut FrameRefStore) {
    let Some(captured_node) = store.nodes.remove(&id) else {
        return;
    };
    for chunk in captured_node.subframe.chunks {
        match chunk {
            SubFrameChunk::Local(frame) => ctx.append_frame(frame),
            SubFrameChunk::Link(child_id) => flush_node_ref(child_id, ctx, store),
        }
    }
}

/// Shared scene evaluation entry point used by both
/// [`SealedRanimScene::eval_at_sec`](crate::SealedRanimScene::eval_at_sec) and
/// [`SceneEvaluator::sample_at`](crate::SceneEvaluator::sample_at).
pub(crate) fn eval_scene_at(
    animations: &[AnimNode],
    ref_plan: &RefPlan,
    target_sec: f64,
    out: &mut EvaluatedFrame,
    scope_buf: LowerScopeBuf,
    ref_store: &mut FrameRefStore,
) -> LowerScopeBuf {
    out.clear();
    let graph = match ref_plan {
        RefPlan::None => {
            let mut ctx = LowerContext::with_buf(out, 0, 0, scope_buf);
            for (source_id, animation) in animations.iter().enumerate() {
                ctx.set_root(source_id, 0);
                animation.eval_at(target_sec, &mut ctx);
            }
            return ctx.into_buf();
        }
        RefPlan::Graph(graph) => graph,
    };

    ref_store.clear(graph.num_derived, graph.num_derived_scopes);
    let mut pass1_scope_buf = LowerScopeBuf::default();

    // Pass 1: evaluate all planned nodes in topological order without writing to `out`.
    for (topo_step, &plan_idx) in graph.topo_order.iter().enumerate() {
        let plan_node = &graph.nodes[plan_idx];
        let root = &animations[plan_node.path.source_id];
        let mut scratch = std::mem::take(&mut ref_store.scratch_frame);
        scratch.clear();
        let mut ctx = LowerContext::with_buf(
            &mut scratch,
            plan_node.path.source_id,
            0,
            std::mem::take(&mut pass1_scope_buf),
        );

        match plan_node.kind {
            PlanNodeKind::ItemTag { tag_id, .. } => {
                let mut captured: Option<CapturedItem> = None;
                let scope_cache = std::mem::take(&mut ref_store.scope_cache);
                walk_ancestors_to_target(
                    root,
                    &plan_node.path.steps,
                    target_sec,
                    &mut ctx,
                    &scope_cache,
                    &mut |target, sec, ctx| {
                        let NodeContent::Tagged { child, .. } = &target.content else {
                            unreachable!("ItemTag plan node must point to Tagged");
                        };
                        let alpha = target.local_alpha(sec);
                        let content = target.internal_time_secs * alpha;
                        if child.contains_sec(content, target.internal_time_secs) {
                            captured = capture_item_tag_inner(
                                child,
                                content,
                                ctx,
                                ref_store,
                                &scope_cache,
                            );
                        }
                    },
                );
                ref_store.scope_cache = scope_cache;
                if let Some(item) = captured {
                    ref_store.items.insert(tag_id, item);
                }
            }
            PlanNodeKind::NodeTag { tag_id } => {
                let mut captured: Option<CapturedNode> = None;
                let scope_cache = std::mem::take(&mut ref_store.scope_cache);
                walk_ancestors_to_target(
                    root,
                    &plan_node.path.steps,
                    target_sec,
                    &mut ctx,
                    &scope_cache,
                    &mut |target, sec, ctx| {
                        let NodeContent::Tagged { tag, child } = &target.content else {
                            unreachable!("NodeTag plan node must point to Tagged");
                        };
                        let alpha = target.local_alpha(sec);
                        let content = target.internal_time_secs * alpha;
                        if !child.contains_sec(content, target.internal_time_secs) {
                            return;
                        }
                        let outer_scopes = ctx.snapshot_scopes();
                        let mut chunks = Vec::new();
                        let mut local_frame = EvaluatedFrame::new();
                        ctx.with_scope(ItemTags(vec![tag.id]), |ctx| {
                            let mut chunk_ctx = ctx.rebind_frame(&mut local_frame);
                            eval_node_subtree_into_chunks(
                                child,
                                content,
                                &mut chunk_ctx,
                                &mut chunks,
                                ref_store,
                                &scope_cache,
                                graph,
                                topo_step,
                                None,
                            );
                            let tail = chunk_ctx.take_frame();
                            if !tail.is_empty() {
                                chunks.push(SubFrameChunk::Local(tail));
                            }
                        });
                        captured = Some(CapturedNode {
                            scopes: outer_scopes,
                            subframe: ChunkedSubFrame { chunks },
                        });
                    },
                );
                ref_store.scope_cache = scope_cache;
                if let Some(node) = captured {
                    ref_store.nodes.insert(tag_id, node);
                }
            }
            PlanNodeKind::Derived { slot, .. } => {
                let mut result: Option<CapturedValue> = None;
                walk_ancestors_to_target(
                    root,
                    &plan_node.path.steps,
                    target_sec,
                    &mut ctx,
                    &ref_store.scope_cache,
                    &mut |target, _sec, _ctx| {
                        let NodeContent::Derived(d) = &target.content else {
                            unreachable!("Derived plan node must point to Derived");
                        };
                        result = d.eval_captured(ref_store);
                    },
                );
                ref_store.derived_cache[slot] = result;
            }
            PlanNodeKind::DerivedScope { slot, .. } => {
                let mut snapshot: Option<ScopeSnapshot> = None;
                walk_ancestors_to_target(
                    root,
                    &plan_node.path.steps,
                    target_sec,
                    &mut ctx,
                    &ref_store.scope_cache,
                    &mut |target, sec, ctx| {
                        let NodeContent::DerivedScoped { scope, child } = &target.content else {
                            unreachable!("DerivedScope plan node must point to DerivedScoped");
                        };
                        let alpha = target.local_alpha(sec);
                        let content = target.internal_time_secs * alpha;
                        if child.contains_sec(content, target.internal_time_secs) {
                            snapshot = scope.eval_snapshot(
                                content,
                                target.internal_time_secs,
                                ref_store,
                                ctx,
                            );
                        }
                    },
                );
                ref_store.scope_cache[slot] = snapshot;
            }
        }

        pass1_scope_buf = ctx.into_buf();
        ref_store.scratch_frame = scratch;
    }

    // Pass 2: walk the tree in original authored order, emitting into `out`.
    let mut ctx = LowerContext::with_buf(out, 0, 0, scope_buf);
    for (source_id, animation) in animations.iter().enumerate() {
        ctx.set_root(source_id, 0);
        eval_node_pass2(animation, target_sec, &mut ctx, ref_store, None);
    }
    ref_store.clear_transient();
    ctx.into_buf()
}

#[cfg(test)]
mod tests {
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };

    use glam::{DAffine3, DVec3, dvec3};

    use super::*;
    use crate::{
        RanimScene,
        animation::{
            build::PlaybackExt,
            compose::{lagged::LaggedFill, sequence::AnimSequence},
            eval::{Static, iterative::Iterative, pure::Pure},
            scope,
        },
        frame::EvaluatedFrame,
        lagged,
        lower::{LeafEmitter, LowerScope, WorldTransform},
        seq, stack,
        traits::Translation,
    };

    #[derive(Clone, Debug, PartialEq)]
    struct StyleScope(u32);

    impl LowerScope for StyleScope {
        fn emit_to(&self, leaf: &mut LeafEmitter<'_>) {
            leaf.insert(self.clone());
        }
    }

    #[derive(Clone, Debug, PartialEq, ranim_macros::Lower)]
    #[lower(leaf)]
    struct DerivedOut {
        val: f64,
        world_x: f64,
        style: Option<u32>,
    }

    #[derive(Clone, Debug, PartialEq, ranim_macros::Lower)]
    #[lower(leaf)]
    struct BoxGeom {
        min: DVec3,
        max: DVec3,
    }

    impl Aabb for BoxGeom {
        fn aabb(&self) -> Option<[DVec3; 2]> {
            Some([self.min, self.max])
        }
    }

    fn order_of<C: 'static>(frame: &EvaluatedFrame, pred: impl Fn(&C) -> bool) -> usize {
        let id = frame
            .column::<C>()
            .iter()
            .find(|(_, v)| pred(v))
            .expect("component should exist")
            .0;
        frame
            .entities()
            .iter()
            .find(|e| e.id == id)
            .expect("entity should exist")
            .order
    }

    /// Test 1: Strongly-typed ItemRef<T> + outer Scoped(WorldTransform + custom style),
    /// with Derived authored BEFORE its source (rendered underneath) preserving SceneOrder (B < A),
    /// plus chained Derived with auto_range and outer scope.
    #[test]
    fn item_ref_derived_before_source_reads_scopes_and_preserves_scene_order() {
        let src_ref = ItemRef::<f64>::new();
        let mid_ref = ItemRef::<DerivedOut>::new();

        let mut scene = RanimScene::new();
        // Authored BEFORE source: B (order 0) -> C (order 1) -> A (order 2).
        scene.play(
            Derived::from(src_ref, |s| DerivedOut {
                val: *s.value() * 2.0,
                world_x: s.world_transform().translation.x,
                style: s.scope::<StyleScope>().map(|st| st.0),
            })
            .tagged(mid_ref),
        );
        scene.play(
            Derived::from(mid_ref, |m| m.value().val + m.value().world_x)
                .with_scope(StyleScope(99)),
        );
        scene.play(
            Pure::new(|alpha| 10.0 * alpha)
                .with_duration(2.0)
                .tagged(src_ref)
                .with_scope(scope::shift(dvec3(4.0, 0.0, 0.0)))
                .with_scope(StyleScope(7)),
        );

        let sealed = scene.try_seal().expect("scene must seal cleanly");
        assert_eq!(sealed.total_secs(), 2.0);

        let mut frame = EvaluatedFrame::new();
        sealed.eval_at_sec(1.0, &mut frame);

        // At t = 1.0 (alpha = 0.5): source = 5.0, shift.x = 2.0, style = 7.
        // Derived B = DerivedOut { val: 10.0, world_x: 2.0, style: Some(7) }.
        // Derived C = 12.0 (with StyleScope(99)).
        let derived_outs = frame.column::<DerivedOut>();
        assert_eq!(derived_outs.len(), 1);
        assert_eq!(
            derived_outs[0].1,
            DerivedOut {
                val: 10.0,
                world_x: 2.0,
                style: Some(7),
            }
        );

        let f64s = frame.column::<f64>();
        assert_eq!(f64s.len(), 2);
        // Chained derived (12.0) precedes source (5.0).
        assert!((f64s[0].1 - 12.0).abs() < 1e-9);
        assert!((f64s[1].1 - 5.0).abs() < 1e-9);
        assert_eq!(
            frame.get_component::<StyleScope>(f64s[0].0),
            Some(&StyleScope(99))
        );

        // Verify SceneOrder strictly follows tree authoring order: B (0) < C (1) < A (2).
        let order_b = order_of::<DerivedOut>(&frame, |_| true);
        let order_c = order_of::<f64>(&frame, |v| (*v - 12.0).abs() < 1e-9);
        let order_a = order_of::<f64>(&frame, |v| (*v - 5.0).abs() < 1e-9);
        assert_eq!((order_b, order_c, order_a), (0, 1, 2));
    }

    /// Test 2: Mixed tuple `(ItemRef<f64>, NodeRef)` dependency derivation.
    #[test]
    fn mixed_tuple_item_ref_and_node_ref_derivation() {
        let weight_ref = ItemRef::<f64>::new();
        let group_ref = NodeRef::new();

        let mut scene = RanimScene::new();
        scene.play(Pure::new(|a| 1.0 + a).with_duration(2.0).tagged(weight_ref));
        scene.play(
            stack![
                Static(BoxGeom {
                    min: dvec3(-1.0, -1.0, 0.0),
                    max: dvec3(1.0, 1.0, 0.0),
                })
                .with_duration(2.0),
                Static(BoxGeom {
                    min: dvec3(0.0, 0.0, 0.0),
                    max: dvec3(2.0, 2.0, 0.0),
                })
                .with_duration(2.0)
                .with_scope(scope::transform(Translation(dvec3(4.0, 0.0, 0.0)))),
            ]
            .tagged(group_ref),
        );
        scene.play(Derived::from((weight_ref, group_ref), |(w, g)| {
            let [min, max] = g.aabb_of::<BoxGeom>().expect("group has BoxGeom");
            let width = max.x - min.x;
            (*w.value() * width) as u32
        }));

        let sealed = scene.try_seal().unwrap();
        let mut frame = EvaluatedFrame::new();
        // At t = 1.0: weight = 1.5, group x-span = [-1, 6] => width = 7.0 => 10.5 -> 10u32.
        sealed.eval_at_sec(1.0, &mut frame);
        assert_eq!(frame.column::<u32>().len(), 1);
        assert_eq!(frame.column::<u32>()[0].1, 10);
    }

    /// Test 3 (core): Nested NodeRef inside NodeRef, and ItemRef<T> nested inside NodeRef
    /// where BOTH are read simultaneously by an external Derived. Verifies zero duplicate
    /// emission, zero lost entities, and strict painter's order.
    #[test]
    fn nested_node_refs_and_inner_item_ref_preserve_order_and_avoid_duplicate_emission() {
        let inner_item = ItemRef::<u32>::new();
        let inner_node = NodeRef::new();
        let outer_node = NodeRef::new();

        let mut scene = RanimScene::new();
        scene.play(
            stack![
                Static(1_u32).with_duration(2.0),
                stack![
                    Static(2_u32)
                        .with_duration(2.0)
                        .with_scope(scope::transform(Translation(dvec3(10.0, 0.0, 0.0))))
                        .tagged(inner_item),
                    Static(3_u32).with_duration(2.0),
                ]
                .tagged(inner_node),
                Static(4_u32).with_duration(2.0),
            ]
            .tagged(outer_node),
        );
        // Reads BOTH inner_item AND outer_node AND inner_node simultaneously!
        scene.play(Derived::from(
            (inner_item, inner_node, outer_node),
            |(item, inner, outer)| {
                let inner_vals: Vec<u32> = inner.iter::<u32>().map(|(_, &v)| v).collect();
                let outer_vals: Vec<u32> = outer.iter::<u32>().map(|(_, &v)| v).collect();
                format!(
                    "item={}@{}:inner={:?}:outer={:?}",
                    item.value(),
                    item.world_transform().translation.x,
                    inner_vals,
                    outer_vals
                )
            },
        ));

        let sealed = scene.try_seal().unwrap();
        let mut frame = EvaluatedFrame::new();
        sealed.eval_at_sec(1.0, &mut frame);

        // Exactly 4 u32 entities in strict order [1, 2, 3, 4], no duplicates, no drops.
        let vals: Vec<u32> = frame.column::<u32>().iter().map(|(_, v)| *v).collect();
        assert_eq!(vals, vec![1, 2, 3, 4]);
        let orders: Vec<usize> = frame.entities().iter().map(|e| e.order).collect();
        assert_eq!(orders, vec![0, 1, 2, 3, 4]);

        let summary = &frame.column::<String>()[0].1;
        assert_eq!(summary, "item=2@10:inner=[2, 3]:outer=[1, 2, 3, 4]");
    }

    /// Test 4: Inactive sources hide Derived, DerivedScope passes through Identity
    /// (without hiding child), holds keep sources active, and auto_range intersects
    /// source active ranges without extending scene total_secs.
    #[test]
    fn inactive_sources_holds_derived_scope_identity_and_auto_range() {
        let a_ref = ItemRef::<f64>::new();
        let b_ref = ItemRef::<f64>::new();

        // Source A: active on [1.0, 3.0] via 1.0 body + 1.0 hold_after.
        let mut seq_a = AnimSequence::new();
        seq_a
            .push(Pure::new(|a| 10.0 * a).with_duration(1.0))
            .hold(1.0);

        // Source B: active on [0.0, 4.0] via lagged leading hold_before on child 1.
        // Use a simple sequence shifted to [2.0, 4.0] with explicit leading hold via lagged.
        let lagged_b = lagged![
            0.5;
            Static(0_u8).with_duration(2.0),
            Pure::new(|a| 100.0 + 10.0 * a)
                .with_duration(2.0)
                .tagged(b_ref),
        ]
        .with_leading(LaggedFill::Hold)
        .with_trailing(LaggedFill::Empty);
        // Child 1 has time_range 1.0..3.0, hold_before 1.0 => active_range 0.0..3.0!
        // Wait: let's also have source A at 1.0..3.0, so intersection is 1.0..3.0,
        // and source A is inactive before 1.0 and after 3.0!

        let mut scene = RanimScene::new();
        scene.play(seq_a.at(1.0).tagged(a_ref)); // active [1.0, 3.0]
        scene.play(lagged_b); // b_ref active [0.0, 3.0] (hold_before on [0.0, 1.0])
        // auto_range Derived on (a_ref, b_ref) -> intersection [1.0, 3.0], does not lengthen total_secs.
        scene.play(Derived::from((a_ref, b_ref), |(a, b)| {
            (*a.value() + *b.value()) as i64
        }));
        // DerivedScope following a_ref wrapping a persistent [0.0, 4.0] item:
        // when a_ref is inactive (t=0.5, t=3.5), item MUST remain visible with IDENTITY transform.
        scene.play(
            Static(77_u16)
                .with_duration(4.0)
                .with_derived_scope(a_ref, |a| {
                    WorldTransform(DAffine3::from_translation(dvec3(*a.value(), 0.0, 0.0)))
                }),
        );

        let sealed = scene.try_seal().unwrap();
        assert_eq!(sealed.total_secs(), 4.0);

        let mut frame = EvaluatedFrame::new();
        let tf_of_77 = |f: &EvaluatedFrame| -> DAffine3 {
            let id = f.column::<u16>()[0].0;
            f.get_component::<WorldTransform>(id)
                .map_or(DAffine3::IDENTITY, |wt| wt.0)
        };

        // t = 0.5: a_ref inactive (b_ref in hold_before), Derived skipped,
        // DerivedScope passes through Identity (77_u16 still visible at origin!).
        sealed.eval_at_sec(0.5, &mut frame);
        assert!(frame.column::<i64>().is_empty());
        assert_eq!(frame.column::<u16>().len(), 1);
        assert_eq!(tf_of_77(&frame), DAffine3::IDENTITY);

        // t = 1.5: a_ref = 5.0 (body), b_ref = 102.5 (body at alpha=0.25) -> Derived = 107.
        sealed.eval_at_sec(1.5, &mut frame);
        assert_eq!(frame.column::<i64>().len(), 1);
        assert_eq!(frame.column::<i64>()[0].1, 107);
        assert!(
            tf_of_77(&frame)
                .translation
                .abs_diff_eq(dvec3(5.0, 0.0, 0.0), 1e-9)
        );

        // t = 2.5: a_ref in hold_after (= 10.0), b_ref = 107.5 (alpha=0.75) -> Derived = 117.
        sealed.eval_at_sec(2.5, &mut frame);
        assert_eq!(frame.column::<i64>().len(), 1);
        assert_eq!(frame.column::<i64>()[0].1, 117);
        assert!(
            tf_of_77(&frame)
                .translation
                .abs_diff_eq(dvec3(10.0, 0.0, 0.0), 1e-9)
        );

        // t = 3.5: a_ref inactive again -> Derived gone, 77_u16 still visible at Identity!
        sealed.eval_at_sec(3.5, &mut frame);
        assert!(frame.column::<i64>().is_empty());
        assert_eq!(frame.column::<u16>().len(), 1);
        assert_eq!(tf_of_77(&frame), DAffine3::IDENTITY);

        // Also check auto_range does not lengthen total_secs when Derived is the only other root.
        let r = ItemRef::<f64>::new();
        let mut short = RanimScene::new();
        short.play(Static(1.0_f64).with_duration(1.5).tagged(r));
        short.play(Derived::from(r, |v| *v.value()));
        assert_eq!(short.try_seal().unwrap().total_secs(), 1.5);
    }

    /// Test 5: Derived::with_base template reuse and deterministic arbitrary forward/backward seeks.
    #[test]
    fn derived_with_base_is_deterministic_under_random_seeks() {
        #[derive(Clone, Debug, PartialEq, ranim_macros::Lower)]
        #[lower(leaf)]
        struct Label {
            prefix: &'static str,
            value: i32,
        }

        let r = ItemRef::<f64>::new();
        let mut scene = RanimScene::new();
        scene.play(Pure::new(|a| a * 100.0).with_duration(2.0).tagged(r));
        scene.play(Derived::with_base(
            r,
            Label {
                prefix: "v=",
                value: 0,
            },
            |item, s| {
                item.value = s.value().round() as i32;
            },
        ));

        let mut ev = scene.try_seal().unwrap().into_evaluator(60.0);
        let mut frame = EvaluatedFrame::new();
        for &(t, expected) in &[
            (1.5, 75),
            (0.2, 10),
            (2.0, 100),
            (0.0, 0),
            (1.5, 75),
            (0.2, 10),
        ] {
            ev.sample_at(t, &mut frame);
            assert_eq!(
                frame.column::<Label>()[0].1,
                Label {
                    prefix: "v=",
                    value: expected,
                },
                "mismatch at t={t}"
            );
        }
    }

    /// Test 6: try_seal() catches all 5 SealError classes across every structural case.
    #[test]
    fn try_seal_detects_all_five_error_classes() {
        // 6a. Direct self-cycle: Derived reads its own ItemRef tag.
        {
            let r = ItemRef::<f64>::new();
            let mut scene = RanimScene::new();
            scene.play(Derived::from(r, |v| *v.value()).tagged(r));
            let err = scene.try_seal().err().expect("direct cycle must error");
            assert!(matches!(err, SealError::Cycle { ref chain } if !chain.is_empty()));
        }

        // 6b. Indirect cycle: A -> B -> A.
        {
            let a = ItemRef::<f64>::new();
            let b = ItemRef::<f64>::new();
            let mut scene = RanimScene::new();
            scene.play(Derived::from(b, |v| *v.value() + 1.0).tagged(a));
            scene.play(Derived::from(a, |v| *v.value() + 1.0).tagged(b));
            let err = scene.try_seal().err().expect("indirect cycle must error");
            assert!(matches!(err, SealError::Cycle { ref chain } if chain.len() >= 3));
        }

        // 6c. Scope cycle: DerivedScope reads a tag nested inside itself.
        {
            let inner = ItemRef::<f64>::new();
            let mut scene = RanimScene::new();
            scene.play(
                Static(1.0_f64)
                    .with_duration(1.0)
                    .tagged(inner)
                    .with_derived_scope(inner, |v| {
                        WorldTransform(DAffine3::from_translation(dvec3(*v.value(), 0.0, 0.0)))
                    }),
            );
            let err = scene.try_seal().err().expect("scope cycle must error");
            assert!(matches!(err, SealError::Cycle { .. }));
        }

        // 6d. Parent-child nesting cycle: Derived inside NodeRef reads that enclosing NodeRef.
        {
            let g = NodeRef::new();
            let mut scene = RanimScene::new();
            scene.play(
                stack![
                    Static(1_u32).with_duration(1.0),
                    Derived::from(g, |n| n.iter::<u32>().count() as u64),
                ]
                .tagged(g),
            );
            let err = scene
                .try_seal()
                .err()
                .expect("parent-child nesting cycle must error");
            assert!(matches!(err, SealError::Cycle { .. }));
        }

        // 6e. Duplicate tag binding.
        {
            let r = ItemRef::<f64>::new();
            let mut scene = RanimScene::new();
            scene.play(Static(1.0_f64).with_duration(1.0).tagged(r));
            scene.play(Static(2.0_f64).with_duration(1.0).tagged(r));
            let err = scene.try_seal().err().expect("duplicate tag must error");
            assert_eq!(err, SealError::DuplicateTag { id: r.id() });
        }

        // 6f. Dangling ref.
        {
            let missing = ItemRef::<f64>::new();
            let mut scene = RanimScene::new();
            scene.play(Derived::from(missing, |v| *v.value()));
            let err = scene.try_seal().err().expect("dangling ref must error");
            assert_eq!(err, SealError::DanglingRef { id: missing.id() });
        }

        // 6g. Type mismatch on single leaf AND cross-type Sequence.
        {
            let r = ItemRef::<f64>::new();
            let mut scene = RanimScene::new();
            scene.play(Static(1_u32).with_duration(1.0).tagged(r));
            let err = scene.try_seal().err().expect("type mismatch must error");
            assert!(matches!(err, SealError::TypeMismatch { id, .. } if id == r.id()));
        }
        {
            let r = ItemRef::<f64>::new();
            let mut scene = RanimScene::new();
            scene.play(
                seq![
                    Static(1.0_f64).with_duration(1.0),
                    Static(2_u32).with_duration(1.0),
                ]
                .tagged(r),
            );
            let err = scene
                .try_seal()
                .err()
                .expect("cross-type Sequence must error");
            assert!(matches!(err, SealError::TypeMismatch { id, .. } if id == r.id()));
        }

        // 6h. Ambiguous strongly-typed tag on parallel multi-branch Stack.
        {
            let r = ItemRef::<f64>::new();
            let mut scene = RanimScene::new();
            scene.play(
                stack![
                    Static(1.0_f64).with_duration(1.0),
                    Static(2.0_f64).with_duration(1.0),
                ]
                .tagged(r),
            );
            let err = scene
                .try_seal()
                .err()
                .expect("parallel Stack on ItemRef must error");
            assert_eq!(err, SealError::AmbiguousTypedTag { id: r.id() });
        }
    }

    /// Test 7: Iterative source referenced by multiple Derived / NodeRef consumers
    /// evaluates at most once per frame without re-entrant RefCell panic.
    #[test]
    fn iterative_source_evaluates_once_per_frame_without_reentrant_panic() {
        let step_calls = Arc::new(AtomicUsize::new(0));
        let item_ref = ItemRef::<f64>::new();
        let group_ref = NodeRef::new();

        let step_calls_cloned = Arc::clone(&step_calls);
        let sim = Iterative::from_fn(0.0_f64, move |state: &mut f64, _, dt| {
            step_calls_cloned.fetch_add(1, Ordering::SeqCst);
            *state += dt * 10.0;
        })
        .with_steps(10)
        .with_duration(1.0);

        let mut scene = RanimScene::new();
        scene.play(stack![sim.tagged(item_ref)].tagged(group_ref));
        scene.play(Derived::from(item_ref, |v| (*v.value() * 2.0) as i32));
        scene.play(Derived::from((item_ref, group_ref), |(v, g)| {
            let group_val = g.iter::<f64>().next().expect("f64 in group").1;
            (*v.value() + *group_val) as i64
        }));

        let mut ev = scene.try_seal().unwrap().into_evaluator(60.0);
        let mut frame = EvaluatedFrame::new();

        // Advance from 0.0 -> 0.5: 5 steps total (NOT 10 or 15).
        ev.sample_at(0.5, &mut frame);
        assert_eq!(step_calls.load(Ordering::SeqCst), 5);
        assert!((frame.column::<f64>()[0].1 - 5.0).abs() < 1e-9);
        assert_eq!(frame.column::<i32>()[0].1, 10);
        assert_eq!(frame.column::<i64>()[0].1, 10);

        // Advance from 0.5 -> 1.0: 5 more steps -> 10 total.
        ev.sample_at(1.0, &mut frame);
        assert_eq!(step_calls.load(Ordering::SeqCst), 10);
        assert!((frame.column::<f64>()[0].1 - 10.0).abs() < 1e-9);
        assert_eq!(frame.column::<i32>()[0].1, 20);
        assert_eq!(frame.column::<i64>()[0].1, 20);
    }

    /// Test 8 & 9: eval_at_sec(&self) and SceneEvaluator::sample_at(&mut self) produce
    /// identical frames; ItemTags propagate onto emitted entities (including nested tags
    /// and scenes with Tagged nodes on the RefPlan::None fast path).
    #[test]
    fn eval_at_sec_matches_scene_evaluator_and_emits_item_tags() {
        let outer_tag = NodeRef::new();
        let inner_tag = ItemRef::<f64>::new();

        let make_scene = || {
            let mut scene = RanimScene::new();
            scene.play(
                stack![
                    Pure::new(|a| a * 4.0).with_duration(2.0).tagged(inner_tag),
                    Static(9_u32).with_duration(2.0),
                ]
                .tagged(outer_tag),
            );
            scene.play(Derived::from((inner_tag, outer_tag), |(v, g)| {
                (*v.value() as u32) + g.iter::<u32>().next().unwrap().1
            }));
            scene.try_seal().unwrap()
        };

        let sealed = make_scene();
        let mut ev = make_scene().into_evaluator(60.0);
        let mut f_direct = EvaluatedFrame::new();
        let mut f_session = EvaluatedFrame::new();

        for t in [0.0, 0.5, 1.0, 1.75, 2.0] {
            sealed.eval_at_sec(t, &mut f_direct);
            ev.sample_at(t, &mut f_session);

            assert_eq!(f_direct.entities(), f_session.entities());
            assert_eq!(f_direct.column::<f64>(), f_session.column::<f64>());
            assert_eq!(f_direct.column::<u32>(), f_session.column::<u32>());
            assert_eq!(
                f_direct.column::<ItemTags>(),
                f_session.column::<ItemTags>()
            );

            // Inner tagged f64 carries BOTH outer_tag and inner_tag in order.
            let f64_id = f_direct.column::<f64>()[0].0;
            assert_eq!(
                f_direct.get_component::<ItemTags>(f64_id),
                Some(&ItemTags(vec![outer_tag.id(), inner_tag.id()]))
            );
            // Sibling u32 inside outer_tag carries only outer_tag.
            let u32_id = f_direct.column::<u32>()[0].0;
            assert_eq!(
                f_direct.get_component::<ItemTags>(u32_id),
                Some(&ItemTags(vec![outer_tag.id()]))
            );
            // Untagged Derived u32 carries no ItemTags.
            let derived_id = f_direct.column::<u32>()[1].0;
            assert_eq!(f_direct.get_component::<ItemTags>(derived_id), None);
        }

        // Tag-only scene (no Derived) still takes RefPlan::None fast path AND emits ItemTags.
        let solo_tag = ItemRef::<u32>::new();
        let mut fast_scene = RanimScene::new();
        fast_scene.play(Static(42_u32).with_duration(1.0).tagged(solo_tag));
        let fast_sealed = fast_scene.try_seal().unwrap();
        assert!(matches!(fast_sealed.ref_plan, RefPlan::None));
        fast_sealed.eval_at_sec(0.5, &mut f_direct);
        let id = f_direct.column::<u32>()[0].0;
        assert_eq!(
            f_direct.get_component::<ItemTags>(id),
            Some(&ItemTags(vec![solo_tag.id()]))
        );
    }

    /// Multi-sibling DerivedScope (evaluated once per frame), Derived nested inside
    /// NodeRef, and explicit-duration Derived spanning a source gap.
    #[test]
    fn derived_scope_multi_children_derived_in_node_ref_and_explicit_window_gap() {
        let scope_evals = Arc::new(AtomicUsize::new(0));
        let src = ItemRef::<f64>::new();
        let child_a = ItemRef::<u32>::new();
        let group = NodeRef::new();

        // Source with a gap on [1.0, 2.0): active [0, 1) and [2, 3].
        let mut gapped = AnimSequence::new();
        gapped
            .push(Static(3.0_f64).with_duration(1.0))
            .forward(1.0)
            .push(Static(6.0_f64).with_duration(1.0));

        let scope_evals_c = Arc::clone(&scope_evals);
        let mut scene = RanimScene::new();
        scene.play(gapped.tagged(src));
        scene.play(
            stack![
                Static(1_u32).with_duration(3.0).tagged(child_a),
                Derived::from(src, |s| (*s.value() as u32) * 10).with_duration(3.0),
                Static(2_u32).with_duration(3.0),
            ]
            .with_derived_scope(src, move |s| {
                scope_evals_c.fetch_add(1, Ordering::SeqCst);
                WorldTransform(DAffine3::from_translation(dvec3(*s.value(), 0.0, 0.0)))
            })
            .tagged(group),
        );
        scene.play(Derived::from((child_a, group), |(a, g)| {
            let sum: u32 = g.iter::<u32>().map(|(_, &v)| v).sum();
            (a.world_transform().translation.x as u32) * 100 + sum
        }));

        let sealed = scene.try_seal().unwrap();
        let mut frame = EvaluatedFrame::new();

        // t = 0.5: src = 3.0 -> scope runs ONCE; group has [1, 30, 2] (sum 33);
        // child_a sees world x = 3.0 => outer derived = 333.
        sealed.eval_at_sec(0.5, &mut frame);
        assert_eq!(scope_evals.load(Ordering::SeqCst), 1);
        let u32s: Vec<u32> = frame.column::<u32>().iter().map(|(_, v)| *v).collect();
        assert_eq!(u32s, vec![1, 30, 2, 333]);

        // t = 1.5 (source gap): Derived inside group skipped; DerivedScope is Identity;
        // group has [1, 2] (sum 3), child_a world x = 0.0 => outer derived = 3.
        scope_evals.store(0, Ordering::SeqCst);
        sealed.eval_at_sec(1.5, &mut frame);
        assert_eq!(scope_evals.load(Ordering::SeqCst), 0);
        let u32s: Vec<u32> = frame.column::<u32>().iter().map(|(_, v)| *v).collect();
        assert_eq!(u32s, vec![1, 2, 3]);

        // t = 2.5: src = 6.0 -> scope runs ONCE; group has [1, 60, 2] (sum 63);
        // child_a sees world x = 6.0 => outer derived = 663.
        scope_evals.store(0, Ordering::SeqCst);
        sealed.eval_at_sec(2.5, &mut frame);
        assert_eq!(scope_evals.load(Ordering::SeqCst), 1);
        let u32s: Vec<u32> = frame.column::<u32>().iter().map(|(_, v)| *v).collect();
        assert_eq!(u32s, vec![1, 60, 2, 663]);
    }
}
