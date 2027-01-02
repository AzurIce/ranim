//! Runtime animation nodes and their interpreters.
//!
//! This is the closed core of the animation tree: [`NodeContent`] is the
//! runtime vocabulary (`Stack`, `Sequence`, `Scoped`, or `Leaf`), [`AnimNode`]
//! wraps it with the timing shell (body window plus declarative `hold_before` /
//! `hold_after` clamping), and all structural traversals — visual evaluation
//! directly into [`LowerContext`] and seal-time audio baking — live here.
//! Authoring tools read retained definitions in
//! [`crate::animation::def_node`] instead.
//!
//! Authoring sugar (`AnimSequence`, `AnimStack`, `AnimLagged`) is layered on
//! top in [`crate::animation::compose`]; user leaf protocols live in
//! [`crate::animation::eval`]; scoped timeline modifiers live in
//! [`crate::animation::scope`].

use std::ops::Range;

use crate::{
    audio::AudioTrack,
    lower::{ItemTags, Lower, LowerContext},
};

use super::{
    eval::{CloneableEval, Eval, EvalDyn},
    refs::{DerivedNode, DerivedScopeTrack, TagSpec},
    scope::ScopeTrack,
};

/// Runtime structure: parallel `Stack`, sequential `Sequence`, modifier
/// `Scoped`, tagged subtree `Tagged`, derived node `Derived`, derived scope
/// `DerivedScoped`, or a single `Leaf` payload.
pub(in crate::animation) enum NodeContent {
    /// Parallel container: evaluates active children in order, scoping each
    /// child's `FrameItemId` via `ctx.with_id(idx, ...)` so sibling tracks
    /// never drift when other tracks enter or leave their windows.
    Stack(Vec<AnimNode>),
    /// Sequential container: evaluates active children in order while passing
    /// the parent `FrameItemId` through unchanged so consecutive segments and
    /// holds preserve continuous entity identity.
    Sequence(Vec<AnimNode>),
    /// Scoped modifier: evaluates `scope` on its own local time window, pushes
    /// it onto [`LowerContext`] when active, and evaluates `child` inside it.
    Scoped {
        scope: ScopeTrack,
        child: Box<AnimNode>,
    },
    /// Tagged subtree exposing its typed value (`ItemRef<T>`) or lowered frame
    /// (`NodeRef`), and pushing [`ItemTags`] onto [`LowerContext`].
    Tagged { tag: TagSpec, child: Box<AnimNode> },
    /// Derived visual node evaluated from referenced tags in Pass 1.
    Derived(DerivedNode),
    /// Derived scope modifier evaluated from referenced tags in Pass 1.
    DerivedScoped {
        scope: DerivedScopeTrack,
        child: Box<AnimNode>,
    },
    /// A visual or audio leaf without animation children.
    Leaf(LeafContent),
}

/// The payloads interpreted at the leaves of the runtime tree.
pub(in crate::animation) enum LeafContent {
    /// A typed evaluator (`Eval` implementation) — no children.
    Anim(Box<dyn EvalDyn>),
    /// An audio leaf: its track resolves through the seal-time bake.
    ///
    /// Boxed: a track is the fattest payload in the tree, and sibling
    /// scanning (window checks over many nodes) is cache-bound — nodes stay
    /// slim, the track pays one indirection only when audible.
    Audio(Box<AudioTrack>),
}

