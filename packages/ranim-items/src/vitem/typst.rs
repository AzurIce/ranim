//! Rich typography, math formulas, and code blocks ([`TypstItem`]).
//!
//! Compiles Typst markup directly in memory via `ranim-typst` into vector paths
//! with physical `pt` scaling, true typographic baselines, native fill/stroke
//! colors and [`FillRule`]s, and `<label>`-first alignment for `Morph`.

use std::{collections::BTreeMap, ops::Range};

use ranim_core::{
    anchor::{Aabb, Locate},
    color::{self, palette::css},
    components::{
        VecResizeTrait,
        width::{StrokeWidthUnit, Width},
    },
    glam::{DAffine3, DVec2, DVec3},
    lower::{Lower, LowerContext},
    traits::{
        Alignable, ApplyTransform, Empty, FillColor, Interpolatable, Opacity, Partial, PointsFunc,
        StrokeColor, StrokeWidth, With,
    },
    utils::resize_preserving_order_with_repeated_indices,
};
use ranim_typst::{CompileOptions, TextRunInfo, TypstError, TypstFillRule, TypstPage, TypstPath};

use crate::vitem::{FillRule, VItem, VStyle, geometry::anchor::Origin};

/// Default Typst body text size in points (`11pt`).
const DEFAULT_TYPST_TEXT_PT: f64 = 11.0;

/// Default conversion factor from Typst points (`pt`) to Ranim world units.
///
/// Maps Typst's default `11pt` body size to `0.5` world units (`0.5 / 11.0`),
/// keeping physical `pt` sizing consistent across independent [`TypstItem`]s.
pub const DEFAULT_PT_TO_WORLD: f64 = 0.5 / DEFAULT_TYPST_TEXT_PT;

/// Escapes a Rust string for safe inclusion inside a Typst string literal (`"..."`).
pub(crate) fn escape_typst_string(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            _ => out.push(ch),
        }
    }
    out
}

/// Converts a single neutral [`TypstPath`] into a [`VItem`].
pub fn path_to_vitem(path: &TypstPath) -> VItem {
    let mut vitem = VItem::from_vpoints(path.points.clone());
    let fill_rule = match path.fill_rule {
        TypstFillRule::NonZero => FillRule::NonZero,
        TypstFillRule::EvenOdd => FillRule::EvenOdd,
    };
    vitem.set_fill_rule(fill_rule);
    let fill_color = path.fill.unwrap_or_else(|| color::rgba(0.0, 0.0, 0.0, 0.0));
    vitem.set_fill_color(fill_color);
    if let Some(stroke) = path.stroke {
        vitem.set_stroke_color(stroke.color);
        vitem.set_stroke_width(stroke.width);
    } else {
        vitem.set_stroke_color(fill_color.with_alpha(0.0));
        vitem.set_stroke_width(0.0);
    }
    vitem
}

/// Converts all paths on a compiled [`TypstPage`] into [`VItem`]s.
pub fn page_to_vitems(page: &TypstPage) -> Vec<VItem> {
    page.paths.iter().map(path_to_vitem).collect()
}

/// Compiles Typst source directly in memory via `ranim-typst` into [`VItem`]s.
pub fn compile_vitems(source: &str) -> Result<Vec<VItem>, TypstError> {
    compile_vitems_with_options(source, CompileOptions::default())
}

/// Compiles Typst source directly in memory with explicit [`CompileOptions`] into [`VItem`]s.
pub fn compile_vitems_with_options(
    source: &str,
    options: CompileOptions,
) -> Result<Vec<VItem>, TypstError> {
    let output = ranim_typst::compile_with_options(source, options)?;
    Ok(output
        .document
        .pages
        .iter()
        .flat_map(|page| page.paths.iter().map(path_to_vitem))
        .collect())
}

/// A first-class rich Typst document, math formula, or styled markup item.
///
/// Backed directly by `ranim-typst` in-memory vector collection:
/// - Uses a fixed physical `pt` scale ([`DEFAULT_PT_TO_WORLD`], adjustable via
///   [`Self::with_pt_scale`] / [`Self::with_em_size`]) so items authored at the
///   same point size have identical visual height and proportional scaling.
/// - Anchors its local origin ([`Origin`]) to the left start of the first text
///   run's real typographic baseline (or the page bottom-left when a page has
///   no text).
/// - Preserves native Typst multi-color fills, strokes, [`FillRule`], and
///   `<label>` groups for targeted styling and label-priority `Morph` alignment.
#[derive(Clone, Debug)]
pub struct TypstItem {
    vitems: Vec<VItem>,
    keys: Vec<String>,
    labels: BTreeMap<String, Vec<usize>>,
    text_runs: Vec<TextRunInfo>,
    page_size_pt: DVec2,
    pt_scale: f64,
    origin: DVec3,
}

