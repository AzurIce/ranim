//! Collector walking a Typst [`PagedDocument`] into Ranim's neutral vector IR.

use std::{collections::BTreeMap, ops::Range};

use ranim_core::{
    color::{AlphaColor, Srgb, rgba},
    glam::{DAffine2, DVec2, DVec3, Vec3Swizzles},
    utils::bezier::PathBuilder,
};
use typst::{
    World, WorldExt,
    introspection::{Location, Tag},
    layout::{Abs, Frame, FrameItem, GroupItem, Point, Ratio, Transform},
    syntax::Span,
    text::TextItem,
    visualize::{CurveItem, FillRule, Geometry, Paint, Shape},
};
use typst_layout::{Page, PagedDocument};

use crate::{
    CompileOptions, GlyphInfo, TextRunInfo, TypstDocument, TypstFillRule, TypstNode, TypstPage,
    TypstPath, TypstStroke, TypstWarning,
    glyph_cache::{CachedGlyphOutline, GlyphOutlineCache},
};

pub(crate) fn collect(
    world: &dyn World,
    document: &PagedDocument,
    options: CompileOptions,
    glyph_cache: &GlyphOutlineCache,
    warnings: &mut Vec<TypstWarning>,
) -> TypstDocument {
    let pages = document
        .pages()
        .iter()
        .map(|page| PageCollector::new(world, options, glyph_cache, warnings).collect_page(page))
        .collect();
    TypstDocument { pages }
}

struct PageCollector<'a> {
    world: &'a dyn World,
    options: CompileOptions,
    glyph_cache: &'a GlyphOutlineCache,
    paths: Vec<TypstPath>,
    groups: BTreeMap<String, Vec<usize>>,
    glyphs: Vec<GlyphInfo>,
    text_runs: Vec<TextRunInfo>,
    active_group_labels: Vec<String>,
    active_tag_labels: Vec<(Location, String)>,
    last_span: (Span, Option<Range<usize>>),
    warnings: &'a mut Vec<TypstWarning>,
}

impl<'a> PageCollector<'a> {
    fn new(
        world: &'a dyn World,
        options: CompileOptions,
        glyph_cache: &'a GlyphOutlineCache,
        warnings: &'a mut Vec<TypstWarning>,
    ) -> Self {
        Self {
            world,
            options,
            glyph_cache,
            paths: Vec::new(),
            groups: BTreeMap::new(),
            glyphs: Vec::new(),
            text_runs: Vec::new(),
            active_group_labels: Vec::new(),
            active_tag_labels: Vec::new(),
            last_span: (Span::detached(), None),
            warnings,
        }
    }

    fn collect_page(mut self, page: &Page) -> TypstPage {
        let mut root_nodes = Vec::new();
        if self.options.include_page_fill
            && let Some(fill) = page.fill_or_white()
        {
            let shape = Geometry::Rect(page.frame.size() + page.bleed.sum_by_axis()).filled(fill);
            let transform = Transform::translate(-page.bleed.left, -page.bleed.top);
            self.collect_shape(transform, &shape, Span::detached(), &mut root_nodes);
        }
        self.collect_frame(Transform::identity(), &page.frame, &mut root_nodes);

        if self.options.y_up {
            for path in &mut self.paths {
                for point in &mut path.points {
                    point.y = -point.y;
                }
            }
            for run in &mut self.text_runs {
                run.baseline_origin.y = -run.baseline_origin.y;
                run.baseline_end.y = -run.baseline_end.y;
            }
        }

        let origin_offset = if self.options.center_content {
            center_paths_and_runs(&mut self.paths, &mut self.text_runs)
        } else {
            DVec2::ZERO
        };

        TypstPage {
            size: DVec2::new(page.frame.width().to_pt(), page.frame.height().to_pt()),
            origin_offset,
            paths: self.paths,
            groups: self.groups,
            glyphs: self.glyphs,
            text_runs: self.text_runs,
            nodes: root_nodes,
        }
    }

    fn collect_frame(
        &mut self,
        transform: Transform,
        frame: &Frame,
        nodes_out: &mut Vec<TypstNode>,
    ) {
        for (pos, item) in frame.items() {
            let local_translate = Transform::translate(pos.x, pos.y);
            let item_transform = transform.pre_concat(local_translate);
            match item {
                FrameItem::Group(group) => {
                    self.collect_group(local_translate, item_transform, group, nodes_out);
                }
                FrameItem::Text(text) => self.collect_text(item_transform, text, nodes_out),
                FrameItem::Shape(shape, span) => {
                    self.collect_shape(item_transform, shape, *span, nodes_out);
                }
                FrameItem::Image(_, _, _) => self.warn(TypstWarning::ImageUnsupported),
                FrameItem::Tag(tag) => self.handle_tag(tag),
                FrameItem::Link(_, _) => {}
            }
        }
    }

