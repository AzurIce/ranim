//! Hierarchical scene-graph composition for items.
//!
//! This module lifts
//! [`Transformed`]'s
//! "canonical local data + external transform" model from a flat wrapper to
//! a tree. Scene-graph composition lives in the items layer, built on top of
//! ranim-core's transform-group algebra
//! ([`TransformGroup`]): each node
//! stores canonical local data (like
//! [`Transformed::inner`](ranim_core::transformed::Transformed::inner)
//! does) plus one transform from its local space into the parent's space.
//!
//! The structural rules of the model:
//!
//! - **Render extraction flattens depth-first** and composes placements per node,
//!   `acc = acc * node_transform`, so the resulting
//!   render entities preserve
//!   painter's-algorithm draw order (front-to-back document order).
//! - Every node's pose interpolates **independently** of its geometry:
//!   lerping moves transforms and leaf payloads only and never bakes points
//!   into vertices — the basis for future skeletal animation.
//!
//! # Examples
//!
//! ```rust
//! use ranim_core::transformed::{Transformed, TransformedExt};
//! use ranim_items::vitem::{VItem, VPath};
//! use ranim_core::glam::{DAffine3, dvec3};
//! use ranim_core::traits::ShiftTransform;
//! use ranim_core::frame::EvaluatedFrame;
//! use ranim_items::hierarchy::{Node, PlacedLeaves};
//!
//! let stroke = VItem::from_vpoints(vec![dvec3(1.0, 0.0, 0.0)]);
//! // A tree is placed by wrapping it — root posing is O(1) and never
//! // bakes points.
//! let mut tree = Transformed::new(
//!     Node::<VItem>::group(vec![
//!         Node::leaf(stroke.clone()).with_id("a"),
//!         Node::leaf(stroke).with_id("b"),
//!     ]),
//!     DAffine3::IDENTITY,
//! );
//! tree.shift(dvec3(1.0, 0.0, 0.0));
//!
//! let mut frame = EvaluatedFrame::new();
//! use ranim_core::lower::{Lower, LowerContext};
//! tree.lower(&mut LowerContext::new(&mut frame, 0, 0));
//! assert_eq!(frame.column::<VPath>().len(), 2);
//! ```

use std::fmt;
use std::ops::Range;

use ranim_core::components::width::Width;
use ranim_core::lower::{Lower, LowerContext};
use ranim_core::transformed::Transformed;
use ranim_core::{
    anchor::{Aabb, Centroid, Locate},
    color::{AlphaColor, Srgb, palette::css},
    glam::{DAffine3, DVec3},
    traits::{
        Alignable, Empty, FillColor, Interpolatable, Opacity, Partial, StrokeColor, StrokeWidth,
        TransformGroup,
    },
    utils::resize_preserving_order_with_repeated_indices,
};
use tracing::warn;

/// A node of a scene-graph tree: pure structure — an external id, an
/// optional payload, and a list of *placed* children.
///
/// Placement is not stored on the node: each child sits inside a
/// [`Transformed`] wrapper carrying its local-to-parent transform, so the
/// doctrine "placement lives in `Transformed` only" holds for trees too.
/// All pose algebra (composition, lerp, AABB corners, widening, root
/// posing) comes from [`Transformed`]'s own implementations instead of
/// being duplicated here, and a whole tree is placed by wrapping it:
/// `Transformed::new(tree, pose)` or `tree.transformed(pose)`.
///
/// This is the same division as reading a glTF scene structurally: the
/// node's `name`/`mesh` map to the payload and id, while its `matrix|TRS`
/// maps to the wrapper around the node.
///
/// # Examples
///
/// Build trees with [`Node::leaf`], [`Node::group`], [`Node::branch`], and
/// the builders; place a child with [`transformed`](ranim_core::transformed::TransformedExt::transformed):
///
/// ```
/// use ranim_core::transformed::TransformedExt;
/// use ranim_core::glam::dvec3;
/// use ranim_core::traits::Translation;
/// use ranim_items::hierarchy::Node;
///
/// let tree = Node {
///     id: Some("outer".into()),
///     item: None,
///     children: vec![
///         Node::leaf("geometry".to_string())
///             .transformed(Translation(dvec3(1.0, 0.0, 0.0))),
///     ],
/// };
/// assert_eq!(tree.children[0].inner.item(), Some(&"geometry".to_string()));
/// ```
pub struct Node<I, G = DAffine3> {
    /// External identifier carried from the source format (e.g. SVG element
    /// id, glTF node name). Ignored by rendering beyond being
    /// transported: alignment preserves it, and lerping switches ids at the
    /// mid-point exactly like other front-loaded fields in ranim.
    pub id: Option<String>,
    /// The payload carried by this node, in canonical local coordinates.
    pub item: Option<I>,
    /// The placed child nodes, living in this node's local space. Stored in
    /// source order; render extraction preserves that order depth-first so
    /// downstream consumers see painter's-algorithm ordering, and a node's
    /// own payload paints before its descendants.
    pub children: Vec<Transformed<Node<I, G>, G>>,
}

// MARK: Manual basic impls
//
// Derived impls would place bounds on the defaulted type parameter `G` even
// where the fields do not require them; writing these by hand keeps the
// bounds to exactly what the fields demand.

impl<I: Clone, G: Clone> Clone for Node<I, G> {
    fn clone(&self) -> Self {
        Self {
            id: self.id.clone(),
            item: self.item.clone(),
            children: self.children.clone(),
        }
    }
}

impl<I: PartialEq, G: PartialEq> PartialEq for Node<I, G> {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id && self.item == other.item && self.children == other.children
    }
}

impl<I: Eq, G: Eq> Eq for Node<I, G> {}

impl<I: fmt::Debug, G: fmt::Debug> fmt::Debug for Node<I, G> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Node")
            .field("id", &self.id)
            .field("item", &self.item)
            .field("children", &self.children)
            .finish()
    }
}

// MARK: Inherent API

impl<I, G> Node<I, G> {
    /// Pair a payload (if any) with placed children, without an external id.
    pub fn new(item: Option<I>, children: Vec<Transformed<Self, G>>) -> Self {
        Self {
            id: None,
            item,
            children,
        }
    }

    /// Attach an external id, consuming and returning the node.
    #[must_use]
    pub fn with_id(mut self, id: impl Into<String>) -> Self {
        self.id = Some(id.into());
        self
    }

    /// Whether this node is a bare leaf: a payload with no children.
    pub fn is_leaf(&self) -> bool {
        self.item.is_some() && self.children.is_empty()
    }

    /// Whether this node is a pure frame: no payload, only (possibly empty)
    /// children.
    pub fn is_group(&self) -> bool {
        self.item.is_none()
    }