impl TypstItem {
    /// Compiles rich Typst markup into a [`TypstItem`].
    ///
    /// Panics if Typst fails to compile the source; see [`Self::try_new`] for a
    /// fallible constructor.
    pub fn new(src: &str) -> Self {
        Self::try_new(src).expect("failed to compile typst source")
    }

    /// Compiles rich Typst markup into a [`TypstItem`], returning an error if
    /// compilation fails.
    pub fn try_new(src: &str) -> Result<Self, TypstError> {
        let full_src = format!(
            "#set page(width: auto, height: auto, margin: 0pt)\n#set text(fill: white)\n{src}"
        );
        let output = ranim_typst::compile_with_options(
            &full_src,
            CompileOptions {
                include_page_fill: false,
                center_content: false,
                y_up: true,
            },
        )?;

        let pt_scale = DEFAULT_PT_TO_WORLD;
        let mut vitems = Vec::new();
        let mut keys = Vec::new();
        let mut labels: BTreeMap<String, Vec<usize>> = BTreeMap::new();
        let mut text_runs = Vec::new();

        let Some(first_page) = output.document.pages.first() else {
            return Ok(Self::empty());
        };

        let origin_pt = first_page
            .text_runs
            .first()
            .map(|r| r.baseline_origin)
            .unwrap_or_else(|| DVec2::new(0.0, -first_page.size.y));

        let mut max_width_pt = 0.0_f64;
        let mut total_height_pt = 0.0_f64;

        for page in &output.document.pages {
            let shift_pt = DVec2::new(-origin_pt.x, -origin_pt.y - total_height_pt);
            let path_base = vitems.len();
            let glyph_base = keys.len();

            let mut page_keys = vec![String::from("\0shape"); page.paths.len()];
            for glyph in &page.glyphs {
                if let Some(index) = glyph.item_index
                    && index < page_keys.len()
                {
                    page_keys[index] = glyph.text.clone();
                }
            }
            keys.extend(page_keys);

            for path in &page.paths {
                let mut vitem = path_to_vitem(path);
                vitem.apply_point_func(|p| {
                    p.x = (p.x + shift_pt.x) * pt_scale;
                    p.y = (p.y + shift_pt.y) * pt_scale;
                    p.z *= pt_scale;
                });
                if path.stroke.is_some() {
                    vitem.apply_stroke_func(|widths| {
                        for w in widths {
                            w.0 *= pt_scale as f32;
                        }
                    });
                }
                vitems.push(vitem);
            }

            for (label, indices) in &page.groups {
                let entry = labels.entry(label.clone()).or_default();
                for &idx in indices {
                    let mapped = path_base + idx;
                    if entry.last() != Some(&mapped) {
                        entry.push(mapped);
                    }
                }
            }

            for run in &page.text_runs {
                let mut shifted = run.clone();
                shifted.baseline_origin += shift_pt;
                shifted.baseline_end += shift_pt;
                shifted.path_range =
                    (run.path_range.start + path_base)..(run.path_range.end + path_base);
                shifted.glyph_range =
                    (run.glyph_range.start + glyph_base)..(run.glyph_range.end + glyph_base);
                text_runs.push(shifted);
            }

            max_width_pt = max_width_pt.max(page.size.x);
            total_height_pt += page.size.y;
        }

        Ok(Self {
            vitems,
            keys,
            labels,
            text_runs,
            page_size_pt: DVec2::new(max_width_pt, total_height_pt),
            pt_scale,
            origin: DVec3::ZERO,
        })
    }

    /// Compiles an inline Typst math expression (`$expr$`).
    pub fn math(expr: &str) -> Self {
        Self::try_math(expr).expect("failed to compile typst math expression")
    }

    /// Fallible variant of [`Self::math`].
    pub fn try_math(expr: &str) -> Result<Self, TypstError> {
        let trimmed = expr.trim();
        Self::try_new(&format!("${trimmed}$"))
    }

    /// Compiles a display-style Typst math expression (`$ expr $`).
    pub fn math_display(expr: &str) -> Self {
        Self::try_math_display(expr).expect("failed to compile typst display math expression")
    }

    /// Fallible variant of [`Self::math_display`].
    pub fn try_math_display(expr: &str) -> Result<Self, TypstError> {
        let trimmed = expr.trim();
        Self::try_new(&format!("$ {trimmed} $"))
    }

    /// Compiles a syntax-highlighted code block.
    pub fn code(src: &str, lang: Option<&str>) -> Self {
        Self::try_code(src, lang).expect("failed to compile typst code block")
    }

    /// Fallible variant of [`Self::code`].
    pub fn try_code(src: &str, lang: Option<&str>) -> Result<Self, TypstError> {
        let escaped = escape_typst_string(src);
        let typst_src = match lang.filter(|l| !l.is_empty()) {
            Some(lang) => format!(
                "#raw(block: true, lang: \"{}\", \"{}\")",
                escape_typst_string(lang),
                escaped
            ),
            None => format!("#raw(block: true, \"{escaped}\")"),
        };
        Self::try_new(&typst_src)
    }