/// A single runtime animation node: one closed [`NodeContent`] plus everything
/// every kind shares — the subtree, the content axis, and the timing shell
/// (body window, declarative hold margins, rate, enable) in this node's
/// parent's coordinates.
pub struct AnimNode {
    pub(in crate::animation) content: NodeContent,
    /// Length of this node's content time axis, in seconds: the sequence
    /// cursor or stack/scoped extent for containers, a sound's play window, or
    /// `1.0` for bare visual leaves.
    pub(in crate::animation) internal_time_secs: f64,
    pub(in crate::animation) rate_func: Option<fn(f64) -> f64>,
    /// Playback window of the animation body itself (`play_start..play_end`).
    pub(in crate::animation) time_range: Range<f64>,
    /// Leading hold duration before `time_range.start`, clamping evaluation to
    /// `time_range.start` (`alpha = rate(0.0)`).
    pub(in crate::animation) hold_before: f64,
    /// Trailing hold duration after `time_range.end`, clamping evaluation to
    /// `time_range.end` (`alpha = rate(1.0)`).
    pub(in crate::animation) hold_after: f64,
    /// Whether the final parent boundary may include this node's right endpoint.
    /// Sequence lowering closes it when a later point animation wins.
    pub(in crate::animation) end_inclusive: bool,
    /// Whether this node's window was not explicitly set and may be auto-sized
    /// during `try_seal()` (for `Derived` `auto_range` and auto-sized wrappers).
    pub(in crate::animation) auto_range: bool,
    pub(in crate::animation) enabled: bool,
    pub(in crate::animation) anim_name: &'static str,
}

/// An affine map from global seconds to content seconds: `t = a + b·x`.
///
/// Composed by the seal-time audio bake ([`bake_audio`]) while every rate
/// function along the path is linear; a non-linear rate drops it.
#[derive(Clone, Copy)]
pub(crate) struct MixAff {
    a: f64,
    b: f64,
}

impl MixAff {
    pub(crate) const IDENTITY: Self = Self { a: 0.0, b: 1.0 };

    /// Compose `y = m_a + m_b·x` after `self`: `y = m_a + m_b·(a + b·x)`.
    fn then(self, m_a: f64, m_b: f64) -> Self {
        Self {
            a: m_a + m_b * self.a,
            b: m_b * self.b,
        }
    }

    /// The global time whose image is `y` (`b > 0` on every audio path).
    fn inv_y(&self, y: f64) -> f64 {
        (y - self.a) / self.b
    }
}

impl AnimNode {
    /// Explicitly place a prepared evaluator in a local window of `duration_secs`.
    ///
    /// Implementing `Eval` alone does not select a default playback duration.
    ///
    /// # Panics
    ///
    /// Panics unless the duration is finite and non-negative.
    pub fn from_eval<E>(eval: E, duration_secs: f64) -> Self
    where
        E: Eval + 'static,
        E::Output: Lower,
    {
        assert!(
            duration_secs.is_finite() && duration_secs >= 0.0,
            "animation duration must be finite and non-negative"
        );
        Self {
            content: NodeContent::Leaf(LeafContent::Anim(Box::new(eval))),
            internal_time_secs: 1.0,
            rate_func: None,
            time_range: 0.0..duration_secs,
            hold_before: 0.0,
            hold_after: 0.0,
            end_inclusive: true,
            auto_range: false,
            enabled: true,
            anim_name: std::any::type_name::<E>(),
        }
    }

    /// Like [`Self::from_eval`], for evaluators whose output is known to
    /// implement `Clone` so `CapturedValue` attaches `clone_lower_fn`.
    pub(in crate::animation) fn from_eval_cloneable<E>(eval: E, duration_secs: f64) -> Self
    where
        E: Eval + 'static,
        E::Output: Lower + Clone,
    {
        assert!(
            duration_secs.is_finite() && duration_secs >= 0.0,
            "animation duration must be finite and non-negative"
        );
        Self {
            content: NodeContent::Leaf(LeafContent::Anim(Box::new(CloneableEval(eval)))),
            internal_time_secs: 1.0,
            rate_func: None,
            time_range: 0.0..duration_secs,
            hold_before: 0.0,
            hold_after: 0.0,
            end_inclusive: true,
            auto_range: false,
            enabled: true,
            anim_name: std::any::type_name::<E>(),
        }
    }

