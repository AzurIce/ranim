use color::{AlphaColor, Srgb, palette::css, rgb8, rgba};
use glam::{DAffine2, DAffine3, DMat3, DVec3, dvec3};
use ranim_core::anchor::Aabb;
use ranim_core::lower::{Lower, LowerContext};
use ranim_core::traits::{ApplyTransform, FillColor, Opacity, StrokeColor, StrokeWidth};
use ranim_core::traits::{PointsFunc, Rigid, TransformGroup};
use ranim_core::transformed::Transformed;
use ranim_core::utils::bezier::PathBuilder;
use ranim_core::{color, components::width::Width, glam};
use tracing::warn;

use super::{FillRule, VItem};
use crate::hierarchy::{Node, PlacedLeaves};

// MARK: ### SvgItem ###
/// An Svg Item.
///
/// Its inner is a [`Node`] tree of [`VItem`]s that mirrors the group
/// structure of the source SVG: every `usvg` group becomes a group node
/// carrying its **relative** transform (never baked into point data), and
/// every path becomes a leaf holding its raw geometry. The root node's
/// transform carries the whole placement, so repositioning an [`SvgItem`]
/// is O(1) and never rewrites points.
///
/// Use [`Vec::<VItem>::from`] to flatten into baked items, and
/// [`SvgItem::by_id`] to address subtrees by their SVG element id.
#[derive(Clone, Debug)]
pub struct SvgItem(Transformed<Node<VItem>, DAffine3>);

impl From<SvgItem> for Vec<VItem> {
    /// Flatten the hierarchy depth-first (painter's-algorithm order),
    /// baking each leaf's accumulated world affine into a clone of its
    /// [`VItem`].
    fn from(value: SvgItem) -> Self {
        value
            .0
            .leaves()
            .map(|(world, leaf)| {
                let mut vitem = leaf.clone();
                vitem.apply_affine3(world);
                vitem
            })
            .collect()
    }
}

impl SvgItem {
    /// Creates a new SvgItem from a SVG string
    ///
    /// The tree is centered on its own bounding box and flipped over the
    /// x axis (SVG's y-down coordinates become y-up), matching the
    /// composition of the old `move_to(ZERO)` + `rotate_on_x(PI)` pipeline
    /// — but as an O(1) root pose instead of baked points.
    pub fn new(svg: impl AsRef<str>) -> Self {
        let tree =
            usvg::Tree::from_str(svg.as_ref(), &usvg::Options::default()).expect("invalid svg");
        let mut item = Self::from_tree(&tree);
        if let Some([min, max]) = item.0.aabb() {
            let center = (min + max) * 0.5;
            item.0.compose_outer(
                Rigid::from_axis_angle(DVec3::X, std::f64::consts::PI)
                    .compose(&Rigid::from_translation(-center)),
            );
        }
        item
    }

    /// Build the hierarchy from a `usvg` tree, preserving its structure.
    ///
    /// Unlike [`SvgItem::new`], no root normalization happens: coordinates
    /// stay in the SVG's local (y-down) space. This keeps
    /// [`vitems_from_tree`] behaving exactly like its pre-hierarchy
    /// counterpart.
    pub fn from_tree(tree: &usvg::Tree) -> Self {
        Self(build_group_node(tree.root(), usvg::Transform::identity()))
    }

    /// The underlying hierarchy tree, including its root placement.
    pub fn tree(&self) -> &Transformed<Node<VItem>, DAffine3> {
        &self.0
    }

    /// The underlying hierarchy tree, mutably.
    pub fn tree_mut(&mut self) -> &mut Transformed<Node<VItem>, DAffine3> {
        &mut self.0
    }

    /// Consume the item, returning the underlying placed hierarchy tree.
    pub fn into_tree(self) -> Transformed<Node<VItem>, DAffine3> {
        self.0
    }

    /// The leaf payload of the first node (depth-first) whose id matches,
    /// or — when the id sits on a group — the first leaf of that subtree.
    ///
    /// SVG ids may be set on groups, so such lookups resolve to the group's
    /// first leaf; use [`SvgItem::tree`] for structural access.
    pub fn by_id(&self, id: &str) -> Option<&VItem> {
        let node = self.0.inner.by_id(id)?;
        node.inner.item().or_else(|| node.inner.first_leaf())
    }