    /// Compiles inline monospace code.
    pub fn inline_code(src: &str) -> Self {
        Self::try_inline_code(src).expect("failed to compile typst inline code")
    }

    /// Fallible variant of [`Self::inline_code`].
    pub fn try_inline_code(src: &str) -> Result<Self, TypstError> {
        let escaped = escape_typst_string(src);
        Self::try_new(&format!("#raw(\"{escaped}\")"))
    }

    /// Sets the physical scale factor (`world units / pt`), scaling uniformly
    /// around the baseline origin without recompiling.
    pub fn set_pt_scale(&mut self, units_per_pt: f64) -> &mut Self {
        assert!(
            units_per_pt.is_finite() && units_per_pt > 0.0,
            "pt_scale must be finite and positive, got {units_per_pt}"
        );
        let ratio = units_per_pt / self.pt_scale;
        let origin = self.origin;
        for vitem in &mut self.vitems {
            vitem.apply_point_func(|p| {
                *p = origin + (*p - origin) * ratio;
            });
            if vitem.stroke_width_unit() == StrokeWidthUnit::World {
                vitem.apply_stroke_func(|widths| {
                    for w in widths {
                        w.0 *= ratio as f32;
                    }
                });
            }
        }
        self.pt_scale = units_per_pt;
        self
    }

    /// Builder variant of [`Self::set_pt_scale`].
    #[must_use]
    pub fn with_pt_scale(mut self, units_per_pt: f64) -> Self {
        self.set_pt_scale(units_per_pt);
        self
    }

    /// Scales the item around its baseline origin so the first text run's `1em`
    /// (or `11pt` when no text run is present) equals `em_size` world units.
    pub fn set_em_size(&mut self, em_size: f64) -> &mut Self {
        assert!(
            em_size.is_finite() && em_size > 0.0,
            "em_size must be finite and positive, got {em_size}"
        );
        let base_pt = self
            .text_runs
            .first()
            .map(|r| r.size_pt)
            .filter(|s| s.is_finite() && *s > 0.0)
            .unwrap_or(DEFAULT_TYPST_TEXT_PT);
        self.set_pt_scale(em_size / base_pt)
    }

    /// Builder variant of [`Self::set_em_size`].
    #[must_use]
    pub fn with_em_size(mut self, em_size: f64) -> Self {
        self.set_em_size(em_size);
        self
    }

    /// Returns the world-units-per-point conversion factor currently applied.
    pub fn pt_scale(&self) -> f64 {
        self.pt_scale
    }

    /// Returns the compiled page size in local world units (`page_size_pt * pt_scale`).
    pub fn page_size(&self) -> DVec2 {
        self.page_size_pt * self.pt_scale
    }

    /// Returns metadata for all compiled text runs (font metrics in `pt`,
    /// baselines relative to the item's initial local origin in `pt`).
    pub fn text_runs(&self) -> &[TextRunInfo] {
        &self.text_runs
    }

    /// Borrows the vector outlines of this item in paint order.
    pub fn vitems(&self) -> &[VItem] {
        &self.vitems
    }

    /// Mutably borrows the vector outlines of this item in paint order.
    pub fn vitems_mut(&mut self) -> &mut [VItem] {
        &mut self.vitems
    }

    /// Returns all captured Typst `<label>` groups mapped to indices in [`Self::vitems`].
    pub fn labels(&self) -> &BTreeMap<String, Vec<usize>> {
        &self.labels
    }

    /// Returns the indices in [`Self::vitems`] belonging to `<label>`, if present.
    pub fn label_indices(&self, label: &str) -> Option<&[usize]> {
        self.labels.get(label).map(Vec::as_slice)
    }