    fn handle_tag(&mut self, tag: &Tag) {
        match tag {
            Tag::Start(elem, _) => {
                if let Some(label) = elem.label() {
                    self.active_tag_labels
                        .push((tag.location(), label.resolve().to_string()));
                }
            }
            Tag::End(loc, _, _) => {
                if let Some(pos) = self
                    .active_tag_labels
                    .iter()
                    .rposition(|(active_loc, _)| *active_loc == *loc)
                {
                    self.active_tag_labels.remove(pos);
                }
            }
        }
    }

    fn collect_group(
        &mut self,
        local_translate: Transform,
        transform: Transform,
        group: &GroupItem,
        nodes_out: &mut Vec<TypstNode>,
    ) {
        let local_transform = transform_to_affine2(local_translate.pre_concat(group.transform));
        let world_transform = transform.pre_concat(group.transform);
        if group.clip.is_some() {
            self.warn(TypstWarning::ClipPathUnsupported);
        }
        let label_name = group.label.map(|label| label.resolve().to_string());
        if let Some(label) = &label_name {
            self.active_group_labels.push(label.clone());
        }

        let mut children = Vec::new();
        self.collect_frame(world_transform, &group.frame, &mut children);

        if label_name.is_some() {
            self.active_group_labels.pop();
        }
        if !children.is_empty() || label_name.is_some() {
            nodes_out.push(TypstNode::Group {
                label: label_name,
                transform: local_transform,
                children,
            });
        }
    }

    fn collect_text(
        &mut self,
        transform: Transform,
        text: &TextItem,
        nodes_out: &mut Vec<TypstNode>,
    ) {
        let run_index = self.text_runs.len();
        let glyph_start = self.glyphs.len();
        let path_start = self.paths.len();

        let run_affine = transform_to_affine2(transform);
        let baseline_origin = run_affine.transform_point2(DVec2::ZERO);
        let baseline_end =
            run_affine.transform_point2(DVec2::new(text.width().to_pt(), -text.height().to_pt()));

        let size_pt = text.size.to_pt();
        let metrics = text.font.metrics();
        let ascender_pt = metrics.ascender.at(text.size).to_pt();
        let descender_pt = metrics.descender.at(text.size).to_pt();
        let cap_height_pt = metrics.cap_height.at(text.size).to_pt();
        let x_height_pt = metrics.x_height.at(text.size).to_pt();

        let glyph_ids: Vec<u16> = text.glyphs.iter().map(|g| g.id).collect();
        let cached_outlines = self.glyph_cache.resolve_run(&text.font, &glyph_ids);

        // Flip font Y-up coordinates into Typst's Y-down frame space.
        let text_transform = transform.pre_concat(Transform::scale(Ratio::one(), -Ratio::one()));
        let text_affine = transform_to_affine2(text_transform);
        let stroke_scale = transform_scale(text_transform);

        // Lazily resolve paint/stroke once per text run when at least one glyph outlines.
        let mut resolved_style: Option<(AlphaColor<Srgb>, Option<TypstStroke>)> = None;

        let mut x = Abs::zero();
        let mut y = Abs::zero();

        for (glyph, cached) in text.glyphs.iter().zip(cached_outlines) {
            let x_offset = x + glyph.x_offset.at(text.size);
            let y_offset = y + glyph.y_offset.at(text.size);
            let text_range = glyph.range();
            let source_range = self.resolve_glyph_span(glyph.span, text_range.len());

            let item_index = match cached {
                CachedGlyphOutline::ColorGlyph => {
                    self.warn(TypstWarning::ColorGlyphUnsupported);
                    None
                }
                CachedGlyphOutline::Empty => None,
                CachedGlyphOutline::Outline(norm_points) => {
                    let (fill, stroke) = *resolved_style.get_or_insert_with(|| {
                        let fill = self.paint(&text.fill);
                        let stroke = text.stroke.as_ref().map(|stroke| TypstStroke {
                            color: self.paint(&stroke.paint),
                            width: (stroke.thickness.to_pt() * stroke_scale) as f32,
                        });
                        (fill, stroke)
                    });

                    // Combine text frame transform, glyph offset, and em->pt scale into one 2D affine.
                    let glyph_affine = text_affine
                        * DAffine2::from_translation(DVec2::new(
                            x_offset.to_pt(),
                            y_offset.to_pt(),
                        ))
                        * DAffine2::from_scale(DVec2::splat(size_pt));

                    let mut points = Vec::with_capacity(norm_points.len());
                    for p in norm_points.iter() {
                        points.push(glyph_affine.transform_point2(p.xy()).extend(0.0));
                    }

                    let path_index = self.push_path(TypstPath {
                        points,
                        fill: Some(fill),
                        fill_rule: TypstFillRule::NonZero,
                        stroke,
                        source_range: source_range.clone(),
                    });
                    nodes_out.push(TypstNode::Path { path_index });
                    Some(path_index)
                }
            };

            self.glyphs.push(GlyphInfo {
                item_index,
                run_index,
                text: text
                    .text
                    .get(text_range.clone())
                    .unwrap_or_default()
                    .to_owned(),
                text_range,
                source_range,
            });

            x += glyph.x_advance.at(text.size);
            y += glyph.y_advance.at(text.size);
        }

        let glyph_end = self.glyphs.len();
        let path_end = self.paths.len();
        self.text_runs.push(TextRunInfo {
            text: text.text.to_string(),
            size_pt,
            baseline_origin,
            baseline_end,
            ascender_pt,
            descender_pt,
            cap_height_pt,
            x_height_pt,
            glyph_range: glyph_start..glyph_end,
            path_range: path_start..path_end,
        });
    }

