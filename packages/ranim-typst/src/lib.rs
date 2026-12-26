//! Native in-memory Typst compilation and neutral vector path collection for Ranim.
//!
//! This crate compiles Typst markup directly to a [`TypstDocument`] in memory without
//! serializing through SVG (`typst-svg` → regex → `usvg`), preserving physical `pt`
//! coordinates, real typographic baselines, font metrics, `<label>` groups (from both
//! `FrameItem::Group` and `FrameItem::Tag`), glyph clusters, source spans, hierarchy
//! clues, and structured conversion warnings.
//!
//! # Performance Architecture
//! - Reuses a shared `LazyHash<Library>` and `Arc<LazyHash<FontBook>>` across compilations.
//! - Caches unit-normalized (`1em`) quadratic Bézier glyph outlines per `(FontInstance, GlyphId)`
//!   so cold compilations of distinct strings reuse already-extracted and cubic-lowered contours.
//! - Stores `Arc<CompileOutput>` in an LRU cache to avoid deep cloning pages on cache hits.
//!
//! ```
//! let output = ranim_typst::compile("$ x^2 + y^2 = 1 $").unwrap();
//! assert!(!output.document.pages[0].paths.is_empty());
//! ```

#![warn(missing_docs)]
#![cfg_attr(docsrs, feature(doc_cfg))]

mod collector;
mod glyph_cache;
mod world;

use std::{
    collections::{BTreeMap, HashMap},
    num::NonZeroUsize,
    ops::Range,
    sync::{Arc, Mutex, OnceLock, RwLock},
};

use lru::LruCache;
use ranim_core::{
    color::{AlphaColor, Srgb},
    glam::{DAffine2, DVec2, DVec3},
};
use thiserror::Error;
use typst::{
    Library,
    diag::Warned,
    foundations::Bytes,
    syntax::{FileId, RootedPath, VirtualPath, VirtualRoot},
    utils::LazyHash,
};
use typst_layout::PagedDocument;

pub use crate::glyph_cache::GlyphCacheStats;
pub use crate::world::{FontRegistry, SingleSourceWorld};
pub use typst::text::{FontStretch, FontStyle, FontVariant, FontWeight};

const DEFAULT_COMPILE_CACHE_CAPACITY: usize = 256;

/// A compiled Typst document represented as neutral vector paths and layout metadata.
#[derive(Debug, Clone)]
pub struct TypstDocument {
    /// The document pages in source order.
    pub pages: Vec<TypstPage>,
}

impl TypstDocument {
    /// Consumes the document and flattens all pages' paths into one vector.
    pub fn into_paths(self) -> Vec<TypstPath> {
        self.pages.into_iter().flat_map(|page| page.paths).collect()
    }
}

impl From<TypstDocument> for Vec<TypstPath> {
    fn from(document: TypstDocument) -> Self {
        document.into_paths()
    }
}

/// One compiled Typst page in physical `pt` coordinates.
#[derive(Debug, Clone)]
pub struct TypstPage {
    /// The Typst page size in points (`width`, `height`).
    pub size: DVec2,
    /// Translation applied to page coordinates in output orientation (points).
    ///
    /// When [`CompileOptions::center_content`] is `false`, this is [`DVec2::ZERO`].
    pub origin_offset: DVec2,
    /// Vector paths in paint order.
    pub paths: Vec<TypstPath>,
    /// Typst `<label>` names mapped to indices in `paths`.
    ///
    /// Captures both `FrameItem::Group.label` and content-level `FrameItem::Tag` labels.
    pub groups: BTreeMap<String, Vec<usize>>,
    /// Shaped glyph metadata in text order.
    pub glyphs: Vec<GlyphInfo>,
    /// Shaped text run metadata including real baseline positions and font metrics.
    pub text_runs: Vec<TextRunInfo>,
    /// Hierarchical frame/group tree referencing indices in `paths`.
    pub nodes: Vec<TypstNode>,
}

impl From<TypstPage> for Vec<TypstPath> {
    fn from(page: TypstPage) -> Self {
        page.paths
    }
}