    /// Clones the [`VItem`]s belonging to `<label>`, or returns an empty `Vec`
    /// if the label does not exist.
    pub fn label_vitems(&self, label: &str) -> Vec<VItem> {
        self.labels
            .get(label)
            .map(|indices| {
                indices
                    .iter()
                    .filter_map(|&idx| self.vitems.get(idx).cloned())
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Applies `f` to every [`VItem`] belonging to `<label>`.
    pub fn with_label_mut(&mut self, label: &str, mut f: impl FnMut(&mut VItem)) -> &mut Self {
        if let Some(indices) = self.labels.get(label).cloned() {
            for idx in indices {
                if let Some(vitem) = self.vitems.get_mut(idx) {
                    f(vitem);
                }
            }
        }
        self
    }
}

impl Locate<TypstItem> for Origin {
    fn locate(&self, target: &TypstItem) -> Option<DVec3> {
        Some(target.origin)
    }
}

impl Alignable for TypstItem {
    fn is_aligned(&self, other: &Self) -> bool {
        self.vitems.len() == other.vitems.len()
            && self
                .vitems
                .iter()
                .zip(&other.vitems)
                .all(|(a, b)| a.is_aligned(b))
    }

    fn align_with(&mut self, other: &mut Self) {
        let mut left_used = vec![false; self.vitems.len()];
        let mut right_used = vec![false; other.vitems.len()];

        let mut left_out = Vec::new();
        let mut right_out = Vec::new();
        let mut keys_out = Vec::new();
        let mut labels_out: BTreeMap<String, Vec<usize>> = BTreeMap::new();

        // 1. Pair shared `<label>` groups first (smallest groups first so inner
        //    labels claim their paths before enclosing outer labels).
        let mut shared_labels: Vec<(usize, usize, String)> = self
            .labels
            .iter()
            .filter_map(|(name, l_idxs)| {
                let r_idxs = other.labels.get(name)?;
                if l_idxs.is_empty() || r_idxs.is_empty() {
                    return None;
                }
                let first = l_idxs[0];
                Some((l_idxs.len() + r_idxs.len(), first, name.clone()))
            })
            .collect();
        shared_labels.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.cmp(&b.1)).then(a.2.cmp(&b.2)));

        for (_, _, label) in shared_labels {
            let l_idxs: Vec<usize> = self.labels[&label]
                .iter()
                .copied()
                .filter(|&i| i < self.vitems.len() && !left_used[i])
                .collect();
            let r_idxs: Vec<usize> = other.labels[&label]
                .iter()
                .copied()
                .filter(|&i| i < other.vitems.len() && !right_used[i])
                .collect();
            if l_idxs.is_empty() || r_idxs.is_empty() {
                continue;
            }

            for &i in &l_idxs {
                left_used[i] = true;
            }
            for &i in &r_idxs {
                right_used[i] = true;
            }

            let l_slice: Vec<VItem> = l_idxs.iter().map(|&i| self.vitems[i].clone()).collect();
            let l_keys: Vec<String> = l_idxs.iter().map(|&i| self.keys[i].clone()).collect();
            let r_slice: Vec<VItem> = r_idxs.iter().map(|&i| other.vitems[i].clone()).collect();
            let r_keys: Vec<String> = r_idxs.iter().map(|&i| other.keys[i].clone()).collect();

            let out_start = left_out.len();
            let (l_aligned, r_aligned, k_aligned) =
                align_keyed_vitems(&l_slice, &l_keys, &r_slice, &r_keys);
            let out_end = out_start + l_aligned.len();

            left_out.extend(l_aligned);
            right_out.extend(r_aligned);
            keys_out.extend(k_aligned);
            labels_out.insert(label, (out_start..out_end).collect());
        }

        // 2. Align all remaining unmatched paths by glyph-cluster LCS.
        let l_rem_vitems: Vec<VItem> = self
            .vitems
            .iter()
            .enumerate()
            .filter(|&(i, _)| !left_used[i])
            .map(|(_, v)| v.clone())
            .collect();
        let l_rem_keys: Vec<String> = self
            .keys
            .iter()
            .enumerate()
            .filter(|&(i, _)| !left_used[i])
            .map(|(_, k)| k.clone())
            .collect();
        let r_rem_vitems: Vec<VItem> = other
            .vitems
            .iter()
            .enumerate()
            .filter(|&(i, _)| !right_used[i])
            .map(|(_, v)| v.clone())
            .collect();
        let r_rem_keys: Vec<String> = other
            .keys
            .iter()
            .enumerate()
            .filter(|&(i, _)| !right_used[i])
            .map(|(_, k)| k.clone())
            .collect();

        if !l_rem_vitems.is_empty() || !r_rem_vitems.is_empty() {
            let (l_aligned, r_aligned, k_aligned) =
                align_keyed_vitems(&l_rem_vitems, &l_rem_keys, &r_rem_vitems, &r_rem_keys);
            left_out.extend(l_aligned);
            right_out.extend(r_aligned);
            keys_out.extend(k_aligned);
        }

        self.keys = keys_out.clone();
        other.keys = keys_out;
        self.vitems = left_out;
        other.vitems = right_out;
        self.labels = labels_out.clone();
        other.labels = labels_out;
    }
}

/// Aligns two keyed [`VItem`] sequences via glyph-cluster LCS with degenerate
/// subpath protection. Shared between [`TypstItem`] and [`super::text::TextItem`].
pub(crate) fn align_keyed_vitems(
    left_vitems: &[VItem],
    left_keys: &[String],
    right_vitems: &[VItem],
    right_keys: &[String],
) -> (Vec<VItem>, Vec<VItem>, Vec<String>) {
    let matches = lcs_matches(left_keys, right_keys);
    let mut left_out = Vec::new();
    let mut right_out = Vec::new();
    let mut keys_out = Vec::new();
    let mut left_start = 0;
    let mut right_start = 0;

    for (block, (left_match, right_match)) in matches.into_iter().enumerate() {
        align_block(
            &left_vitems[left_start..left_match],
            &right_vitems[right_start..right_match],
            block,
            &mut left_out,
            &mut right_out,
            &mut keys_out,
        );
        let mut left = left_vitems[left_match].clone();
        let mut right = right_vitems[right_match].clone();
        align_vitems(&mut left, &mut right);
        left_out.push(left);
        right_out.push(right);
        keys_out.push(left_keys[left_match].clone());
        left_start = left_match + 1;
        right_start = right_match + 1;
    }

    align_block(
        &left_vitems[left_start..],
        &right_vitems[right_start..],
        keys_out.len(),
        &mut left_out,
        &mut right_out,
        &mut keys_out,
    );

    (left_out, right_out, keys_out)
}

fn align_block(
    left: &[VItem],
    right: &[VItem],
    block: usize,
    left_out: &mut Vec<VItem>,
    right_out: &mut Vec<VItem>,
    keys_out: &mut Vec<String>,
) {
    let mut left = left.to_vec();
    let mut right = right.to_vec();
    if left.is_empty() {
        left.extend(right.iter().cloned().map(|item| {
            item.with(|item| {
                item.shrink();
                item.set_opacity(0.0);
            })
        }));
    }
    if right.is_empty() {
        right.extend(left.iter().cloned().map(|item| {
            item.with(|item| {
                item.shrink();
                item.set_opacity(0.0);
            })
        }));
    }
    if left.is_empty() {
        return;
    }
    let len = left.len().max(right.len());
    resize_items(&mut left, len);
    resize_items(&mut right, len);
    left.iter_mut()
        .zip(&mut right)
        .for_each(|(left, right)| align_vitems(left, right));
    left_out.extend(left);
    right_out.extend(right);
    keys_out.extend((0..len).map(|index| format!("\0aligned:{block}:{index}")));
}

fn lcs_matches(left: &[String], right: &[String]) -> Vec<(usize, usize)> {
    let mut lengths = vec![vec![0usize; right.len() + 1]; left.len() + 1];
    for left_index in (0..left.len()).rev() {
        for right_index in (0..right.len()).rev() {
            lengths[left_index][right_index] = if left[left_index] == right[right_index] {
                lengths[left_index + 1][right_index + 1] + 1
            } else {
                lengths[left_index + 1][right_index].max(lengths[left_index][right_index + 1])
            };
        }
    }

    let mut matches = Vec::new();
    let (mut left_index, mut right_index) = (0, 0);
    while left_index < left.len() && right_index < right.len() {
        if left[left_index] == right[right_index] {
            matches.push((left_index, right_index));
            left_index += 1;
            right_index += 1;
        } else if lengths[left_index + 1][right_index] >= lengths[left_index][right_index + 1] {
            left_index += 1;
        } else {
            right_index += 1;
        }
    }
    matches
}

fn resize_items(items: &mut Vec<VItem>, len: usize) {
    if items.len() == len {
        return;
    }
    let (mut resized, repeated) = resize_preserving_order_with_repeated_indices(items, len);
    for index in repeated {
        resized[index].set_opacity(0.0);
    }
    *items = resized;
}

fn align_vitems(left: &mut VItem, right: &mut VItem) {
    let supports_subpath_alignment = |item: &VItem| {
        let subpaths = item.vpoints().get_subpaths();
        !subpaths.is_empty() && subpaths.iter().all(|subpath| subpath.len() >= 3)
    };
    if supports_subpath_alignment(left) && supports_subpath_alignment(right) {
        if !left.is_aligned(right) {
            left.align_with(right);
        }
        return;
    }

    let points_len = left.vpoints().len().max(right.vpoints().len()).max(3);
    left.vpoints_mut().resize_preserving_order(points_len);
    right.vpoints_mut().resize_preserving_order(points_len);
    let components_len = points_len.div_ceil(2);
    left.style.align_to_len(&mut right.style, components_len);
}

impl Interpolatable for TypstItem {
    fn lerp(&self, target: &Self, t: f64) -> Self {
        let vitems = self
            .vitems
            .iter()
            .zip(&target.vitems)
            .map(|(a, b)| a.lerp(b, t))
            .collect();
        Self {
            vitems,
            keys: self.keys.clone(),
            labels: if t < 0.5 {
                self.labels.clone()
            } else {
                target.labels.clone()
            },
            text_runs: if t < 0.5 {
                self.text_runs.clone()
            } else {
                target.text_runs.clone()
            },
            page_size_pt: self.page_size_pt.lerp(target.page_size_pt, t),
            pt_scale: self.pt_scale.lerp(&target.pt_scale, t),
            origin: self.origin.lerp(target.origin, t),
        }
    }
}

impl Partial for TypstItem {
    fn get_partial(&self, range: Range<f64>) -> Self {
        Self {
            vitems: self
                .vitems
                .iter()
                .map(|v| v.get_partial(range.clone()))
                .collect(),
            keys: self.keys.clone(),
            labels: self.labels.clone(),
            text_runs: self.text_runs.clone(),
            page_size_pt: self.page_size_pt,
            pt_scale: self.pt_scale,
            origin: self.origin,
        }
    }