    fn collect_shape(
        &mut self,
        transform: Transform,
        shape: &Shape,
        span: Span,
        nodes_out: &mut Vec<TypstNode>,
    ) {
        let mut path = PathBuilder::new();
        match &shape.geometry {
            Geometry::Line(end) => {
                path.move_to(DVec3::ZERO).line_to(point(*end));
            }
            Geometry::Rect(size) => {
                path.move_to(DVec3::ZERO)
                    .line_to(DVec3::new(0.0, size.y.to_pt(), 0.0))
                    .line_to(DVec3::new(size.x.to_pt(), size.y.to_pt(), 0.0))
                    .line_to(DVec3::new(size.x.to_pt(), 0.0, 0.0))
                    .close_path();
            }
            Geometry::Curve(curve) => {
                for item in &curve.0 {
                    match *item {
                        CurveItem::Move(pos) => {
                            path.move_to(point(pos));
                        }
                        CurveItem::Line(pos) => {
                            path.line_to(point(pos));
                        }
                        CurveItem::Cubic(a, b, end) => {
                            path.cubic_to(point(a), point(b), point(end));
                        }
                        CurveItem::Close => {
                            path.close_path();
                        }
                    }
                }
            }
        }
        if path.is_empty() {
            return;
        }

        let fill_rule = match shape.fill_rule {
            FillRule::NonZero => TypstFillRule::NonZero,
            FillRule::EvenOdd => {
                self.warn(TypstWarning::EvenOddFillUnsupported);
                TypstFillRule::EvenOdd
            }
        };
        let fill = shape.fill.as_ref().map(|paint| self.paint(paint));
        let stroke = shape.stroke.as_ref().map(|stroke| TypstStroke {
            color: self.paint(&stroke.paint),
            width: (stroke.thickness.to_pt() * transform_scale(transform)) as f32,
        });
        let points = transform_points(path.vpoints(), transform);
        let source_range = self.resolve_span(span);
        let path_index = self.push_path(TypstPath {
            points,
            fill,
            fill_rule,
            stroke,
            source_range,
        });
        nodes_out.push(TypstNode::Path { path_index });
    }

    fn resolve_span(&mut self, span: Span) -> Option<Range<usize>> {
        if span.is_detached() {
            return None;
        }
        if self.last_span.0 == span {
            return self.last_span.1.clone();
        }
        let range = self.world.range(span);
        self.last_span = (span, range.clone());
        range
    }

    fn resolve_glyph_span(&mut self, span: (Span, u16), byte_len: usize) -> Option<Range<usize>> {
        let base = self.resolve_span(span.0)?;
        let start = (base.start + usize::from(span.1)).min(base.end);
        let end = (start + byte_len).min(base.end);
        Some(start..end)
    }

    fn paint(&mut self, paint: &Paint) -> AlphaColor<Srgb> {
        match paint {
            Paint::Solid(color) => {
                let (r, g, b, a) = color.to_rgb().into_components();
                rgba(r, g, b, a)
            }
            Paint::Gradient(_) => {
                self.warn(TypstWarning::GradientUnsupported);
                opaque_white()
            }
            Paint::Tiling(_) => {
                self.warn(TypstWarning::TilingUnsupported);
                opaque_white()
            }
        }
    }