    /// Mutable variant of [`SvgItem::by_id`]. Mutation reaches only the
    /// matched leaf's local (canonical) data; node transforms are
    /// unaffected.
    pub fn by_id_mut(&mut self, id: &str) -> Option<&mut VItem> {
        let node = self.0.inner.by_id_mut(id)?;
        if node.inner.item_mut().is_some() {
            node.inner.item_mut()
        } else {
            node.inner.first_leaf_mut()
        }
    }
}

// MARK: Trait impls
impl Aabb for SvgItem {
    fn aabb(&self) -> Option<[glam::DVec3; 2]> {
        self.0.aabb()
    }
}

impl<G: Into<glam::DAffine3>> ApplyTransform<G> for SvgItem {
    fn apply(&mut self, transform: G) -> &mut Self {
        self.0.apply(transform.into());
        self
    }
}

impl FillColor for SvgItem {
    fn fill_color(&self) -> AlphaColor<Srgb> {
        self.0.fill_color()
    }
    fn set_fill_color(&mut self, color: AlphaColor<Srgb>) -> &mut Self {
        self.0.set_fill_color(color);
        self
    }
    fn set_fill_opacity(&mut self, opacity: f32) -> &mut Self {
        self.0.set_fill_opacity(opacity);
        self
    }
}

impl StrokeColor for SvgItem {
    fn stroke_color(&self) -> AlphaColor<Srgb> {
        self.0.stroke_color()
    }
    fn set_stroke_color(&mut self, color: AlphaColor<Srgb>) -> &mut Self {
        self.0.set_stroke_color(color);
        self
    }
    fn set_stroke_opacity(&mut self, opacity: f32) -> &mut Self {
        self.0.set_stroke_opacity(opacity);
        self
    }
}

impl Opacity for SvgItem {
    fn set_opacity(&mut self, opacity: f32) -> &mut Self {
        self.0.set_opacity(opacity);
        self
    }
}

impl StrokeWidth for SvgItem {
    fn stroke_width(&self) -> f32 {
        self.0.stroke_width()
    }
    fn apply_stroke_func(&mut self, f: impl for<'a> Fn(&'a mut [Width])) -> &mut Self {
        self.0.apply_stroke_func(f);
        self
    }
    fn set_stroke_width(&mut self, width: f32) -> &mut Self {
        self.0.set_stroke_width(width);
        self
    }
    fn stroke_width_unit(&self) -> ranim_core::components::width::StrokeWidthUnit {
        self.0.stroke_width_unit()
    }
    fn set_stroke_width_unit(
        &mut self,
        unit: ranim_core::components::width::StrokeWidthUnit,
    ) -> &mut Self {
        self.0.set_stroke_width_unit(unit);
        self
    }
}

// MARK: Lower
impl Lower for SvgItem {
    fn lower(self, ctx: &mut LowerContext<'_>) {
        self.0.lower(ctx);
    }
}

// MARK: misc
fn parse_paint(paint: &usvg::Paint) -> AlphaColor<Srgb> {
    match paint {
        usvg::Paint::Color(color) => rgb8(color.red, color.green, color.blue),
        _ => css::GREEN,
    }
}

/// Build a group node from a `usvg` group and the absolute transform of
/// its parent group.
///
/// The node's transform is the group's transform **relative** to its
/// parent (`parent_abs^-1 * group_abs`), so path data is never rewritten
/// and re-posing any level of the tree is a local operation.
fn build_group_node(
    group: &usvg::Group,
    parent_abs: usvg::Transform,
) -> Transformed<Node<VItem>, DAffine3> {
    let abs = group.abs_transform();
    let children: Vec<Transformed<Node<VItem>, DAffine3>> = group
        .children()
        .iter()
        .filter_map(|node| match node {
            usvg::Node::Group(child_group) => {
                let built = build_group_node(child_group, abs);
                if built.inner.children.is_empty() && built.inner.id.is_none() {
                    None
                } else {
                    Some(built)
                }
            }
            usvg::Node::Path(path) => build_path_leaf(path, abs),
            // Image and Text nodes are not supported and are skipped.
            usvg::Node::Image(_) | usvg::Node::Text(_) => None,
        })
        .collect();
    let mut node = Node::group(children);
    if !group.id().is_empty() {
        node.id = Some(group.id().to_string());
    }
    Transformed::new(node, widen_to_daffine3(rel_transform(parent_abs, abs)))
}