    /// This node's children — `Stack` and `Sequence` return their child slice,
    /// `Scoped`/`Tagged`/`DerivedScoped` return a 1-element slice of their
    /// wrapped child, and leaves/`Derived` read as empty.
    pub fn children(&self) -> &[AnimNode] {
        match &self.content {
            NodeContent::Stack(children) | NodeContent::Sequence(children) => children,
            NodeContent::Scoped { child, .. }
            | NodeContent::Tagged { child, .. }
            | NodeContent::DerivedScoped { child, .. } => std::slice::from_ref(child.as_ref()),
            NodeContent::Leaf(_) | NodeContent::Derived(_) => &[],
        }
    }

    /// Mutable access to child nodes; leaves and `Derived` return an empty slice.
    pub fn children_mut(&mut self) -> &mut [AnimNode] {
        match &mut self.content {
            NodeContent::Stack(children) | NodeContent::Sequence(children) => children,
            NodeContent::Scoped { child, .. }
            | NodeContent::Tagged { child, .. }
            | NodeContent::DerivedScoped { child, .. } => std::slice::from_mut(child.as_mut()),
            NodeContent::Leaf(_) | NodeContent::Derived(_) => &mut [],
        }
    }

    /// Playback window of the animation body itself (`play_start..play_end`),
    /// excluding `hold_before` and `hold_after`.
    pub fn time_range(&self) -> Range<f64> {
        self.time_range.clone()
    }

    /// Leading hold duration before [`Self::time_range`], in seconds.
    pub fn hold_before(&self) -> f64 {
        self.hold_before
    }

    /// Trailing hold duration after [`Self::time_range`], in seconds.
    pub fn hold_after(&self) -> f64 {
        self.hold_after
    }

    /// Total active window including holds:
    /// `(time_range.start - hold_before)..(time_range.end + hold_after)`.
    pub fn active_range(&self) -> Range<f64> {
        (self.time_range.start - self.hold_before)..(self.time_range.end + self.hold_after)
    }

    /// Duration of the animation body itself, in seconds.
    pub fn duration_secs(&self) -> f64 {
        self.time_range.end - self.time_range.start
    }

    /// Total active duration including `hold_before` and `hold_after`, in seconds.
    pub fn active_duration_secs(&self) -> f64 {
        let active = self.active_range();
        active.end - active.start
    }

    /// Whether this clip contributes a value.
    pub fn enabled(&self) -> bool {
        self.enabled
    }

    /// Display name, normally the concrete evaluator type name captured before erasure.
    pub fn anim_name(&self) -> &str {
        self.anim_name
    }

    /// Whether the given scene time is inside this clip's active window
    /// (including holds and the right endpoint unless excluded during sequence
    /// lowering).
    pub fn active_at(&self, sec: f64) -> bool {
        let active = self.active_range();
        sec >= active.start && (sec < active.end || (self.end_inclusive && sec == active.end))
    }

    /// Compute the rate-warped progress in this cell's local coordinates.
    ///
    /// `sec` is clamped to `[time_range.start, time_range.end]` before
    /// normalization and rate warping so `hold_before` freezes at the start
    /// state and `hold_after` freezes at the end state. A zero-duration cell
    /// reports `alpha == 1.0`.
    pub(in crate::animation) fn local_alpha(&self, sec: f64) -> f64 {
        let clamped = sec.clamp(self.time_range.start, self.time_range.end);
        let duration = self.duration_secs();
        let raw = if duration == 0.0 {
            1.0
        } else {
            (clamped - self.time_range.start) / duration
        };
        self.rate_func.map_or(raw, |rate| rate(raw))
    }