/// Fill winding rule for a vector path.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum TypstFillRule {
    /// Non-zero winding rule (Typst default).
    #[default]
    NonZero,
    /// Even-odd winding rule.
    EvenOdd,
}

/// A quadratic Bézier path emitted by Typst.
#[derive(Debug, Clone, PartialEq)]
pub struct TypstPath {
    /// Ranim-style quadratic Bézier points (alternating anchors and handles;
    /// consecutive equal anchor/handle points denote a subpath seam).
    pub points: Vec<DVec3>,
    /// Solid fill color, when present.
    pub fill: Option<AlphaColor<Srgb>>,
    /// Fill winding rule recorded from Typst.
    pub fill_rule: TypstFillRule,
    /// Solid stroke, when present.
    pub stroke: Option<TypstStroke>,
    /// Byte range in the main Typst source, when resolvable from the Typst span.
    pub source_range: Option<Range<usize>>,
}

/// A solid path stroke emitted by Typst.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TypstStroke {
    /// Stroke color (including alpha).
    pub color: AlphaColor<Srgb>,
    /// Physical stroke width in Typst points after frame transforms.
    pub width: f32,
}

/// Metadata for one shaped Typst glyph.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GlyphInfo {
    /// Index of the glyph path in [`TypstPage::paths`], or `None` for whitespace
    /// and unsupported glyphs.
    pub item_index: Option<usize>,
    /// Index of the containing text run in [`TypstPage::text_runs`].
    pub run_index: usize,
    /// The glyph's cluster text slice.
    pub text: String,
    /// Byte range inside the containing Typst text run (`TextRunInfo::text`).
    pub text_range: Range<usize>,
    /// Byte range in the main Typst source, when resolvable from the glyph span.
    pub source_range: Option<Range<usize>>,
}

/// Metadata for one shaped Typst text run (`FrameItem::Text`).
#[derive(Debug, Clone, PartialEq)]
pub struct TextRunInfo {
    /// Plain text of the run.
    pub text: String,
    /// Font size in Typst points (`1em`).
    pub size_pt: f64,
    /// Exact typographic baseline start point in output coordinates (points).
    pub baseline_origin: DVec2,
    /// Exact typographic baseline end point in output coordinates (points).
    pub baseline_end: DVec2,
    /// Font typographic ascender in points (positive distance above baseline).
    pub ascender_pt: f64,
    /// Font typographic descender in points (typically negative distance below baseline).
    pub descender_pt: f64,
    /// Font cap height in points.
    pub cap_height_pt: f64,
    /// Font x-height in points.
    pub x_height_pt: f64,
    /// Range of indices into [`TypstPage::glyphs`] belonging to this run.
    pub glyph_range: Range<usize>,
    /// Range of indices into [`TypstPage::paths`] emitted by this run.
    pub path_range: Range<usize>,
}

/// A node in the Typst page frame hierarchy.
///
/// Preserves `FrameItem::Group` nesting, labels, and relative transforms for
/// downstream scene-graph conversion (such as `Node<VItem>`).
#[derive(Debug, Clone, PartialEq)]
pub enum TypstNode {
    /// A leaf path referencing [`TypstPage::paths`].
    Path {
        /// Index into [`TypstPage::paths`].
        path_index: usize,
    },
    /// A group corresponding to a Typst `FrameItem::Group`.
    Group {
        /// Optional `<label>` attached directly to the group.
        label: Option<String>,
        /// Group's local 2D affine transform relative to its parent frame (in Typst page space, points).
        transform: DAffine2,
        /// Child nodes in paint order.
        children: Vec<TypstNode>,
    },
}

/// A non-fatal limitation encountered while converting a Typst document.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TypstWarning {
    /// Raster and vector image items are not representable as vector paths.
    ImageUnsupported,
    /// Bitmap, SVG, and layered color font glyphs are not converted.
    ColorGlyphUnsupported,
    /// Clip paths are not applied.
    ClipPathUnsupported,
    /// Gradient paints are replaced with solid white.
    GradientUnsupported,
    /// Tiling paints are replaced with solid white.
    TilingUnsupported,
    /// Even-odd fill rule was recorded on [`TypstPath::fill_rule`], though downstream
    /// vector renderers may treat fills as non-zero.
    EvenOddFillUnsupported,
}