    /// The payload carried by this node, if any.
    pub fn item(&self) -> Option<&I> {
        self.item.as_ref()
    }

    /// The payload mutably, if any.
    pub fn item_mut(&mut self) -> Option<&mut I> {
        self.item.as_mut()
    }

    /// The placed children.
    pub fn children(&self) -> &[Transformed<Self, G>] {
        &self.children
    }

    /// The placed children mutably.
    pub fn children_mut(&mut self) -> &mut [Transformed<Self, G>] {
        &mut self.children
    }

    /// The first leaf payload in depth-first order, without composing any
    /// transforms. This backs the color/stroke-width getters; `None` means
    /// the tree has no payloads at all.
    pub fn first_leaf(&self) -> Option<&I> {
        let mut stack = vec![self];
        while let Some(node) = stack.pop() {
            if let Some(item) = &node.item {
                return Some(item);
            }
            stack.extend(node.children.iter().rev().map(|child| &child.inner));
        }
        None
    }

    /// Look up a *placement* by walking child indices: `[i]` returns child
    /// `i` (including its pose), `[i, j]` returns child `j` of child `i`'s
    /// frame, and so on. Paths must be non-empty — the receiver is the
    /// frame itself, not a placement — and `None` is returned when an index
    /// is out of bounds.
    pub fn get(&self, path: &[usize]) -> Option<&Transformed<Self, G>> {
        let (first, rest) = path.split_first()?;
        let child = self.children.get(*first)?;
        if rest.is_empty() {
            Some(child)
        } else {
            child.inner.get(rest)
        }
    }

    /// Mutable variant of [`Node::get`].
    pub fn get_mut(&mut self, path: &[usize]) -> Option<&mut Transformed<Self, G>> {
        let (first, rest) = path.split_first()?;
        let child = self.children.get_mut(*first)?;
        if rest.is_empty() {
            Some(child)
        } else {
            child.inner.get_mut(rest)
        }
    }

    /// The first placement (depth-first preorder) whose id equals `id`.
    ///
    /// Ids are external labels (SVG ids, glTF node names) and are not
    /// guaranteed unique, so duplicates resolve to the preorder-first match;
    /// see [`Node::by_ids`] for every match and [`Node::by_id_path`] for a
    /// reusable address. Placements are searched, not the receiver — the
    /// receiver is the frame they live in. `None` when no placement carries
    /// the id.
    pub fn by_id(&self, id: &str) -> Option<&Transformed<Self, G>> {
        self.children.iter().find_map(|child| {
            if child.inner.id.as_deref() == Some(id) {
                Some(child)
            } else {
                child.inner.by_id(id)
            }
        })
    }

    /// Mutable variant of [`Node::by_id`].
    pub fn by_id_mut(&mut self, id: &str) -> Option<&mut Transformed<Self, G>> {
        self.children.iter_mut().find_map(|child| {
            if child.inner.id.as_deref() == Some(id) {
                Some(child)
            } else {
                child.inner.by_id_mut(id)
            }
        })
    }

    /// Every placement whose id equals `id`, in depth-first order.
    pub fn by_ids(&self, id: &str) -> Vec<&Transformed<Self, G>> {
        let mut matches = Vec::new();
        self.collect_by_id(id, &mut matches);
        matches
    }

    fn collect_by_id<'a>(&'a self, id: &str, matches: &mut Vec<&'a Transformed<Self, G>>) {
        for child in &self.children {
            if child.inner.id.as_deref() == Some(id) {
                matches.push(child);
            }
            child.inner.collect_by_id(id, matches);
        }
    }

    /// The index path (see [`Node::get`]) of the first placement in
    /// depth-first order whose id equals `id`. Useful to reuse an address
    /// across frames without re-searching.
    pub fn by_id_path(&self, id: &str) -> Option<Vec<usize>> {
        for (index, child) in self.children.iter().enumerate() {
            if child.inner.id.as_deref() == Some(id) {
                return Some(vec![index]);
            }
            if let Some(mut path) = child.inner.by_id_path(id) {
                path.insert(0, index);
                return Some(path);
            }
        }
        None
    }

    /// The first leaf payload in depth-first order, mutably.
    pub fn first_leaf_mut(&mut self) -> Option<&mut I> {
        if let Some(item) = self.item.as_mut() {
            return Some(item);
        }
        self.children
            .iter_mut()
            .find_map(|child| child.inner.first_leaf_mut())
    }

    /// Iterate over flattened leaf payloads with their accumulated world
    /// affine, yielding `(world_affine, &item)` pairs in depth-first order —
    /// i.e. painter's-algorithm draw order.
    ///
    /// The world affine composes top-down through every placement's
    /// transform, starting from the identity at the receiver: the receiver
    /// is an unplaced frame, so wrapping the tree in [`Transformed`] places
    /// it (see [`PlacedLeaves`]). Render extraction composes the same placement
    /// into typed frame entries. Implemented with an explicit stack, so deep trees
    /// cannot overflow the call stack.
    pub fn leaves(&self) -> Leaves<'_, I, G>
    where
        G: Clone + Into<DAffine3>,
    {
        Leaves {
            stack: vec![(DAffine3::IDENTITY, self)],
        }
    }

    /// Iterate over mutable references to all leaf payloads in depth-first
    /// order. Unlike [`Node::leaves`], no transforms are composed: callers
    /// mutate canonical local data only.
    pub fn leaves_mut(&mut self) -> LeavesMut<'_, I, G> {
        LeavesMut { stack: vec![self] }
    }

    /// Map every leaf payload to a new type, keeping ids, poses, and the
    /// tree shape unchanged. This is the recursive analog of
    /// [`Transformed::map_inner`].
    pub fn map_inner<U>(self, f: impl FnMut(I) -> U) -> Node<U, G> {
        fn map_inner_rec<I, U, G>(node: Node<I, G>, mut f: &mut impl FnMut(I) -> U) -> Node<U, G> {
            let Node { id, item, children } = node;
            Node {
                id,
                item: item.map(&mut f),
                children: children
                    .into_iter()
                    .map(|child| Transformed::new(map_inner_rec(child.inner, f), child.transform))
                    .collect(),
            }
        }
        let mut f = f;
        map_inner_rec(self, &mut f)
    }

    /// Map the transform storage of every placement to a new type while
    /// keeping everything else unchanged. This mirrors
    /// [`Transformed::map_transform`] and is the general form of converting
    /// between transform groups — including widening, which intentionally
    /// has no blanket `From` impl on `Node`.
    pub fn map_transform<H>(self, f: impl FnMut(G) -> H) -> Node<I, H> {
        fn map_transform_rec<I, G, H>(node: Node<I, G>, f: &mut impl FnMut(G) -> H) -> Node<I, H> {
            let Node { id, item, children } = node;
            Node {
                id,
                item,
                children: children
                    .into_iter()
                    .map(|child| {
                        Transformed::new(map_transform_rec(child.inner, f), f(child.transform))
                    })
                    .collect(),
            }
        }
        let mut f = f;
        map_transform_rec(self, &mut f)
    }
}