/// Build a leaf node from a `usvg` path and the absolute transform of its
/// parent group.
///
/// The [`VItem`] is built from the raw path segments exactly like the old
/// flat walker did (same segment mapping, fill/stroke parsing, and empty
/// path skipping) — but the path's placement goes onto the leaf node's
/// transform instead of being baked into the points.
fn build_path_leaf(
    path: &usvg::Path,
    parent_abs: usvg::Transform,
) -> Option<Transformed<Node<VItem>, DAffine3>> {
    let mut builder = PathBuilder::new();
    for segment in path.data().segments() {
        match segment {
            usvg::tiny_skia_path::PathSegment::MoveTo(p) => {
                builder.move_to(dvec3(p.x as f64, p.y as f64, 0.0))
            }
            usvg::tiny_skia_path::PathSegment::LineTo(p) => {
                builder.line_to(dvec3(p.x as f64, p.y as f64, 0.0))
            }
            usvg::tiny_skia_path::PathSegment::QuadTo(p1, p2) => builder.quad_to(
                dvec3(p1.x as f64, p1.y as f64, 0.0),
                dvec3(p2.x as f64, p2.y as f64, 0.0),
            ),
            usvg::tiny_skia_path::PathSegment::CubicTo(p1, p2, p3) => builder.cubic_to(
                dvec3(p1.x as f64, p1.y as f64, 0.0),
                dvec3(p2.x as f64, p2.y as f64, 0.0),
                dvec3(p3.x as f64, p3.y as f64, 0.0),
            ),
            usvg::tiny_skia_path::PathSegment::Close => builder.close_path(),
        };
    }
    if builder.is_empty() {
        warn!("empty path");
        return None;
    }

    let mut vitem = VItem::from_vpoints(builder.vpoints().to_vec());
    let fill_color = if let Some(fill) = path.fill() {
        let fill_rule = match fill.rule() {
            usvg::FillRule::NonZero => FillRule::NonZero,
            usvg::FillRule::EvenOdd => FillRule::EvenOdd,
        };
        vitem.set_fill_rule(fill_rule);
        parse_paint(fill.paint()).with_alpha(fill.opacity().get())
    } else {
        rgba(0.0, 0.0, 0.0, 0.0)
    };
    vitem.set_fill_color(fill_color);
    if let Some(stroke) = path.stroke() {
        let color = parse_paint(stroke.paint()).with_alpha(stroke.opacity().get());
        vitem.set_stroke_color(color);
        vitem.set_stroke_width(stroke.width().get());
    } else {
        vitem.set_stroke_color(fill_color.with_alpha(0.0));
        vitem.set_stroke_width(0.0);
    }

    let mut node = Node::leaf(vitem);
    if !path.id().is_empty() {
        node.id = Some(path.id().to_string());
    }
    Some(Transformed::new(
        node,
        widen_to_daffine3(rel_transform(parent_abs, path.abs_transform())),
    ))
}

/// The transform of a node relative to its parent: `parent_abs^-1 * abs`.
///
/// A singular (non-invertible) parent — e.g. `scale(0)` — has no relative
/// form; we warn and fall back to the identity, leaving the child's data
/// in its raw coordinates.
fn rel_transform(parent_abs: usvg::Transform, abs: usvg::Transform) -> DAffine2 {
    let parent = usvg_transform_to_daffine2(parent_abs);
    if parent.matrix2.determinant() == 0.0 {
        warn!("singular svg transform cannot be inverted, using identity");
        return DAffine2::IDENTITY;
    }
    parent.inverse() * usvg_transform_to_daffine2(abs)
}

/// Convert a `usvg` (tiny-skia) row-major transform into a [`DAffine2`].
fn usvg_transform_to_daffine2(transform: usvg::Transform) -> DAffine2 {
    DAffine2::from_cols_array(&[
        transform.sx as f64,
        transform.ky as f64,
        transform.kx as f64,
        transform.sy as f64,
        transform.tx as f64,
        transform.ty as f64,
    ])
}

/// Widen a 2D affine into a 3D one, embedding the xy plane at z = 0.
fn widen_to_daffine3(affine: DAffine2) -> DAffine3 {
    DAffine3::from_mat3_translation(
        DMat3::from_cols(
            affine.matrix2.x_axis.extend(0.0),
            affine.matrix2.y_axis.extend(0.0),
            DVec3::Z,
        ),
        affine.translation.extend(0.0),
    )
}

/// The first leaf (depth-first) under the first node whose id matches.
/// Construct a `Vec<VItem` from `&str` of a SVG
pub fn vitems_from_svg(svg: &str) -> Vec<VItem> {
    let tree = usvg::Tree::from_str(svg, &usvg::Options::default()).unwrap();
    vitems_from_tree(&tree)
}