    /// Evaluate this node at `sec` directly into `ctx` — the ONLY visual
    /// evaluation entry.
    ///
    /// Remaps `sec` to this node's clamped local `alpha` (via its rate
    /// function), then evaluates the content:
    ///
    /// - `Stack` scopes each active child under `ctx.with_id(idx, ...)`;
    /// - `Sequence` passes the parent `FrameItemId` straight through;
    /// - `Scoped` evaluates its [`ScopeTrack`] and applies it around `child`;
    /// - `Leaf::Anim` lowers directly into `ctx`;
    /// - `Leaf::Audio` is a no-op (audio resolves through [`bake_audio`]).
    pub(crate) fn eval_at(&self, sec: f64, ctx: &mut LowerContext<'_>) {
        if !self.enabled || !self.active_at(sec) {
            return;
        }
        let alpha = self.local_alpha(sec);
        match &self.content {
            NodeContent::Stack(children) => {
                let content = self.internal_time_secs * alpha;
                for (idx, child) in children.iter().enumerate() {
                    if child.contains_sec(content, self.internal_time_secs) {
                        ctx.with_id(idx, |ctx| child.eval_at(content, ctx));
                    }
                }
            }
            NodeContent::Sequence(children) => {
                let content = self.internal_time_secs * alpha;
                for child in children {
                    if child.contains_sec(content, self.internal_time_secs) {
                        child.eval_at(content, ctx);
                    }
                }
            }
            NodeContent::Scoped { scope, child } => {
                let content = self.internal_time_secs * alpha;
                if child.contains_sec(content, self.internal_time_secs) {
                    scope.eval_with(content, self.internal_time_secs, ctx, &mut |ctx| {
                        child.eval_at(content, ctx);
                    });
                }
            }
            NodeContent::Tagged { tag, child } => {
                let content = self.internal_time_secs * alpha;
                if child.contains_sec(content, self.internal_time_secs) {
                    ctx.with_scope(ItemTags(vec![tag.id]), |ctx| {
                        child.eval_at(content, ctx);
                    });
                }
            }
            NodeContent::DerivedScoped { child, .. } => {
                let content = self.internal_time_secs * alpha;
                if child.contains_sec(content, self.internal_time_secs) {
                    child.eval_at(content, ctx);
                }
            }
            NodeContent::Derived(_) => {}
            NodeContent::Leaf(LeafContent::Anim(eval)) => eval.eval_frame(alpha, ctx),
            NodeContent::Leaf(LeafContent::Audio(_)) => {}
        }
    }