impl<I, G: TransformGroup> Node<I, G> {
    /// Create a bare leaf — a payload with no children — without an id.
    pub fn leaf(item: I) -> Self {
        Self {
            id: None,
            item: Some(item),
            children: Vec::new(),
        }
    }

    /// Create a pure frame — no payload — holding the placed children.
    /// Plain nodes passed in the iterator place with the identity pose.
    pub fn group(children: impl IntoIterator<Item = impl Into<Transformed<Self, G>>>) -> Self {
        Self {
            id: None,
            item: None,
            children: children.into_iter().map(Into::into).collect(),
        }
    }

    /// Create a branch — a payload and placed children — without an id. The
    /// payload paints before the children. Plain nodes passed in the
    /// iterator place with the identity pose.
    pub fn branch(
        item: I,
        children: impl IntoIterator<Item = impl Into<Transformed<Self, G>>>,
    ) -> Self {
        Self {
            id: None,
            item: Some(item),
            children: children.into_iter().map(Into::into).collect(),
        }
    }

    /// Create an empty pure anchor frame: no payload, no children.
    pub fn frame() -> Self {
        Self {
            id: None,
            item: None,
            children: Vec::new(),
        }
    }
}

// MARK: Conversions

/// A bare `Node` places with the identity pose, so plain and wrapped nodes
/// mix freely in the same `vec![...]` of children.
impl<I, G: TransformGroup> From<Node<I, G>> for Transformed<Node<I, G>, G> {
    fn from(inner: Node<I, G>) -> Self {
        Transformed::new(inner, G::identity())
    }
}

// MARK: Iterators

/// Iterator over flattened leaf payloads with accumulated world affines,
/// produced by [`Node::leaves`].
///
/// Yields `(world_affine, &item)` pairs in depth-first (painter's algorithm)
/// order.
pub struct Leaves<'a, I, G = DAffine3> {
    stack: Vec<(DAffine3, &'a Node<I, G>)>,
}

impl<'a, I, G> Iterator for Leaves<'a, I, G>
where
    G: Clone + Into<DAffine3>,
{
    type Item = (DAffine3, &'a I);

    fn next(&mut self) -> Option<Self::Item> {
        while let Some((acc, node)) = self.stack.pop() {
            // A node may carry a payload *and* children: queue the placements
            // first (in reverse, so popping yields source order), then yield
            // the payload — painter's-algorithm order with the payload
            // painting before its descendants.
            for child in node.children.iter().rev() {
                let acc_child = acc.compose(&child.transform.clone().into());
                self.stack.push((acc_child, &child.inner));
            }
            if let Some(item) = &node.item {
                return Some((acc, item));
            }
        }
        None
    }
}

/// Iterator over mutable references to leaf payloads, produced by
/// [`Node::leaves_mut`]. Depth-first order; no transforms are composed.
pub struct LeavesMut<'a, I, G = DAffine3> {
    stack: Vec<&'a mut Node<I, G>>,
}

impl<'a, I, G> Iterator for LeavesMut<'a, I, G> {
    type Item = &'a mut I;

    fn next(&mut self) -> Option<Self::Item> {
        while let Some(node) = self.stack.pop() {
            self.stack
                .extend(node.children.iter_mut().rev().map(|child| &mut child.inner));
            if let Some(item) = node.item.as_mut() {
                return Some(item);
            }
        }
        None
    }
}

// MARK: Placed trees

/// Leaf iteration for a *placed* tree: the wrapper's pose seeds the
/// accumulation. A bare [`Node`] iterates from the identity via
/// [`Node::leaves`].
pub trait PlacedLeaves<I, G>
where
    G: Clone + Into<DAffine3>,
{
    /// Iterate the placed tree's leaf payloads with accumulated world
    /// affines (see [`Node::leaves`]).
    fn leaves(&self) -> Leaves<'_, I, G>;

    /// Mutable variant (no transforms are composed).
    fn leaves_mut(&mut self) -> LeavesMut<'_, I, G>;
}

impl<I, G> PlacedLeaves<I, G> for Transformed<Node<I, G>, G>
where
    G: Clone + Into<DAffine3>,
{
    fn leaves(&self) -> Leaves<'_, I, G> {
        Leaves {
            stack: vec![(self.transform.clone().into(), &self.inner)],
        }
    }

    fn leaves_mut(&mut self) -> LeavesMut<'_, I, G> {
        LeavesMut {
            stack: vec![&mut self.inner],
        }
    }
}

// MARK: Lower

impl<I, G> Lower for Node<I, G>
where
    I: Lower,
    G: Into<DAffine3>,
{
    fn lower(self, ctx: &mut LowerContext<'_>) {
        if let Some(item) = self.item {
            ctx.with_id(0u8, |ctx| item.lower(ctx));
        }
        // A node's own payload precedes its placed descendants.
        for (idx, child) in self.children.into_iter().enumerate() {
            ctx.with_id((1u8, idx), |ctx| child.lower(ctx));
        }
    }
}

// MARK: Interpolatable

impl<I, G> Interpolatable for Node<I, G>
where
    I: Interpolatable,
    G: Interpolatable,
{
    /// Structural lerp: nodes interpolate positionally, payloads and node
    /// poses interpolate independently, and ids switch at the mid-point like
    /// other front-loaded fields in ranim. Callers must have aligned
    /// structures first (see [`Alignable`]): payload-presence mismatches
    /// panic, and unequal sibling counts follow `Vec`'s truncating-zip
    /// precedent.
    fn lerp(&self, target: &Self, t: f64) -> Self {
        Self {
            id: if t < 0.5 {
                self.id.clone()
            } else {
                target.id.clone()
            },
            item: lerp_items(&self.item, &target.item, t),
            children: self
                .children
                .iter()
                .zip(target.children.iter())
                .map(|(current, target)| current.lerp(target, t))
                .collect(),
        }
    }
}

/// Structural lerp over payloads. `None` must pair with `None`: a presence
/// mismatch is filled with transparent clones by [`Alignable`] first.
fn lerp_items<I: Interpolatable>(current: &Option<I>, target: &Option<I>, t: f64) -> Option<I> {
    match (current, target) {
        (Some(current), Some(target)) => Some(current.lerp(target, t)),
        (None, None) => None,
        _ => panic!("interpolating unaligned hierarchies: align them with Alignable first"),
    }
}

// MARK: Alignable