/// Construct a `Vec<VItem>` from `&usvg::Tree`
pub fn vitems_from_tree(tree: &usvg::Tree) -> Vec<VItem> {
    Vec::<VItem>::from(SvgItem::from_tree(tree))
}

#[cfg(test)]
mod tests {
    use std::f64::consts::PI;

    use glam::dvec2;
    use ranim_core::traits::ShiftTransform;

    use super::*;

    /// A source SVG with nested transformed groups and ids on groups and
    /// paths. `width`/`height` match the viewBox, so usvg adds no root
    /// scaling and the root group's absolute transform is the identity.
    const NESTED_SVG: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="400" height="400" viewBox="0 0 400 400">
        <g transform="translate(10) scale(2)">
            <g id="inner" transform="rotate(45)">
                <path id="leaf-a" d="M 10 10 L 20 10" fill="#ff0000" stroke="#00ff00" stroke-width="0.5"/>
            </g>
            <path id="leaf-b" d="M 0 0 L 5 0" fill="#0000ff"/>
        </g>
    </svg>"##;

    fn parse(svg: &str) -> usvg::Tree {
        usvg::Tree::from_str(svg, &usvg::Options::default()).unwrap()
    }

    /// `translate(10) scale(2)`: the scale applies to the points first.
    fn outer_rel() -> DAffine2 {
        DAffine2::from_translation(dvec2(10.0, 0.0)) * DAffine2::from_scale(dvec2(2.0, 2.0))
    }

    /// Affine equality with a tolerance suited to the f32 transforms usvg
    /// stores.
    fn assert_affine3_eq(actual: DAffine3, expected: DAffine3) {
        assert!(actual.matrix3.abs_diff_eq(expected.matrix3, 1e-6));
        assert!(actual.translation.abs_diff_eq(expected.translation, 1e-6));
    }

    #[test]
    fn structure_ids_and_relative_transforms_match_the_source() {
        let svg = SvgItem::from_tree(&parse(NESTED_SVG));
        let root = svg.tree();
        let outer = &root.inner.children()[0];
        let inner = &outer.inner.children()[0];
        assert_eq!(inner.inner.id.as_deref(), Some("inner"));
        assert_affine3_eq(outer.transform, widen_to_daffine3(outer_rel()));
        assert_affine3_eq(
            inner.transform,
            widen_to_daffine3(DAffine2::from_angle(PI / 4.0)),
        );
        let leaf = &inner.inner.children()[0];
        assert_eq!(leaf.inner.id.as_deref(), Some("leaf-a"));
        assert_eq!(
            leaf.inner.item().unwrap().vpoints().0[0],
            dvec3(10.0, 10.0, 0.0)
        );
        assert_eq!(
            leaf.inner.item().unwrap().vpoints().0[2],
            dvec3(20.0, 10.0, 0.0)
        );
    }

    #[test]
    fn flattened_world_points_match_hand_composed_affine() {
        let svg = SvgItem::from_tree(&parse(NESTED_SVG));
        let vitems = Vec::<VItem>::from(svg.clone());
        assert_eq!(vitems.len(), 2);
        for (item, id, affine) in [
            (
                &vitems[0],
                "leaf-a",
                outer_rel() * DAffine2::from_angle(PI / 4.0),
            ),
            (&vitems[1], "leaf-b", outer_rel()),
        ] {
            let raw = &svg.by_id(id).unwrap().vpoints().0;
            assert_eq!(item.vpoints().len(), raw.len());
            let affine = widen_to_daffine3(affine);
            for (world, raw) in item.vpoints().iter().zip(raw) {
                assert!(world.abs_diff_eq(affine.transform_point3(*raw), 1e-5));
            }
        }
    }

    #[test]
    fn new_centers_the_aabb_and_flips_after_centering() {
        // The unnormalized world, to derive the old pipeline's center.
        let raw_items = Vec::<VItem>::from(SvgItem::from_tree(&parse(NESTED_SVG)));
        let [min, max] = raw_items.aabb().unwrap();
        let center = (min + max) * 0.5;

        let new_items = Vec::<VItem>::from(SvgItem::new(NESTED_SVG));

        // old: move_to(ZERO) then rotate_on_x(PI) — i.e. flip(p - center).
        let flip = DVec3::new(1.0, -1.0, -1.0);
        for (new, raw) in new_items.iter().zip(raw_items.iter()) {
            for (new_p, raw_p) in new.vpoints().0.iter().zip(raw.vpoints().0.iter()) {
                let expected = (raw_p - center) * flip;
                assert!(
                    new_p.abs_diff_eq(expected, 1e-9),
                    "new {new_p:?} vs expected {expected:?}"
                );
            }
        }

        // The extracted aabb is centered at the origin.
        let [min, max] = new_items.aabb().unwrap();
        assert!(((min + max) * 0.5).abs_diff_eq(DVec3::ZERO, 1e-9));
    }