/// The successful result of compiling and collecting a Typst document.
#[derive(Debug, Clone)]
pub struct CompileOutput {
    /// The converted document.
    pub document: TypstDocument,
    /// Typst compiler warnings rendered as messages.
    pub compiler_warnings: Vec<String>,
    /// Non-fatal conversion limitations.
    pub conversion_warnings: Vec<TypstWarning>,
}

/// Options controlling how Typst pages are converted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct CompileOptions {
    /// Include the page background fill as the first path on each page.
    pub include_page_fill: bool,
    /// Center each page's collected content around the origin.
    pub center_content: bool,
    /// Flip Y from Typst's Y-down page coordinates into Ranim's Y-up coordinates.
    pub y_up: bool,
}

impl Default for CompileOptions {
    fn default() -> Self {
        Self {
            include_page_fill: false,
            center_content: true,
            y_up: true,
        }
    }
}

/// An error produced while compiling Typst source.
#[derive(Debug, Error)]
pub enum TypstError {
    /// Typst rejected the source.
    #[error("Typst compilation failed: {0}")]
    Compile(String),
}

type CacheKey = (String, CompileOptions, u64);

/// Reusable in-memory Typst compiler with shared standard library, font registry,
/// normalized glyph outline cache, and `Arc`-backed LRU output cache.
pub struct TypstCompiler {
    library: Arc<LazyHash<Library>>,
    fonts: FontRegistry,
    files: Arc<RwLock<HashMap<FileId, world::VirtualFile>>>,
    glyph_cache: Arc<glyph_cache::GlyphOutlineCache>,
    compile_cache: Mutex<LruCache<CacheKey, Arc<CompileOutput>>>,
}

impl Default for TypstCompiler {
    fn default() -> Self {
        Self::new()
    }
}

impl TypstCompiler {
    /// Creates a compiler backed by the shared standard library and the default
    /// embedded + system [`FontRegistry`].
    pub fn new() -> Self {
        Self::with_fonts(world::default_fonts())
    }

    /// Creates a compiler with a custom [`FontRegistry`].
    pub fn with_fonts(fonts: FontRegistry) -> Self {
        Self {
            library: world::shared_library(),
            fonts,
            files: Arc::new(RwLock::new(HashMap::new())),
            glyph_cache: Arc::new(glyph_cache::GlyphOutlineCache::default()),
            compile_cache: Mutex::new(LruCache::new(
                NonZeroUsize::new(DEFAULT_COMPILE_CACHE_CAPACITY)
                    .expect("cache capacity is non-zero"),
            )),
        }
    }

    /// Returns a handle to this compiler's [`FontRegistry`].
    pub fn fonts(&self) -> &FontRegistry {
        &self.fonts
    }

    /// Registers all font faces in `bytes` (TTF/OTF/TTC/OTC) into this compiler's
    /// font registry and returns the number of registered faces.
    pub fn register_font_bytes(&self, bytes: impl Into<Vec<u8>>) -> usize {
        let count = self.fonts.register_font_bytes(bytes);
        if count > 0 {
            self.clear_compile_cache();
        }
        count
    }

    /// Inserts or replaces an in-memory virtual file at `path` (e.g. `"helpers.typ"`).
    ///
    /// Returns `Err` if `path` escapes the virtual project root.
    /// Invalidates the compile cache since subsequent compilations may import the file.
    pub fn insert_virtual_file(
        &self,
        path: &str,
        bytes: impl Into<Vec<u8>>,
    ) -> Result<(), TypstError> {
        let vpath = VirtualPath::new(path)
            .map_err(|err| TypstError::Compile(format!("invalid virtual path `{path}`: {err}")))?;
        let id = FileId::new(RootedPath::new(VirtualRoot::Project, vpath));
        let mut files = self.files.write().expect("virtual files lock poisoned");
        files.insert(id, world::VirtualFile::new(Bytes::new(bytes.into())));
        drop(files);
        self.clear_compile_cache();
        Ok(())
    }