impl<I, G> Alignable for Node<I, G>
where
    I: Alignable + Opacity,
    G: Clone,
{
    /// Whether both sides are already structurally compatible for direct
    /// interpolation: payload presence must match positionally, sibling
    /// counts must be equal, and every payload and child pair must satisfy
    /// [`Alignable::is_aligned`]. This mirrors the `Vec<T>` blanket's
    /// pre-alignment contract; [`Alignable::align_with`] establishes this
    /// state from mismatched trees.
    fn is_aligned(&self, other: &Self) -> bool {
        let items_aligned = match (&self.item, &other.item) {
            (Some(current), Some(target)) => current.is_aligned(target),
            (None, None) => true,
            _ => false,
        };
        items_aligned
            && self.children.len() == other.children.len()
            && self
                .children
                .iter()
                .zip(other.children.iter())
                .all(|(current, target)| current.is_aligned(target))
    }

    /// Align two trees for interpolation under one uniform rule: **absence
    /// is filled with a transparent clone of the present side**.
    ///
    /// 1. **Payload presence**: when only one side carries an item, the
    ///    other side receives a transparent (`set_opacity(0.0)`) clone of
    ///    it, so lerping fades the payload in or out smoothly instead of
    ///    jumping.
    /// 2. **Payload pairs**: when both sides carry items, they align with
    ///    each other (vertex-level padding for point data).
    /// 3. **Children**: unequal child counts are padded on both sides. A
    ///    non-empty list grows by repeating its own entries
    ///    (`resize_preserving_order_with_repeated_indices`, matching the
    ///    `Vec<T>: Alignable` blanket); an *empty* list has nothing of its
    ///    own to repeat, so it grows with transparent clones of the other
    ///    side's children — the same absence rule as payloads. Pairs
    ///    recurse.
    fn align_with(&mut self, other: &mut Self) {
        match (self.item.as_mut(), other.item.as_mut()) {
            (None, Some(target_item)) => {
                let mut fill = target_item.clone();
                fill.set_opacity(0.0);
                self.item = Some(fill);
            }
            (Some(current_item), None) => {
                let mut fill = current_item.clone();
                fill.set_opacity(0.0);
                other.item = Some(fill);
            }
            _ => {}
        }
        if let (Some(current), Some(target)) = (&mut self.item, &mut other.item) {
            current.align_with(target);
        }
        let len = self.children.len().max(other.children.len());
        match (self.children.len(), other.children.len()) {
            (0, 0) => {}
            (0, _) => self.children = transparent_clones(&other.children, len),
            (_, 0) => other.children = transparent_clones(&self.children, len),
            _ => {
                expand_with_transparent_repeats(&mut self.children, len);
                expand_with_transparent_repeats(&mut other.children, len);
            }
        }
        self.children
            .iter_mut()
            .zip(other.children.iter_mut())
            .for_each(|(current, target)| current.align_with(target));
    }
}

/// Expand `nodes` in place to `len` entries, preserving order; repeated
/// stand-ins become fully transparent via `set_opacity(0.0)`, matching the
/// `Vec<T>` align blanket in ranim-core.
fn expand_with_transparent_repeats<I, G>(nodes: &mut Vec<Transformed<Node<I, G>, G>>, len: usize)
where
    I: Opacity + Clone,
    G: Clone,
{
    if nodes.len() != len {
        let (mut expanded, repeated_idxs) =
            resize_preserving_order_with_repeated_indices(nodes, len);
        for idx in repeated_idxs {
            expanded[idx].set_opacity(0.0);
        }
        *nodes = expanded;
    }
}

/// Grow `source` to `len` entries by cloning entries and marking every
/// clone transparent — the absence rule of [`Alignable::align_with`] for
/// child lists that have nothing of their own to repeat.
fn transparent_clones<I, G>(
    source: &[Transformed<Node<I, G>, G>],
    len: usize,
) -> Vec<Transformed<Node<I, G>, G>>
where
    I: Opacity + Clone,
    G: Clone,
{
    source
        .iter()
        .cycle()
        .take(len)
        .map(|child| {
            let mut fill = child.clone();
            fill.set_opacity(0.0);
            fill
        })
        .collect()
}

// MARK: Partial

impl<I, G> Partial for Node<I, G>
where
    I: Partial,
    G: Clone,
{
    fn get_partial(&self, range: Range<f64>) -> Self {
        Self {
            id: self.id.clone(),
            item: self
                .item
                .as_ref()
                .map(|item| item.get_partial(range.clone())),
            children: self
                .children
                .iter()
                .map(|child| child.get_partial(range.clone()))
                .collect(),
        }
    }

    fn get_partial_closed(&self, range: Range<f64>) -> Self {
        Self {
            id: self.id.clone(),
            item: self
                .item
                .as_ref()
                .map(|item| item.get_partial_closed(range.clone())),
            children: self
                .children
                .iter()
                .map(|child| child.get_partial_closed(range.clone()))
                .collect(),
        }
    }
}

// MARK: Empty

impl<I, G> Empty for Node<I, G>
where
    I: Empty,
{
    fn empty() -> Self {
        Node {
            id: None,
            // A payload of empty geometry (not `None`), so an `Empty`-seeded
            // interpolation has a payload position to fade through — parity
            // with the old leaf-only shape.
            item: Some(I::empty()),
            children: Vec::new(),
        }
    }
}

// MARK: Aabb

impl<I, G> Aabb for Node<I, G>
where
    I: Aabb,
    G: Clone + Into<DAffine3>,
{
    /// Union of all non-empty leaf AABBs mapped through their accumulated
    /// world affine into the receiver's local frame. Empty frames, empty
    /// subgroups, and leaves with `aabb() == None` are skipped; returns
    /// `None` when the tree contains no geometry.
    fn aabb(&self) -> Option<[DVec3; 2]> {
        let mut lo = DVec3::splat(f64::INFINITY);
        let mut hi = DVec3::splat(f64::NEG_INFINITY);
        let mut has_bounds = false;
        for (affine, leaf) in self.leaves() {
            let Some([min, max]) = leaf.aabb() else {
                continue;
            };
            has_bounds = true;
            for i in 0..8 {
                let corner = DVec3::new(
                    if i & 1 == 0 { min.x } else { max.x },
                    if i & 2 == 0 { min.y } else { max.y },
                    if i & 4 == 0 { min.z } else { max.z },
                );
                let point = affine.transform_point3(corner);
                lo = lo.min(point);
                hi = hi.max(point);
            }
        }
        has_bounds.then_some([lo, hi])
    }
}

// MARK: Locate