    /// Bake this subtree's audio into `pcm` (the whole timeline's interleaved
    /// stereo buffer, absolute frame indices), collecting what cannot be
    /// pre-mixed.
    ///
    /// Audio baking strictly uses the animation body's [`Self::time_range`]
    /// (never `hold_before` / `hold_after`), so held frames never replay or
    /// stretch audio. `Scoped` nodes are traversed transparently via
    /// [`Self::children`], preserving their timing remaps.
    pub(crate) fn bake_into<'a>(
        &'a self,
        span: (f64, f64),
        aff: Option<MixAff>,
        path: &mut Vec<&'a Self>,
        warp_paths: &mut Vec<Vec<&'a Self>>,
        pcm: &mut [f32],
        sample_rate: f64,
    ) {
        if !self.enabled {
            return;
        }
        let lo = span.0.max(self.time_range.start);
        let hi = span.1.min(self.time_range.end);
        if lo >= hi {
            return;
        }
        let internal = self.internal_time_secs;
        let linear = self.rate_func.is_none();
        // This node's map in parent coordinates: t = m_a + m_b·x.
        let (m_a, m_b) = if linear {
            let m_b = internal / self.duration_secs();
            (-self.time_range.start * m_b, m_b)
        } else {
            (0.0, f64::NAN)
        };
        let new_span = if linear {
            (m_a + m_b * lo, m_a + m_b * hi)
        } else {
            (0.0, internal)
        };
        path.push(self);
        match &self.content {
            NodeContent::Leaf(LeafContent::Audio(track)) => {
                if let Some(aff) = aff.filter(|_| linear) {
                    // Audible where content time ∈ [0, play window): the
                    // affine inverts that range into global frames exactly.
                    // (ceil is the exclusive upper edge; the lower edge
                    // takes an epsilon against the seconds↔frames round
                    // trip — both conventions match `sample_at`'s half-open
                    // play window.)
                    let clo = new_span.0.max(0.0);
                    let chi = new_span.1.min(internal);
                    if clo < chi {
                        let total = aff.then(m_a, m_b);
                        let g_lo =
                            ((total.inv_y(clo) * sample_rate - 1e-9).ceil() as i64).max(0) as usize;
                        let g_hi = ((total.inv_y(chi) * sample_rate).ceil() as i64)
                            .min((pcm.len() / 2) as i64)
                            .max(0) as usize;
                        if g_lo < g_hi {
                            track.mix_span_into(total.a, total.b, g_lo, g_hi, sample_rate, pcm);
                        }
                    }
                } else {
                    // Warped path: keep it for the residual pass.
                    warp_paths.push(path.clone());
                }
            }
            // Stack, Sequence, and Scoped recurse via `children()`; visual leaves have none.
            _ => {
                let new_aff = if linear {
                    aff.map(|aff| aff.then(m_a, m_b))
                } else {
                    None
                };
                for child in self.children() {
                    child.bake_into(new_span, new_aff, path, warp_paths, pcm, sample_rate);
                }
            }
        }
        path.pop();
    }

    /// Whether any sound leaf lives in this subtree (enabled or not).
    pub(crate) fn has_audio(&self) -> bool {
        match &self.content {
            NodeContent::Leaf(LeafContent::Audio(_)) => true,
            _ => self.children().iter().any(AnimNode::has_audio),
        }
    }

    pub(in crate::animation) fn contains_sec(&self, sec: f64, parent_duration: f64) -> bool {
        let active = self.active_range();
        active.contains(&sec) || (self.end_inclusive && sec == parent_duration && sec == active.end)
    }

    /// The content step declared by an iterative visual leaf.
    pub fn sim_step(&self) -> Option<f64> {
        match &self.content {
            NodeContent::Leaf(LeafContent::Anim(eval)) => eval.sim_step(),
            _ => None,
        }
    }
}

/// The non-linear remainder of the audio plane, as a compact tree.
///
/// Built at bake time from the collected root-to-leaf paths of sound leaves
/// behind non-linear rates, sharing common prefixes so ancestors evaluate
/// once per sample. Every node carries only what the per-sample walk reads
/// — the timing shell (body `window`, never holds) and the track reference,
/// ~40 bytes — because sibling scanning is cache-bound: a warp container
/// forces its children to be window-checked per sample, and fat nodes would
/// stream ~2× the bytes. (Every residual node is enabled by construction — the
/// bake skips disabled subtrees.)
enum Residual<'a> {
    Leaf {
        window: Range<f64>,
        internal: f64,
        rate: Option<fn(f64) -> f64>,
        track: &'a AudioTrack,
    },
    Node {
        window: Range<f64>,
        internal: f64,
        rate: Option<fn(f64) -> f64>,
        children: Vec<Residual<'a>>,
    },
}

/// Construction-time residual: paths keyed by node identity, so shared
/// prefixes merge soundly; [`ResidualLink::compact`] then flattens it into
/// the walked form.
enum ResidualLink<'a> {
    Leaf(&'a AnimNode),
    Node {
        node: &'a AnimNode,
        children: Vec<ResidualLink<'a>>,
    },
}