    /// Compiles Typst source with [`CompileOptions::default()`], using the LRU cache.
    pub fn compile(&self, source: &str) -> Result<Arc<CompileOutput>, TypstError> {
        self.compile_with_options(source, CompileOptions::default())
    }

    /// Compiles Typst source with explicit [`CompileOptions`], using the LRU cache.
    ///
    /// Cache hits return a cheap `Arc::clone` without deep-copying collected paths.
    pub fn compile_with_options(
        &self,
        source: &str,
        options: CompileOptions,
    ) -> Result<Arc<CompileOutput>, TypstError> {
        let key = (source.to_owned(), options, self.fonts.generation());
        if let Some(output) = self
            .compile_cache
            .lock()
            .expect("compile cache lock poisoned")
            .get(&key)
            .cloned()
        {
            return Ok(output);
        }

        let output = Arc::new(self.compile_uncached(source, options)?);
        self.compile_cache
            .lock()
            .expect("compile cache lock poisoned")
            .put(key, Arc::clone(&output));
        Ok(output)
    }

    /// Compiles Typst source directly without consulting or populating the document LRU cache.
    ///
    /// Still benefits from the shared `Library`, `FontRegistry`, and (when enabled)
    /// the normalized glyph outline cache.
    pub fn compile_uncached(
        &self,
        source: &str,
        options: CompileOptions,
    ) -> Result<CompileOutput, TypstError> {
        let world = SingleSourceWorld::new(
            Arc::clone(&self.library),
            self.fonts.clone(),
            Arc::clone(&self.files),
            source,
        );
        let Warned { output, warnings } = typst::compile::<PagedDocument>(&world);
        let document = output.map_err(|diagnostics| {
            TypstError::Compile(
                diagnostics
                    .iter()
                    .map(|diagnostic| diagnostic.message.as_str())
                    .collect::<Vec<_>>()
                    .join("\n"),
            )
        })?;
        let compiler_warnings = warnings
            .iter()
            .map(|diagnostic| diagnostic.message.to_string())
            .collect();
        let mut conversion_warnings = Vec::new();
        let document = collector::collect(
            &world,
            &document,
            options,
            &self.glyph_cache,
            &mut conversion_warnings,
        );

        Ok(CompileOutput {
            document,
            compiler_warnings,
            conversion_warnings,
        })
    }

    /// Clears the compiled document LRU cache.
    pub fn clear_compile_cache(&self) {
        self.compile_cache
            .lock()
            .expect("compile cache lock poisoned")
            .clear();
    }

    /// Clears the normalized glyph outline cache and resets its counters.
    pub fn clear_glyph_cache(&self) {
        self.glyph_cache.clear();
    }

    /// Enables or disables the normalized glyph outline cache.
    pub fn set_glyph_cache_enabled(&self, enabled: bool) {
        self.glyph_cache.set_enabled(enabled);
    }

    /// Returns a snapshot of glyph outline cache statistics.
    pub fn glyph_cache_stats(&self) -> GlyphCacheStats {
        self.glyph_cache.stats()
    }
}

/// Returns the process-wide default [`TypstCompiler`].
pub fn default_compiler() -> &'static TypstCompiler {
    static COMPILER: OnceLock<TypstCompiler> = OnceLock::new();
    COMPILER.get_or_init(TypstCompiler::new)
}

/// Registers custom font bytes (TTF/OTF/TTC/OTC) into the global default compiler.
///
/// Useful on WASM or headless environments where system fonts are unavailable.
/// Returns the number of registered font faces.
pub fn register_font_bytes(bytes: impl Into<Vec<u8>>) -> usize {
    default_compiler().register_font_bytes(bytes)
}

/// Compiles Typst source into neutral vector paths using [`CompileOptions::default()`].
pub fn compile(source: &str) -> Result<Arc<CompileOutput>, TypstError> {
    default_compiler().compile(source)
}