/// The centroid of a tree weights every flattened leaf equally: sum each
/// leaf's centroid mapped through its accumulated world affine and divide by
/// the leaf count — NOT per-child weighting. Returns `None` when no leaf can
/// be located.
impl<I, G> Locate<Node<I, G>> for Centroid
where
    Centroid: Locate<I>,
    G: Clone + Into<DAffine3>,
{
    fn locate(&self, target: &Node<I, G>) -> Option<DVec3> {
        let mut sum = DVec3::ZERO;
        let mut count = 0usize;
        for (affine, leaf) in target.leaves() {
            if let Some(local) = self.locate(leaf) {
                sum += affine.transform_point3(local);
                count += 1;
            }
        }
        (count > 0).then(|| sum / count as f64)
    }
}

// MARK: Opacity

impl<I, G> Opacity for Node<I, G>
where
    I: Opacity,
{
    fn set_opacity(&mut self, opacity: f32) -> &mut Self {
        for leaf in self.leaves_mut() {
            leaf.set_opacity(opacity);
        }
        self
    }
}

// MARK: FillColor

impl<I, G> FillColor for Node<I, G>
where
    I: FillColor,
{
    /// The fill color of the first leaf in DFS order; an empty tree warns
    /// and reports white.
    fn fill_color(&self) -> AlphaColor<Srgb> {
        self.first_leaf()
            .map(FillColor::fill_color)
            .unwrap_or_else(|| {
                warn!("Accessing the fill color of an empty tree, returning white");
                css::WHITE
            })
    }

    fn set_fill_color(&mut self, color: AlphaColor<Srgb>) -> &mut Self {
        for leaf in self.leaves_mut() {
            leaf.set_fill_color(color);
        }
        self
    }

    fn set_fill_opacity(&mut self, opacity: f32) -> &mut Self {
        for leaf in self.leaves_mut() {
            leaf.set_fill_opacity(opacity);
        }
        self
    }
}

// MARK: StrokeColor

impl<I, G> StrokeColor for Node<I, G>
where
    I: StrokeColor,
{
    /// The stroke color of the first leaf in DFS order; an empty tree warns
    /// and reports white.
    fn stroke_color(&self) -> AlphaColor<Srgb> {
        self.first_leaf()
            .map(StrokeColor::stroke_color)
            .unwrap_or_else(|| {
                warn!("Accessing the stroke color of an empty tree, returning white");
                css::WHITE
            })
    }

    fn set_stroke_color(&mut self, color: AlphaColor<Srgb>) -> &mut Self {
        for leaf in self.leaves_mut() {
            leaf.set_stroke_color(color);
        }
        self
    }

    fn set_stroke_opacity(&mut self, opacity: f32) -> &mut Self {
        for leaf in self.leaves_mut() {
            leaf.set_stroke_opacity(opacity);
        }
        self
    }
}

// MARK: StrokeWidth