    fn get_partial_closed(&self, range: Range<f64>) -> Self {
        Self {
            vitems: self
                .vitems
                .iter()
                .map(|v| v.get_partial_closed(range.clone()))
                .collect(),
            keys: self.keys.clone(),
            labels: self.labels.clone(),
            text_runs: self.text_runs.clone(),
            page_size_pt: self.page_size_pt,
            pt_scale: self.pt_scale,
            origin: self.origin,
        }
    }
}

impl Empty for TypstItem {
    fn empty() -> Self {
        Self {
            vitems: Vec::new(),
            keys: Vec::new(),
            labels: BTreeMap::new(),
            text_runs: Vec::new(),
            page_size_pt: DVec2::ZERO,
            pt_scale: DEFAULT_PT_TO_WORLD,
            origin: DVec3::ZERO,
        }
    }
}

impl From<TypstItem> for Vec<VItem> {
    fn from(value: TypstItem) -> Self {
        value.vitems
    }
}

impl Lower for TypstItem {
    fn lower(self, ctx: &mut LowerContext<'_>) {
        if ctx.get::<VStyle>().is_some() {
            for (idx, vitem) in self.vitems.into_iter().enumerate() {
                ctx.with_id(idx, |ctx| vitem.inner.lower(ctx));
            }
        } else {
            self.vitems.lower(ctx);
        }
    }
}

impl Aabb for TypstItem {
    fn aabb(&self) -> Option<[DVec3; 2]> {
        self.vitems.aabb()
    }
}

impl<G: Into<DAffine3>> ApplyTransform<G> for TypstItem {
    fn apply(&mut self, transform: G) -> &mut Self {
        let affine = transform.into();
        self.vitems.apply(affine);
        self.origin = affine.transform_point3(self.origin);
        self
    }
}

impl PointsFunc for TypstItem {
    fn apply_points_func(&mut self, f: impl for<'a> Fn(&'a mut [DVec3])) -> &mut Self {
        self.vitems.apply_points_func(f);
        self
    }
}