/// Compiles Typst source with explicit [`CompileOptions`].
pub fn compile_with_options(
    source: &str,
    options: CompileOptions,
) -> Result<Arc<CompileOutput>, TypstError> {
    default_compiler().compile_with_options(source, options)
}

#[cfg(test)]
mod tests {
    use ranim_core::components::vpoint::VPointVec;

    use super::*;

    const PAGE: &str = "#set page(width: auto, height: auto, margin: 0pt)\n";

    #[test]
    fn collects_multilingual_ligatures_and_spans() {
        let source = format!("{PAGE}office ffi αβγ 你好 مرحبا");
        let output = compile(&source).unwrap();
        let page = &output.document.pages[0];

        assert!(!page.paths.is_empty());
        assert!(!page.glyphs.is_empty());
        assert!(!page.text_runs.is_empty());

        // Verify ligature cluster metadata ("ffi" or "fi" in default Libertinus Serif).
        let combined_glyph_text: String = page.glyphs.iter().map(|g| g.text.as_str()).collect();
        assert!(combined_glyph_text.contains("office"));
        assert!(combined_glyph_text.contains("αβγ"));
        assert!(combined_glyph_text.contains("你好"));
        assert!(
            page.glyphs
                .iter()
                .any(|g| g.text == "ffi" || g.text == "fi")
        );

        // Verify source_range resolves back into the main source for glyphs.
        let resolved: Vec<_> = page
            .glyphs
            .iter()
            .filter_map(|g| {
                g.source_range
                    .as_ref()
                    .map(|r| (&g.text, &source[r.clone()]))
            })
            .collect();
        assert!(!resolved.is_empty(), "expected resolvable glyph spans");
        assert!(
            resolved
                .iter()
                .any(|(glyph_text, slice)| glyph_text == slice)
        );
    }

    #[test]
    fn collects_complex_math_formulas() {
        let source = format!(
            "{PAGE}$ s_t = op(\"arg max\", limits: #true)_(a in A) Q(s_t, a) + (integral_0^oo e^(-x^2) dif x) / sqrt(pi) + mat(1, 2; 3, 4) $"
        );
        let output = compile(&source).unwrap();
        let page = &output.document.pages[0];

        assert!(page.paths.len() > 20, "expected rich math paths");
        assert!(
            page.paths
                .iter()
                .all(|p| !p.points.is_empty() && p.points.iter().all(|pt| pt.is_finite()))
        );
        // Fraction bar is emitted as a non-glyph shape alongside glyph outlines.
        let glyph_path_count = page
            .glyphs
            .iter()
            .filter(|g| g.item_index.is_some())
            .count();
        assert!(
            page.paths.len() > glyph_path_count,
            "expected non-glyph math shapes (e.g. fraction bar)"
        );
    }

    #[test]
    fn preserves_multi_contour_closepath_flags() {
        let source = format!("{PAGE}i O 8 B 中");
        let output = compile(&source).unwrap();
        let page = &output.document.pages[0];
        assert!(page.paths.len() >= 4);

        let mut saw_multi_contour = false;
        for path in &page.paths {
            let vpoints = VPointVec(path.points.clone());
            let subpaths = vpoints.get_subpaths();
            assert!(!subpaths.is_empty());
            if subpaths.len() >= 2 {
                saw_multi_contour = true;
            }
            for sp in &subpaths {
                assert!(sp.len() >= 3, "subpath must have at least 3 points");
            }
            let flags = vpoints.get_closepath_flags();
            assert_eq!(flags.len(), vpoints.len());
            assert!(
                flags.iter().all(|&closed| closed),
                "every contour of glyph must be flagged closed"
            );
        }
        assert!(
            saw_multi_contour,
            "expected multi-contour glyphs like 'i', 'O', '8', 'B'"
        );
    }