    #[test]
    fn from_tree_preserves_id_empty_groups_without_polluting_aabb() {
        let svg_src = r##"<svg xmlns="http://www.w3.org/2000/svg" width="400" height="400" viewBox="0 0 400 400">
            <g id="anchor" transform="translate(100, 200)"/>
            <g transform="translate(500, 500)"/>
            <path id="seg" d="M 10 20 L 30 40" fill="#ff0000"/>
        </svg>"##;
        let svg = SvgItem::from_tree(&parse(svg_src));

        // Named empty group is preserved with its relative transform.
        let anchor = svg
            .tree()
            .inner
            .by_id("anchor")
            .expect("id'd empty <g> must be kept");
        assert_affine3_eq(
            anchor.transform,
            widen_to_daffine3(DAffine2::from_translation(dvec2(100.0, 200.0))),
        );
        // Unnamed empty group is pruned; only #anchor and #seg remain under root.
        assert_eq!(svg.tree().inner.children().len(), 2);

        // Parent AABB matches only the path geometry, unaffected by #anchor's translation or origin.
        let [min, max] = svg.aabb().unwrap();
        assert!(min.abs_diff_eq(dvec3(10.0, 20.0, 0.0), 1e-6));
        assert!(max.abs_diff_eq(dvec3(30.0, 40.0, 0.0), 1e-6));

        // An SVG with no geometry returns `None` from `aabb()` and `SvgItem::new` no-ops cleanly.
        let empty_svg = SvgItem::new(
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="100" viewBox="0 0 100 100">
                <g id="only-anchor" transform="translate(10, 20)"/>
            </svg>"##,
        );
        assert_eq!(empty_svg.aabb(), None);
        assert!(empty_svg.tree().inner.by_id("only-anchor").is_some());
    }

    #[test]
    fn by_id_lookups_read_and_write_only_the_named_leaf() {
        let mut svg = SvgItem::from_tree(&parse(NESTED_SVG));
        assert!(svg.by_id("missing").is_none());

        let sibling_before = svg.by_id("leaf-b").unwrap().vpoints().0.clone();
        svg.by_id_mut("leaf-a").unwrap().shift(DVec3::X);
        assert!(
            svg.by_id("leaf-a").unwrap().vpoints().0[0].abs_diff_eq(dvec3(11.0, 10.0, 0.0), 1e-9)
        );
        assert_eq!(
            svg.by_id("leaf-b").unwrap().vpoints().0,
            sibling_before,
            "the sibling leaf must be untouched"
        );

        // A group id resolves to its first leaf.
        assert_eq!(
            svg.by_id("inner").unwrap().vpoints().0[0],
            dvec3(11.0, 10.0, 0.0)
        );
    }

    #[test]
    fn svg_fill_rule_maps_nonzero_and_evenodd() {
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="100" viewBox="0 0 100 100">
            <path id="default" d="M 0 0 L 10 0 L 10 10 Z" fill="#ffffff"/>
            <path id="nonzero" d="M 0 0 L 10 0 L 10 10 Z" fill="#ffffff" fill-rule="nonzero"/>
            <path id="evenodd" d="M 0 0 L 10 0 L 10 10 Z" fill="#ffffff" fill-rule="evenodd"/>
        </svg>"##;
        let item = SvgItem::from_tree(&parse(svg));
        assert_eq!(
            item.by_id("default").unwrap().style.fill_rule,
            FillRule::NonZero
        );
        assert_eq!(
            item.by_id("nonzero").unwrap().style.fill_rule,
            FillRule::NonZero
        );
        assert_eq!(
            item.by_id("evenodd").unwrap().style.fill_rule,
            FillRule::EvenOdd
        );
    }
}

#[cfg(all(test, feature = "typst"))]
mod typst_tests {
    use crate::vitem::typst::typst_svg;

    use super::*;

    #[test]
    fn typst_svg_converts_to_vitems() {
        let svg = typst_svg("R");
        let vitems = vitems_from_svg(&svg);

        assert!(!vitems.is_empty(), "typst output produced no vitems");
        assert!(vitems.iter().all(|item| !item.vpoints().is_empty()));
    }
}