impl<I, G> StrokeWidth for Node<I, G>
where
    I: StrokeWidth,
{
    /// The stroke width of the first leaf in DFS order; an empty tree warns
    /// and reports `0.0`.
    fn stroke_width(&self) -> f32 {
        self.first_leaf()
            .map(StrokeWidth::stroke_width)
            .unwrap_or_else(|| {
                warn!("Accessing the stroke width of an empty tree, returning 0");
                0.0
            })
    }

    /// Forward the stroke-width function to every leaf independently.
    fn apply_stroke_func(&mut self, f: impl for<'a> Fn(&'a mut [Width])) -> &mut Self {
        for leaf in self.leaves_mut() {
            leaf.apply_stroke_func(&f);
        }
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hierarchy::PlacedLeaves;
    use ranim_core::frame::EvaluatedFrame;
    use ranim_core::glam::{DQuat, Vec4, dvec3};
    use ranim_core::traits::Translation;
    use ranim_core::transformed::{Transformed, TransformedExt};

    type VItemNode<G = DAffine3> = Node<HierarchyVItem, G>;
    type HierarchyVItem = crate::vitem::VItem;

    /// A VItem whose single anchor carries a marker on the x axis, so
    /// tests can identify each visited leaf.
    fn marked_vitem(marker: f64) -> HierarchyVItem {
        HierarchyVItem::from_vpoints(vec![dvec3(marker, 0.0, 0.0)])
    }

    /// A high-level VItem with opaque strokes, used for opacity inspection.
    fn stroked_vitem(marker: f64) -> HierarchyVItem {
        let mut vitem = HierarchyVItem::from_vpoints(vec![
            dvec3(marker, 0.0, 0.0),
            dvec3(marker + 0.5, 0.0, 0.0),
            dvec3(marker + 1.0, 0.0, 0.0),
        ]);
        vitem.set_stroke_width(0.04);
        vitem
    }

    fn assert_affine_eq(actual: DAffine3, expected: DAffine3) {
        assert!(actual.matrix3.abs_diff_eq(expected.matrix3, 1e-9));
        assert!(actual.translation.abs_diff_eq(expected.translation, 1e-9));
    }

    #[test]
    fn raw_frame_keeps_nested_hierarchy_placement_and_local_points() {
        let scale = DAffine3::from_scale(dvec3(2.0, 3.0, 4.0));
        let rotate = DAffine3::from_rotation_translation(
            DQuat::from_rotation_z(std::f64::consts::FRAC_PI_2),
            DVec3::ZERO,
        );
        let translate = DAffine3::from_translation(DVec3::X);
        let tree = VItemNode::group(vec![
            VItemNode::group(vec![
                VItemNode::leaf(marked_vitem(1.0)).transformed(translate),
            ])
            .transformed(rotate),
        ])
        .transformed(scale);
        let (world, _) = tree.leaves().next().unwrap();
        assert_affine_eq(world, scale * rotate * translate);
        assert!(
            world
                .transform_point3(DVec3::ZERO)
                .abs_diff_eq(dvec3(0.0, 3.0, 0.0), 1e-9)
        );
        let mut frame = EvaluatedFrame::new();
        tree.lower(&mut LowerContext::new(&mut frame, 0, 0));
        let (vitem_id, item) = &frame.column::<crate::vitem::VPath>()[0];
        let (tf_id, placement) = &frame.column::<ranim_core::lower::WorldTransform>()[0];
        assert_eq!(vitem_id, tf_id);
        assert_eq!(item.vpoints[0], DVec3::X);
        assert_affine_eq(placement.0, scale * rotate * translate);
        assert!(
            placement
                .0
                .transform_point3(DVec3::X)
                .abs_diff_eq(dvec3(0.0, 6.0, 0.0), 1e-9)
        );
    }

    #[test]
    fn stored_hierarchy_retains_painters_order_on_three_levels() {
        //        root
        //        /   \
        //      g1    leaf(2)
        //      |
        //      g2
        //      |
        //    leaf(1), leaf(3)
        let tree = VItemNode::<DAffine3>::group(vec![
            VItemNode::<DAffine3>::group(vec![VItemNode::<DAffine3>::group(vec![
                VItemNode::leaf(marked_vitem(1.0)),
                VItemNode::leaf(marked_vitem(3.0)),
            ])]),
            VItemNode::leaf(marked_vitem(2.0)),
        ]);

        let mut frame = EvaluatedFrame::new();
        tree.lower(&mut LowerContext::new(&mut frame, 0, 0));
        let markers: Vec<f64> = frame
            .column::<crate::vitem::VPath>()
            .iter()
            .map(|(_, item)| item.vpoints[0].x)
            .collect();
        // Depth-first: the deeply nested branch paints entirely first.
        assert_eq!(markers, [1.0, 3.0, 2.0]);
    }

    #[cfg(feature = "render")]
    #[test]
    fn render_extraction_preserves_order_pose_and_removes_missing_leaves() {
        use crate::vitem::{
            VPath, VStyle,
            render::{RenderVPath, RenderVStyle},
        };
        use bevy_app::SubApp;
        use bevy_ecs::{prelude::*, schedule::ScheduleLabel};
        use ranim_core::glam::DMat4;
        use ranim_core::lower::WorldTransform;
        use ranim_render::{
            RenderTransform, SceneOrder, extract::ExtractPlugin, schedule::RenderSchedule,
        };

        let outer = DAffine3::from_scale(dvec3(2.0, 3.0, 1.0));
        let first_pose =
            DAffine3::from_translation(DVec3::X) * DAffine3::from_translation(DVec3::Z);
        let second_pose = DAffine3::from_translation(DVec3::Y);
        let first = marked_vitem(1.0);
        let input = VItemNode::group(vec![
            VItemNode::leaf(first.clone()).transformed(first_pose),
            VItemNode::leaf(marked_vitem(2.0)).transformed(second_pose),
        ])
        .transformed(outer);
        let mut frame = EvaluatedFrame::new();
        input.lower(&mut LowerContext::new(&mut frame, 7, 0));

        let mut app = SubApp::new();
        app.update_schedule = Some(RenderSchedule::Extract.intern());
        app.insert_resource(frame).add_plugins((
            ExtractPlugin::<VPath>::default(),
            ExtractPlugin::<VStyle>::default(),
            ExtractPlugin::<WorldTransform>::default(),
        ));
        app.update();

        let world = app.world_mut();
        let mut outputs = world
            .query::<(
                Entity,
                &SceneOrder,
                &RenderVPath,
                &RenderVStyle,
                &RenderTransform,
            )>()
            .iter(world)
            .map(|(entity, order, path, style, tf)| {
                (entity, *order, path.clone(), style.clone(), *tf)
            })
            .collect::<Vec<_>>();
        outputs.sort_by_key(|(_, order, _, _, _)| *order);
        assert_eq!(outputs.len(), 2);
        assert_eq!(outputs[0].1, SceneOrder(0));
        assert_eq!(outputs[1].1, SceneOrder(1));
        assert_eq!(outputs[0].2.points, RenderVPath::from(&first.inner).points);
        assert_eq!(outputs[0].3, RenderVStyle::from(&first.style));
        assert_eq!(outputs[0].4.0, DMat4::from(outer * first_pose).as_mat4());
        assert_eq!(outputs[1].4.0, DMat4::from(outer * second_pose).as_mat4());
        let retained = outputs[0].0;
        let removed = outputs[1].0;

        let smaller = VItemNode::group(vec![VItemNode::leaf(first).transformed(first_pose)])
            .transformed(outer);
        {
            let mut frame = world.resource_mut::<EvaluatedFrame>();
            frame.clear();
            smaller.lower(&mut LowerContext::new(&mut frame, 7, 0));
        }
        app.update();
        assert!(app.world().entities().contains(retained));
        assert!(!app.world().entities().contains(removed));
    }

    #[test]
    fn aabb_follows_node_rotation_and_skips_empty_subgroups() {
        // Axis-aligned box x in [-1, 3], y in [-1, 1]: anchors along a
        // rectangular loop with colinear midpoint handles.
        let rect = HierarchyVItem::from_vpoints(vec![
            dvec3(-1.0, -1.0, 0.0),
            dvec3(1.0, -1.0, 0.0),
            dvec3(3.0, -1.0, 0.0),
            dvec3(3.0, 0.0, 0.0),
            dvec3(3.0, 1.0, 0.0),
            dvec3(1.0, 1.0, 0.0),
            dvec3(-1.0, 1.0, 0.0),
            dvec3(-1.0, 0.0, 0.0),
            dvec3(-1.0, -1.0, 0.0),
        ]);
        let rotated: Transformed<Node<HierarchyVItem>, DAffine3> =
            Node::leaf(rect).transformed(DAffine3::from_rotation_translation(
                DQuat::from_rotation_z(std::f64::consts::FRAC_PI_2),
                DVec3::ZERO,
            ));

        let [lo, hi] = rotated.aabb().unwrap();
        // Rotating (+90deg about Z, x' = -y, y' = x) maps the box onto
        // x in [-1, 1], y in [-1, 3].
        assert!(lo.abs_diff_eq(dvec3(-1.0, -1.0, 0.0), 1e-9), "lo is {lo:?}");
        assert!(hi.abs_diff_eq(dvec3(1.0, 3.0, 0.0), 1e-9), "hi is {hi:?}");

        // Empty frame and translated empty wrapper have no AABB, and
        // AABB-based transforms on them silently no-op.
        let empty = Node::<HierarchyVItem>::frame();
        assert_eq!(empty.aabb(), None);
        let initial_pose = DAffine3::from_translation(dvec3(50.0, 60.0, 0.0));
        let mut placed_empty = empty.transformed(initial_pose);
        assert_eq!(placed_empty.aabb(), None);
        use ranim_core::anchor::AabbPoint;
        use ranim_core::traits::{ScaleHint, ScaleTransformExt, ShiftTransformExt};
        placed_empty
            .move_anchor_to(AabbPoint::CENTER, dvec3(1.0, 2.0, 3.0))
            .scale_to(ScaleHint::X(10.0));
        assert_eq!(placed_empty.transform, initial_pose);

        // Zero-radius geometry is still real geometry (single point at origin).
        assert_eq!(
            crate::vitem::geometry::Circle::new(0.0).aabb(),
            Some([DVec3::ZERO; 2])
        );

        // Real single-point leaf + translated empty subgroups (id'd & nested)
        // must not be polluted by origin (0,0,0) or subgroup translations.
        let pt = dvec3(5.0, 2.0, 0.0);
        let tree_with_empty_subgroups = Node::<HierarchyVItem>::group(vec![
            Node::leaf(HierarchyVItem::from_vpoints(vec![pt])).into(),
            Node::frame()
                .with_id("anchor")
                .transformed(DAffine3::from_translation(dvec3(-100.0, 200.0, 0.0))),
            Node::group(vec![
                Node::frame().transformed(DAffine3::from_translation(dvec3(300.0, -400.0, 0.0))),
                Node::leaf(HierarchyVItem::from_vpoints(vec![]))
                    .transformed(DAffine3::from_translation(dvec3(999.0, 999.0, 0.0))),
            ])
            .transformed(DAffine3::from_translation(dvec3(50.0, 50.0, 0.0))),
        ]);
        assert_eq!(tree_with_empty_subgroups.aabb(), Some([pt, pt]));

        // Nested rotations compose before transforming leaf corners, avoiding
        // layer-by-layer AABB inflation (+45deg then -45deg cancels to identity).
        let rot_pos = DAffine3::from_rotation_z(std::f64::consts::FRAC_PI_4);
        let rot_neg = DAffine3::from_rotation_z(-std::f64::consts::FRAC_PI_4);
        let cancelled_inside = Node::<DVec3>::group(vec![
            Node::group(vec![
                Node::group(vec![
                    Node::leaf(dvec3(-1.0, -1.0, 0.0)),
                    Node::leaf(dvec3(1.0, 1.0, 0.0)),
                ])
                .transformed(rot_neg),
            ])
            .transformed(rot_pos),
        ]);
        let [lo, hi] = cancelled_inside.aabb().unwrap();
        assert!(lo.abs_diff_eq(dvec3(-1.0, -1.0, 0.0), 1e-9), "lo is {lo:?}");
        assert!(hi.abs_diff_eq(dvec3(1.0, 1.0, 0.0), 1e-9), "hi is {hi:?}");
    }

    #[test]
    fn centroid_weights_each_flattened_leaf_equally() {
        // One side has 3 leaves at x = 3, 4, 5; the other a single leaf at
        // x = -36. Equal weighting gives (3+4+5-36)/4 = -6, while per-child
        // weighting (subtree average 4 mixed half-and-half) would give -16.
        let asymmetric = Node::<DVec3>::group(vec![
            Node::group(vec![
                Node::leaf(dvec3(3.0, 0.0, 0.0)),
                Node::leaf(dvec3(4.0, 0.0, 0.0)),
                Node::leaf(dvec3(5.0, 0.0, 0.0)),
            ]),
            Node::leaf(dvec3(-36.0, 0.0, 0.0)),
        ]);

        let centroid = Centroid.locate(&asymmetric).unwrap();
        assert!(
            centroid.abs_diff_eq(dvec3(-6.0, 0.0, 0.0), 1e-9),
            "centroid is {centroid:?}"
        );

        let empty = Node::<DVec3>::frame();
        assert_eq!(Centroid.locate(&empty), None);
    }

    #[test]
    fn alignment_fills_missing_nodes_with_transparent_clones() {
        // Leaf <-> group mismatch: each absent payload/child is filled with
        // a transparent clone of the present side.
        let left = Node::leaf(stroked_vitem(0.0));
        let right = Node::<HierarchyVItem>::group(vec![
            Node::leaf(stroked_vitem(2.0)).transformed(DAffine3::from(Translation(DVec3::Y))),
        ]);

        assert!(!left.is_aligned(&right));
        let mut left = left;
        let mut right = right;
        left.align_with(&mut right);
        assert!(left.is_aligned(&right));
        assert_eq!(left.children().len(), 1);
        assert_eq!(right.children().len(), 1);
        assert_eq!(
            right
                .item()
                .unwrap()
                .style
                .stroke_rgbas
                .first()
                .unwrap()
                .0
                .w,
            0.0
        );
        assert_eq!(
            left.item().unwrap().style.stroke_rgbas.first().unwrap().0.w,
            1.0
        );

        // Lerping fades the filled positions while the original payload
        // stays put and the child pose is static.
        let mid = left.lerp(&right, 0.5);
        assert_eq!(mid.children().len(), 1);
        let mid_item = mid.item().unwrap();
        assert!((mid_item.vpoints()[0].x - 0.0).abs() < 1e-6);
        assert!((mid_item.style.stroke_rgbas.first().unwrap().0.w - 0.5).abs() < 1e-6);
        let (mid_world, mid_leaf) = mid.leaves().nth(1).unwrap();
        assert!((mid_leaf.vpoints()[0].x - 2.0).abs() < 1e-6);
        assert!((mid_leaf.style.stroke_rgbas.first().unwrap().0.w - 0.5).abs() < 1e-6);
        assert_affine_eq(mid_world, DAffine3::from_translation(DVec3::Y));

        // Different sibling counts: the shorter side is padded with fully
        // transparent stand-ins and the originals stay opaque.
        let big = Node::<HierarchyVItem>::group(vec![
            Node::leaf(stroked_vitem(0.0)),
            Node::leaf(stroked_vitem(10.0)),
        ]);
        let small = Node::<HierarchyVItem>::group(vec![Node::leaf(stroked_vitem(20.0))]);
        assert!(!big.is_aligned(&small));
        let mut big = big;
        let mut small = small;
        small.align_with(&mut big);
        assert!(big.is_aligned(&small));
        assert_eq!(small.children().len(), 2);
        let stand_in = small.children()[1].inner.item().unwrap();
        assert_eq!(stand_in.style.stroke_rgbas.first().unwrap().0.w, 0.0);
        assert_eq!(stand_in.style.fill_rgbas.first().unwrap().0.w, 0.0);
        let original = small.children()[0].inner.item().unwrap();
        assert_eq!(original.style.stroke_rgbas.first().unwrap().0.w, 1.0);
    }

    #[test]
    fn interpolation_moves_poses_only() {
        let geometry =
            || HierarchyVItem::from_vpoints(vec![dvec3(0.0, 0.0, 0.0), dvec3(1.0, 0.0, 0.0)]);
        let start: Transformed<Node<HierarchyVItem>, DAffine3> = Node::leaf(geometry())
            .with_id("start")
            .transformed(DAffine3::from(Translation(dvec3(1.0, 0.0, 0.0))));
        let end: Transformed<Node<HierarchyVItem>, DAffine3> = Node::leaf(geometry())
            .with_id("end")
            .transformed(DAffine3::from(Translation(dvec3(3.0, 2.0, 0.0))));

        assert!(start.is_aligned(&end));
        let mid = start.lerp(&end, 0.5);
        assert_affine_eq(
            mid.transform,
            DAffine3::from_translation(dvec3(2.0, 1.0, 0.0)),
        );
        assert_eq!(mid.inner.id.as_deref(), Some("end"));
    }

    #[test]
    #[should_panic(expected = "aligned")]
    fn unaligned_kind_lerp_panics_with_guidance() {
        let leaf: Node<u32> = Node::leaf(1);
        let group: Node<u32> = Node::group(vec![Node::leaf(2)]);
        drop(leaf.lerp(&group, 0.5));
    }

    #[test]
    fn unequal_sibling_counts_follow_vecs_truncating_zip() {
        let few = Node::<u32>::group(vec![Node::leaf(1)]);
        let many = Node::<u32>::group(vec![Node::leaf(1), Node::leaf(2), Node::leaf(3)]);
        let mid = many.lerp(&few, 0.5);
        assert_eq!(mid.children().len(), 1);
    }

    #[test]
    fn partial_forwards_ranges_down_recursively() {
        let base = stroked_vitem(0.0);
        let tree = Node::<HierarchyVItem>::group(vec![Node::leaf(base.clone()); 2])
            .transformed(DAffine3::from_translation(DVec3::X));
        for (partial, expected) in [
            (tree.get_partial(0.25..0.75), base.get_partial(0.25..0.75)),
            (
                tree.get_partial_closed(0.25..0.75),
                base.get_partial_closed(0.25..0.75),
            ),
        ] {
            assert_eq!(partial.transform, tree.transform);
            assert_eq!(
                partial
                    .inner
                    .leaves()
                    .map(|(_, leaf)| leaf)
                    .collect::<Vec<_>>(),
                [&expected; 2]
            );
        }
    }

    #[test]
    fn empty_is_a_bare_leaf_with_empty_geometry() {
        // An unplaced node carries no pose, so `Empty` only fixes the
        // structure: a payload of empty geometry, no children.
        let empty = Node::<HierarchyVItem>::empty();
        assert!(empty.is_leaf());
        assert_eq!(empty.children().len(), 0);
        let leaf = empty.item().unwrap();
        assert_eq!(leaf.stroke_width(), 0.0);
        assert!(
            !leaf
                .style
                .fill_rgbas
                .iter()
                .any(|rgba| rgba.0 != Vec4::ZERO)
        );

        // Placing it defaults to the storage group's identity pose.
        let placed: Transformed<Node<HierarchyVItem>, DAffine3> = empty.into();
        assert_eq!(placed.transform, DAffine3::IDENTITY);
    }

    #[test]
    fn map_inner_maps_payloads_and_keeps_the_shape() {
        let tree = Node::<u32, Translation>::group(vec![
            Node::leaf(1)
                .with_id("one")
                .transformed(Translation(DVec3::X)),
            Node::group(vec![Node::leaf(2)]).into(),
        ]);
        let mapped = tree.map_inner(|payload| payload * 10);

        assert_eq!(
            mapped.get(&[0]).unwrap().inner.item(),
            Some(&10),
            "ids and shape survive mapping"
        );
        assert_eq!(mapped.get(&[0]).unwrap().inner.id.as_deref(), Some("one"));
        assert_eq!(mapped.get(&[0]).unwrap().transform, Translation(DVec3::X));
        assert_eq!(mapped.get(&[1, 0]).unwrap().inner.item(), Some(&20));
    }

    #[test]
    fn id_and_index_lookups_address_placements() {
        // A node's own id addresses its frame, not a placement: the root
        // itself cannot be looked up.
        let root = Node::<(), DAffine3>::leaf(()).with_id("root");
        assert!(root.by_id("root").is_none());
        assert_eq!(root.by_id_path("root"), None);

        // Index paths walk children and fail closed.
        let tree = Node::<u32>::group(vec![
            Node::group(vec![Node::leaf(1), Node::leaf(2)]),
            Node::leaf(3),
        ]);
        assert!(tree.get(&[]).is_none());
        assert_eq!(tree.get(&[0]).unwrap().inner.children().len(), 2);
        assert_eq!(tree.get(&[0, 1]).unwrap().inner.item(), Some(&2));
        assert_eq!(tree.get(&[1]).unwrap().inner.item(), Some(&3));
        assert!(tree.get(&[2]).is_none());
        // Cannot descend into a leaf.
        assert!(tree.get(&[1, 0]).is_none());

        let mut tree = tree;
        let target = tree.get_mut(&[0, 0]).unwrap();
        assert_eq!(target.inner.item(), Some(&1));
        target.transform = DAffine3::from(Translation(DVec3::X));
        assert_eq!(
            tree.get(&[0, 0]).unwrap().transform,
            DAffine3::from(Translation(DVec3::X))
        );

        // External labels: duplicates resolve preorder-first, and mutation
        // reaches exactly the addressed placement.
        let tree = Node::<(), DAffine3>::group(vec![
            Node::leaf(()).with_id("dup"),
            Node::group(vec![
                Node::leaf(()).with_id("dup"),
                Node::leaf(()).with_id("other"),
            ]),
        ]);
        assert!(tree.by_id("dup").unwrap().inner.is_leaf());
        assert_eq!(tree.by_ids("dup").len(), 2);
        assert_eq!(tree.by_id_path("dup"), Some(vec![0]));
        assert_eq!(tree.by_id_path("other"), Some(vec![1, 1]));
        assert!(tree.by_id("missing").is_none());

        let mut tree = tree;
        tree.by_id_mut("other").unwrap().inner.id = Some("renamed".into());
        assert!(tree.by_id("other").is_none());
        assert!(tree.by_id("renamed").is_some());
    }

    #[test]
    fn styling_traits_read_first_leaf_and_write_every_leaf() {
        let mut tree = Node::<HierarchyVItem>::group(vec![
            Node::leaf(stroked_vitem(0.0)),
            Node::group(vec![
                Node::leaf(stroked_vitem(5.0)),
                Node::leaf(stroked_vitem(9.0)),
            ]),
        ]);

        // Getters report the first leaf encountered in DFS order.
        assert_eq!(tree.stroke_width(), 0.04);
        tree.set_opacity(0.5);
        let opacities: Vec<f32> = tree
            .leaves_mut()
            .map(|leaf| leaf.style.stroke_rgbas.first().unwrap().0.w)
            .collect();
        assert_eq!(opacities, [0.5, 0.5, 0.5]);

        // Stroke functions forward to each leaf independently.
        tree.set_stroke_width(1.0);
        let widths: Vec<f32> = tree.leaves_mut().map(|leaf| leaf.stroke_width()).collect();
        assert_eq!(widths, [1.0, 1.0, 1.0]);

        // An empty tree warns and reports neutral values.
        let empty = Node::<HierarchyVItem>::frame();
        assert_eq!(empty.stroke_width(), 0.0);
        assert_eq!(empty.fill_color(), css::WHITE);
    }
}