impl<'a> ResidualLink<'a> {
    fn node(&self) -> &'a AnimNode {
        match self {
            ResidualLink::Leaf(node) | ResidualLink::Node { node, .. } => node,
        }
    }

    /// Insert a root-to-leaf `path` into the forest, reusing shared prefixes.
    fn insert(forest: &mut Vec<ResidualLink<'a>>, path: &[&'a AnimNode]) {
        let Some((&head, rest)) = path.split_first() else {
            return;
        };
        let slot = match forest
            .iter_mut()
            .find(|link| std::ptr::eq(link.node(), head))
        {
            Some(slot) => slot,
            None => {
                forest.push(ResidualLink::Node {
                    node: head,
                    children: Vec::new(),
                });
                forest.last_mut().expect("just pushed")
            }
        };
        match slot {
            ResidualLink::Leaf(_) => {}
            ResidualLink::Node { children, .. } => {
                if rest.is_empty() {
                    // The path's head is its only node: an audio leaf.
                    *slot = ResidualLink::Leaf(head);
                } else {
                    ResidualLink::insert(children, rest);
                }
            }
        }
    }

    /// Flatten into the compact walked form.
    fn compact(&self) -> Residual<'a> {
        let node = self.node();
        let window = node.time_range.clone();
        let internal = node.internal_time_secs;
        let rate = node.rate_func;
        match self {
            ResidualLink::Leaf(_) => match &node.content {
                NodeContent::Leaf(LeafContent::Audio(track)) => Residual::Leaf {
                    window,
                    internal,
                    rate,
                    track,
                },
                _ => unreachable!("warp paths only end at audio leaves"),
            },
            ResidualLink::Node { children, .. } => Residual::Node {
                window,
                internal,
                rate,
                children: children.iter().map(|c| c.compact()).collect(),
            },
        }
    }
}

impl Residual<'_> {
    /// This residual branch's stereo sample at scene time `x` — point
    /// semantics, identical to a full-tree walk restricted to warp paths.
    fn sample_at(&self, x: f64) -> [f32; 2] {
        let (window, internal, rate) = match self {
            Residual::Leaf {
                window,
                internal,
                rate,
                ..
            }
            | Residual::Node {
                window,
                internal,
                rate,
                ..
            } => (window, internal, rate),
        };
        if x < window.start || x >= window.end {
            return [0.0; 2];
        }
        let raw = (x - window.start) / (window.end - window.start);
        let own = internal * rate.map_or(raw, |rate| rate(raw));
        match self {
            Residual::Leaf { track, .. } => track.sample_at(own),
            Residual::Node { children, .. } => {
                let mut acc = [0.0; 2];
                for child in children {
                    let [l, r] = child.sample_at(own);
                    acc[0] += l;
                    acc[1] += r;
                }
                acc
            }
        }
    }
}

/// Bake the tree's whole audio plane over `[0, total_secs]` into one
/// interleaved stereo buffer at `sample_rate`.
///
/// Two passes, neither mutating the tree: (1) a single descent pre-mixes
/// every sound leaf whose path is entirely linear into `pcm`; (2) the
/// collected paths of everything behind non-linear rates are folded into a
/// [`Residual`] forest and walked once per output sample — shared ancestors
/// evaluate once, linear and silent branches are gone entirely.
pub(crate) fn bake_audio(animations: &[AnimNode], total_secs: f64, sample_rate: f64) -> Vec<f32> {
    if !animations.iter().any(AnimNode::has_audio) {
        return Vec::new();
    }
    let out_frames = (total_secs * sample_rate).ceil() as usize;
    let mut pcm = vec![0.0f32; out_frames * 2];

    let mut warp_paths: Vec<Vec<&AnimNode>> = Vec::new();
    let mut path = Vec::new();
    for cell in animations {
        cell.bake_into(
            (0.0, total_secs),
            Some(MixAff::IDENTITY),
            &mut path,
            &mut warp_paths,
            &mut pcm,
            sample_rate,
        );
    }

    let mut links: Vec<ResidualLink> = Vec::new();
    for cells in &warp_paths {
        ResidualLink::insert(&mut links, cells);
    }
    let forest: Vec<Residual> = links.iter().map(|l| l.compact()).collect();
    if !forest.is_empty() {
        for frame in 0..out_frames {
            let x = frame as f64 / sample_rate;
            let mut acc = [0.0f32; 2];
            for root in &forest {
                let [l, r] = root.sample_at(x);
                acc[0] += l;
                acc[1] += r;
            }
            pcm[frame * 2] += acc[0];
            pcm[frame * 2 + 1] += acc[1];
        }
    }
    pcm
}