impl FillColor for TypstItem {
    fn fill_color(&self) -> color::AlphaColor<color::Srgb> {
        self.vitems
            .first()
            .map(FillColor::fill_color)
            .unwrap_or(css::WHITE)
    }

    fn set_fill_color(&mut self, color: color::AlphaColor<color::Srgb>) -> &mut Self {
        self.vitems.set_fill_color(color);
        self
    }

    fn set_fill_opacity(&mut self, opacity: f32) -> &mut Self {
        self.vitems.set_fill_opacity(opacity);
        self
    }
}

impl StrokeColor for TypstItem {
    fn stroke_color(&self) -> color::AlphaColor<color::Srgb> {
        self.vitems
            .first()
            .map(StrokeColor::stroke_color)
            .unwrap_or(css::WHITE)
    }

    fn set_stroke_color(&mut self, color: color::AlphaColor<color::Srgb>) -> &mut Self {
        self.vitems.set_stroke_color(color);
        self
    }

    fn set_stroke_opacity(&mut self, opacity: f32) -> &mut Self {
        self.vitems.set_stroke_opacity(opacity);
        self
    }
}

impl Opacity for TypstItem {
    fn set_opacity(&mut self, opacity: f32) -> &mut Self {
        self.vitems.set_fill_opacity(opacity);
        self.vitems.set_stroke_opacity(opacity);
        self
    }
}

impl StrokeWidth for TypstItem {
    fn stroke_width(&self) -> f32 {
        self.vitems
            .first()
            .map(StrokeWidth::stroke_width)
            .unwrap_or(0.0)
    }

    fn apply_stroke_func(&mut self, f: impl for<'a> Fn(&'a mut [Width])) -> &mut Self {
        self.vitems.iter_mut().for_each(|vitem| {
            vitem.apply_stroke_func(&f);
        });
        self
    }

    fn set_stroke_width(&mut self, width: f32) -> &mut Self {
        self.vitems.set_stroke_width(width);
        self
    }

    fn stroke_width_unit(&self) -> StrokeWidthUnit {
        self.vitems.stroke_width_unit()
    }

    fn set_stroke_width_unit(&mut self, unit: StrokeWidthUnit) -> &mut Self {
        self.vitems.set_stroke_width_unit(unit);
        self
    }
}