    #[test]
    fn captures_real_baselines_single_and_multiline() {
        let single_src = format!("{PAGE}#set text(size: 12pt, top-edge: 1em)\nHello");
        let y_up = compile_with_options(
            &single_src,
            CompileOptions {
                include_page_fill: false,
                center_content: false,
                y_up: true,
            },
        )
        .unwrap();
        let page_up = &y_up.document.pages[0];
        assert_eq!(page_up.text_runs.len(), 1);
        let run = &page_up.text_runs[0];
        assert!((run.size_pt - 12.0).abs() < 1e-6);
        assert!((run.baseline_origin.y - (-12.0)).abs() < 1e-6);
        assert!(run.ascender_pt > 0.0);
        assert!(run.descender_pt < 0.0);
        assert!(run.baseline_end.x > run.baseline_origin.x);

        let y_down = compile_with_options(
            &single_src,
            CompileOptions {
                include_page_fill: false,
                center_content: false,
                y_up: false,
            },
        )
        .unwrap();
        let run_down = &y_down.document.pages[0].text_runs[0];
        assert!((run_down.baseline_origin.y - 12.0).abs() < 1e-6);

        let multi_src = format!("{PAGE}Line one\n\nLine two\n\nLine three");
        let multi = compile_with_options(
            &multi_src,
            CompileOptions {
                include_page_fill: false,
                center_content: false,
                y_up: true,
            },
        )
        .unwrap();
        let runs = &multi.document.pages[0].text_runs;
        assert_eq!(runs.len(), 3);
        assert!(runs[0].baseline_origin.y > runs[1].baseline_origin.y);
        assert!(runs[1].baseline_origin.y > runs[2].baseline_origin.y);
    }

    #[test]
    fn captures_labels_from_both_groups_and_tags() {
        let source = format!(
            "{PAGE}\
             #box[#rect(width: 20pt, height: 10pt, fill: red)] <group_rect>\n\n\
             #text(fill: red)[foo] <tag_text>\n\n\
             $ a + b $ <tag_eq>\n\n\
             #box[#text(fill: blue)[in] <inner_lbl> out] <outer_lbl>"
        );
        let output = compile(&source).unwrap();
        let page = &output.document.pages[0];

        assert!(
            page.groups.get("group_rect").is_some_and(|v| !v.is_empty()),
            "missing FrameItem::Group label <group_rect>, got: {:?}",
            page.groups
        );
        assert!(
            page.groups.get("tag_text").is_some_and(|v| v.len() == 3),
            "missing FrameItem::Tag label <tag_text>, got: {:?}",
            page.groups
        );
        assert!(
            page.groups.get("tag_eq").is_some_and(|v| v.len() >= 3),
            "missing equation Tag label <tag_eq>, got: {:?}",
            page.groups
        );

        let inner = page.groups.get("inner_lbl").expect("missing <inner_lbl>");
        let outer = page.groups.get("outer_lbl").expect("missing <outer_lbl>");
        assert!(!inner.is_empty());
        assert!(outer.len() > inner.len());
        for idx in inner {
            assert!(outer.contains(idx));
        }

        // Ensure no duplicate path indices within any label group.
        for indices in page.groups.values() {
            let mut dedup = indices.clone();
            dedup.sort_unstable();
            dedup.dedup();
            assert_eq!(dedup.len(), indices.len());
        }

        // Ensure hierarchy nodes reference every collected path.
        fn count_node_paths(nodes: &[TypstNode]) -> usize {
            nodes
                .iter()
                .map(|node| match node {
                    TypstNode::Path { .. } => 1,
                    TypstNode::Group { children, .. } => count_node_paths(children),
                })
                .sum()
        }
        assert_eq!(count_node_paths(&page.nodes), page.paths.len());
    }

    #[cfg(feature = "embedded-fonts")]
    #[test]
    fn registers_custom_font_bytes_in_isolated_registry() {
        let compiler = TypstCompiler::with_fonts(FontRegistry::empty());
        assert!(compiler.fonts().is_empty());
        assert_eq!(compiler.register_font_bytes(b"not a font".to_vec()), 0);
        assert_eq!(compiler.fonts().generation(), 0);

        // Extract raw bytes from an embedded font face so the test is self-contained.
        let (embedded_font, _) = typst_kit::fonts::embedded()
            .next()
            .expect("embedded fonts available");
        let family = embedded_font.info().family.clone();
        let raw_bytes = embedded_font.data().as_slice().to_vec();

        let registered = compiler.register_font_bytes(raw_bytes);
        assert!(registered >= 1);
        assert_eq!(compiler.fonts().generation(), 1);
        assert!(!compiler.fonts().is_empty());

        let src = format!("{PAGE}#set text(font: \"{family}\")\nHello");
        let output = compiler.compile(&src).unwrap();
        assert_eq!(output.document.pages[0].paths.len(), 5);
    }