    fn push_path(&mut self, path: TypstPath) -> usize {
        let index = self.paths.len();
        self.paths.push(path);
        for label in &self.active_group_labels {
            let indices = self.groups.entry(label.clone()).or_default();
            if indices.last() != Some(&index) {
                indices.push(index);
            }
        }
        for (_, label) in &self.active_tag_labels {
            let indices = self.groups.entry(label.clone()).or_default();
            if indices.last() != Some(&index) {
                indices.push(index);
            }
        }
        index
    }

    fn warn(&mut self, warning: TypstWarning) {
        if !self.warnings.contains(&warning) {
            self.warnings.push(warning);
        }
    }
}

#[inline]
fn point(point: Point) -> DVec3 {
    DVec3::new(point.x.to_pt(), point.y.to_pt(), 0.0)
}

#[inline]
fn transform_to_affine2(transform: Transform) -> DAffine2 {
    DAffine2::from_cols_array(&[
        transform.sx.get(),
        transform.ky.get(),
        transform.kx.get(),
        transform.sy.get(),
        transform.tx.to_pt(),
        transform.ty.to_pt(),
    ])
}

fn transform_points(points: &[DVec3], transform: Transform) -> Vec<DVec3> {
    let affine = transform_to_affine2(transform);
    let mut out = Vec::with_capacity(points.len());
    for point in points {
        out.push(affine.transform_point2(point.xy()).extend(point.z));
    }
    out
}

fn transform_scale(transform: Transform) -> f64 {
    let x = transform.sx.get().hypot(transform.ky.get());
    let y = transform.kx.get().hypot(transform.sy.get());
    ((x * x + y * y) / 2.0).sqrt()
}

/// Exact quadratic Bézier AABB matching `VPointVec::aabb`, without allocating.
fn quad_bezier_aabb_2d(p0: DVec3, p1: DVec3, p2: DVec3) -> (DVec2, DVec2) {
    let mut min = DVec2::new(p0.x.min(p2.x), p0.y.min(p2.y));
    let mut max = DVec2::new(p0.x.max(p2.x), p0.y.max(p2.y));

    let denom_x = p0.x - 2.0 * p1.x + p2.x;
    if denom_x.abs() > f64::EPSILON {
        let t = (p0.x - p1.x) / denom_x;
        if (0.0..=1.0).contains(&t) {
            let mt = 1.0 - t;
            let val = mt * mt * p0.x + 2.0 * t * mt * p1.x + t * t * p2.x;
            min.x = min.x.min(val);
            max.x = max.x.max(val);
        }
    }

    let denom_y = p0.y - 2.0 * p1.y + p2.y;
    if denom_y.abs() > f64::EPSILON {
        let t = (p0.y - p1.y) / denom_y;
        if (0.0..=1.0).contains(&t) {
            let mt = 1.0 - t;
            let val = mt * mt * p0.y + 2.0 * t * mt * p1.y + t * t * p2.y;
            min.y = min.y.min(val);
            max.y = max.y.max(val);
        }
    }

    (min, max)
}

fn center_paths_and_runs(paths: &mut [TypstPath], runs: &mut [TextRunInfo]) -> DVec2 {
    let mut min = DVec2::splat(f64::INFINITY);
    let mut max = DVec2::splat(f64::NEG_INFINITY);

    for path in paths.iter() {
        if path.points.len() >= 3 {
            for seg in path.points.windows(3).step_by(2) {
                let (seg_min, seg_max) = quad_bezier_aabb_2d(seg[0], seg[1], seg[2]);
                min = min.min(seg_min);
                max = max.max(seg_max);
            }
        } else {
            for point in &path.points {
                let p = point.xy();
                min = min.min(p);
                max = max.max(p);
            }
        }
    }

    if !min.is_finite() || !max.is_finite() {
        return DVec2::ZERO;
    }

    let offset = -((min + max) * 0.5);
    for point in paths.iter_mut().flat_map(|path| &mut path.points) {
        point.x += offset.x;
        point.y += offset.y;
    }
    for run in runs.iter_mut() {
        run.baseline_origin += offset;
        run.baseline_end += offset;
    }
    offset
}

#[inline]
fn opaque_white() -> AlphaColor<Srgb> {
    rgba(1.0, 1.0, 1.0, 1.0)
}