#[cfg(test)]
mod tests {
    use ranim_core::{
        color::palette::css,
        frame::EvaluatedFrame,
        glam::dvec3,
        lower::{Lower, LowerContext, WorldTransform},
        traits::Translation,
        transformed::TransformedExt,
    };

    use crate::vitem::{VPath, VStyle, VStyledExt};

    use super::*;

    #[test]
    fn issue_36_physical_pt_scale_and_baseline_consistency() {
        // Two 50pt strings with different ascenders/descenders must keep identical
        // visual font scale and align on the exact same baseline y = 0.
        let ranim_ver = TypstItem::new("#text(50pt)[ranim v0.1.0]");
        let alpha = TypstItem::new("#text(50pt)[alpha]");

        assert_eq!(Origin.locate(&ranim_ver), Some(DVec3::ZERO));
        assert_eq!(Origin.locate(&alpha), Some(DVec3::ZERO));
        assert!((ranim_ver.text_runs()[0].size_pt - 50.0).abs() < 1e-6);
        assert!((alpha.text_runs()[0].size_pt - 50.0).abs() < 1e-6);
        assert!(ranim_ver.text_runs()[0].baseline_origin.length() < 1e-6);
        assert!(alpha.text_runs()[0].baseline_origin.length() < 1e-6);

        // Compare the lowercase 'a' glyph heights between both 50pt strings.
        let ranim_a = &ranim_ver.vitems()[1]; // r [a] n i m ...
        let alpha_a = &alpha.vitems()[0]; // [a] l p h a
        let [r_min, r_max] = ranim_a.aabb().unwrap();
        let [a_min, a_max] = alpha_a.aabb().unwrap();
        assert!(
            ((r_max.y - r_min.y) - (a_max.y - a_min.y)).abs() < 1e-5,
            "50pt 'a' height mismatch: {} vs {}",
            r_max.y - r_min.y,
            a_max.y - a_min.y
        );
        assert!(
            (r_min.y - a_min.y).abs() < 1e-5,
            "50pt 'a' baseline mismatch: {} vs {}",
            r_min.y,
            a_min.y
        );

        // #text(24pt)[H] must be strictly 2x taller than #text(12pt)[H].
        let small = TypstItem::new("#text(12pt)[H]");
        let large = TypstItem::new("#text(24pt)[H]");
        let [s_min, s_max] = small.aabb().unwrap();
        let [l_min, l_max] = large.aabb().unwrap();
        let ratio = (l_max.y - l_min.y) / (s_max.y - s_min.y);
        assert!(
            (ratio - 2.0).abs() < 1e-4,
            "expected 24pt/12pt height ratio == 2.0, got {ratio}"
        );

        // with_pt_scale / with_em_size scale linearly around the baseline origin.
        let doubled = small.clone().with_pt_scale(small.pt_scale() * 2.0);
        let [d_min, d_max] = doubled.aabb().unwrap();
        assert!(((d_max.y - d_min.y) - (l_max.y - l_min.y)).abs() < 1e-5);
        assert_eq!(Origin.locate(&doubled), Some(DVec3::ZERO));
    }

    #[test]
    fn math_code_and_label_slicing_work() {
        let inline_math = TypstItem::math("x^2 + y^2 = 1");
        let display_math = TypstItem::math_display("sum_(k=1)^n 1 / k^2 = pi^2 / 6");
        let inline_code = TypstItem::inline_code("app.build()");
        let block_code = TypstItem::code("fn main() {\n    println!(\"hi\");\n}", Some("rust"));

        assert!(!inline_math.vitems().is_empty());
        assert!(!display_math.vitems().is_empty());
        assert!(!inline_code.vitems().is_empty());
        assert!(!block_code.vitems().is_empty());

        // Labels capture subsets and allow targeted in-place styling without touching siblings.
        let mut labeled = TypstItem::new(
            "#text(fill: rgb(\"#ff0000\"))[Red] <lhs> and #text(fill: rgb(\"#0000ff\"))[Blue] <rhs>",
        );
        let lhs_indices = labeled
            .label_indices("lhs")
            .expect("missing <lhs>")
            .to_vec();
        let rhs_indices = labeled
            .label_indices("rhs")
            .expect("missing <rhs>")
            .to_vec();
        assert_eq!(lhs_indices.len(), 3);
        assert_eq!(rhs_indices.len(), 4);
        assert_eq!(labeled.label_vitems("lhs").len(), 3);
        assert!(labeled.label_vitems("missing").is_empty());

        labeled.with_label_mut("rhs", |v| {
            v.set_fill_color(css::LIME);
        });
        for &idx in &rhs_indices {
            assert!(
                (labeled.vitems()[idx].fill_color().components[1] - css::LIME.components[1]).abs()
                    < 1e-4
            );
        }
        // <lhs> remains red.
        for &idx in &lhs_indices {
            assert!(labeled.vitems()[idx].fill_color().components[0] > 0.9);
            assert!(labeled.vitems()[idx].fill_color().components[1] < 0.1);
        }
    }