    #[test]
    fn reports_warnings_and_preserves_fill_rule_and_stroke() {
        let source = format!(
            "{PAGE}\
             #rect(width: 20pt, height: 10pt, fill: gradient.linear(red, blue))\n\
             #box(clip: true, width: 10pt, height: 10pt)[#rect(width: 20pt, height: 10pt, fill: green)]\n\
             #scale(200%)[#rect(width: 10pt, height: 10pt, stroke: 2pt + rgb(\"#0000ff\"))]\n\
             #curve(fill: red, fill-rule: \"even-odd\", curve.move((0pt, 0pt)), curve.line((10pt, 0pt)), curve.line((10pt, 10pt)), curve.close())"
        );
        let output = compile(&source).unwrap();
        assert!(
            output
                .conversion_warnings
                .contains(&TypstWarning::GradientUnsupported)
        );
        assert!(
            output
                .conversion_warnings
                .contains(&TypstWarning::ClipPathUnsupported)
        );
        assert!(
            output
                .conversion_warnings
                .contains(&TypstWarning::EvenOddFillUnsupported)
        );

        let page = &output.document.pages[0];
        let stroked = page
            .paths
            .iter()
            .find_map(|p| p.stroke)
            .expect("expected stroked path");
        assert!((stroked.width - 4.0).abs() < 1e-4, "2pt scaled 200% = 4pt");
        assert!(stroked.color.components[2] > 0.9);

        assert!(
            page.paths
                .iter()
                .any(|p| p.fill_rule == TypstFillRule::EvenOdd)
        );

        assert!(compile("#let =").is_err());
    }

    #[test]
    fn glyph_cache_hits_and_matches_uncached_geometry_exactly() {
        let samples = [
            format!("{PAGE}The quick brown fox jumps over the lazy dog."),
            format!("{PAGE}The lazy dog jumps over the quick brown fox."),
            format!("{PAGE}$ x^2 + y^2 = r^2, integral_0^1 x^2 dif x $"),
            format!("{PAGE}$ x^3 + y^3 = r^3, integral_0^2 x^3 dif x $"),
        ];

        let cached_compiler = TypstCompiler::new();
        let uncached_compiler = TypstCompiler::new();
        uncached_compiler.set_glyph_cache_enabled(false);

        for src in &samples {
            let a = cached_compiler
                .compile_uncached(src, CompileOptions::default())
                .unwrap();
            let b = uncached_compiler
                .compile_uncached(src, CompileOptions::default())
                .unwrap();

            let pa = &a.document.pages[0].paths;
            let pb = &b.document.pages[0].paths;
            assert_eq!(pa.len(), pb.len());
            for (path_a, path_b) in pa.iter().zip(pb.iter()) {
                assert_eq!(path_a.points.len(), path_b.points.len());
                for (pt_a, pt_b) in path_a.points.iter().zip(path_b.points.iter()) {
                    assert!(
                        pt_a.abs_diff_eq(*pt_b, 1e-11),
                        "cached vs uncached mismatch: {pt_a:?} vs {pt_b:?}"
                    );
                }
            }
        }

        let stats = cached_compiler.glyph_cache_stats();
        assert!(stats.hits > 0, "expected glyph cache hits");
        assert!(
            stats.hit_rate() > 0.4,
            "expected >40% glyph hit rate, got {}",
            stats.hit_rate()
        );
        assert!(stats.entries > 0);

        // Verify hot LRU compile cache returns shared Arc without deep copying.
        let first = cached_compiler.compile(&samples[0]).unwrap();
        let second = cached_compiler.compile(&samples[0]).unwrap();
        assert!(Arc::ptr_eq(&first, &second));
    }
}