    #[test]
    fn label_priority_morph_pairs_matching_labels_across_reordering() {
        let mut a = TypstItem::new("#text[AA] <first> = #text[BBB] <second>");
        let mut b = TypstItem::new("#text[BBB] <second> = #text[AA] <first>");

        let a_first_center = a.label_vitems("first").aabb().unwrap();
        let b_first_center = b.label_vitems("first").aabb().unwrap();
        // Verify <first> moved from left side (smaller x) to right side (larger x).
        assert!(a_first_center[0].x < b_first_center[0].x);

        a.align_with(&mut b);
        assert!(a.is_aligned(&b));

        // The aligned indices for <first> must map A's <first> directly to B's <first>.
        let first_idxs = a.label_indices("first").expect("aligned <first> preserved");
        assert_eq!(first_idxs.len(), 2);
        let mid = a.lerp(&b, 0.5);
        for &idx in first_idxs {
            let [a_min, _] = a.vitems()[idx].aabb().unwrap();
            let [b_min, _] = b.vitems()[idx].aabb().unwrap();
            let [m_min, _] = mid.vitems()[idx].aabb().unwrap();
            assert!(
                a_min.x < m_min.x && m_min.x < b_min.x,
                "expected <first> to travel left->right: a={}, mid={}, b={}",
                a_min.x,
                m_min.x,
                b_min.x
            );
        }
    }

    #[test]
    fn typst_item_aligns_unicode_ligatures_math_and_partial_empty() {
        let mut left = TypstItem::new("office 世界");
        let mut right = TypstItem::new("official 世界!");
        left.align_with(&mut right);
        assert!(left.is_aligned(&right));
        let mid = left.lerp(&right, 0.5);
        assert!(
            mid.vitems()
                .iter()
                .all(|v| v.vpoints().iter().all(|p| p.is_finite()))
        );

        let mut math_a = TypstItem::math_display("s_t = (a + b) / c");
        let mut math_b = TypstItem::math_display("op(\"arg max\", limits: #true) Q(s_t, a)");
        math_a.align_with(&mut math_b);
        assert!(math_a.is_aligned(&math_b));
        assert!(!math_a.lerp(&math_b, 0.5).vitems().is_empty());

        // Partial & Empty support for Write/Create animations.
        let partial = left.get_partial(0.0..0.5);
        assert_eq!(partial.vitems().len(), left.vitems().len());
        let closed = left.get_partial_closed(0.0..0.5);
        assert_eq!(closed.vitems().len(), left.vitems().len());
        let empty = TypstItem::empty();
        assert!(empty.vitems().is_empty());
        assert_eq!(empty.aabb(), None);
        assert_eq!(empty.fill_color(), css::WHITE);
        assert_eq!(empty.stroke_color(), css::WHITE);
        assert_eq!(empty.stroke_width(), 0.0);
    }

    #[test]
    fn typst_item_lowers_with_transformed_and_vstyled() {
        let item = TypstItem::new("Hi");
        let expected_len = item.vitems().len();
        assert_eq!(expected_len, 2);

        // 1. Bare TypstItem emits each leaf VPath + its native VStyle.
        let mut bare_frame = EvaluatedFrame::new();
        item.clone()
            .lower(&mut LowerContext::new(&mut bare_frame, 0, 0));
        assert_eq!(bare_frame.column::<VPath>().len(), expected_len);
        assert_eq!(bare_frame.column::<VStyle>().len(), expected_len);

        // 2. Transformed<TypstItem, Translation> emits WorldTransform on every leaf.
        let tf = Translation(dvec3(2.0, -1.0, 0.0));
        let mut tf_frame = EvaluatedFrame::new();
        item.clone()
            .transformed(tf)
            .lower(&mut LowerContext::new(&mut tf_frame, 0, 0));
        assert_eq!(tf_frame.column::<VPath>().len(), expected_len);
        assert_eq!(tf_frame.column::<WorldTransform>().len(), expected_len);
        assert_eq!(
            tf_frame.column::<WorldTransform>()[0].1.0,
            DAffine3::from(tf)
        );

        // 3. VStyled<TypstItem> overrides all leaf styles with the outer VStyle.
        let override_style = VStyle::new()
            .with_fill_color(css::CRIMSON)
            .with_stroke_width(0.05);
        let mut styled_frame = EvaluatedFrame::new();
        item.with_vstyle(override_style.clone())
            .lower(&mut LowerContext::new(&mut styled_frame, 0, 0));
        assert_eq!(styled_frame.column::<VPath>().len(), expected_len);
        assert_eq!(styled_frame.column::<VStyle>().len(), expected_len);
        assert!(
            styled_frame
                .column::<VStyle>()
                .iter()
                .all(|(_, s)| s == &override_style)
        );
    }
}
