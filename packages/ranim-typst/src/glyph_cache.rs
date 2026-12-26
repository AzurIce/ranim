//! Thread-safe normalized `(FontInstance, GlyphId)` outline cache.
//!
//! Font glyphs are extracted once via `ttf_parser::OutlineBuilder`, converted from
//! cubic to quadratic Bézier segments via [`PathBuilder`], and normalized to unit `em`
//! coordinates (`1.0 / units_per_em`). Each glyph instance then only applies a
//! lightweight 2D affine transform to the cached control points.

use std::{
    collections::HashMap,
    sync::{
        Arc, RwLock,
        atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
    },
};

use ranim_core::{glam::DVec3, utils::bezier::PathBuilder};
use ttf_parser::{GlyphId, OutlineBuilder};
use typst::text::{FontInstance, color::should_outline};

/// Default upper bound on cached normalized glyph entries per cache instance.
const DEFAULT_MAX_GLYPH_ENTRIES: usize = 16_384;

/// Snapshot of glyph outline cache hit/miss statistics.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct GlyphCacheStats {
    /// Number of glyph lookups served from cache.
    pub hits: u64,
    /// Number of glyph lookups that required extracting and converting outlines.
    pub misses: u64,
    /// Number of distinct `(FontInstance, GlyphId)` entries currently stored.
    pub entries: usize,
}

impl GlyphCacheStats {
    /// Returns the hit ratio in `[0.0, 1.0]`, or `0.0` if no lookups have occurred.
    pub fn hit_rate(&self) -> f64 {
        let total = self.hits + self.misses;
        if total == 0 {
            0.0
        } else {
            self.hits as f64 / total as f64
        }
    }
}

/// Cached unit-normalized (`1em`) outline result for a `(FontInstance, GlyphId)`.
#[derive(Clone)]
pub(crate) enum CachedGlyphOutline {
    /// Quadratic Bézier points in `VPointVec` topology, in Y-up `em` space.
    Outline(Arc<[DVec3]>),
    /// Glyph has no outline (e.g. whitespace).
    Empty,
    /// Glyph is a bitmap, SVG, or layered color glyph that cannot be outlined.
    ColorGlyph,
}

/// Thread-safe two-level cache keyed by `FontInstance` -> `GlyphId`.
///
/// Using a two-level map allows resolving an entire [`typst::text::TextItem`] run
/// under a single read lock and a single outer hash lookup with zero `FontInstance`
/// clones on cache hits.
pub(crate) struct GlyphOutlineCache {
    enabled: AtomicBool,
    max_entries: usize,
    entries: RwLock<HashMap<FontInstance, HashMap<u16, CachedGlyphOutline>>>,
    entry_count: AtomicUsize,
    hits: AtomicU64,
    misses: AtomicU64,
}

impl Default for GlyphOutlineCache {
    fn default() -> Self {
        Self::new(DEFAULT_MAX_GLYPH_ENTRIES)
    }
}

impl GlyphOutlineCache {
    pub(crate) fn new(max_entries: usize) -> Self {
        Self {
            enabled: AtomicBool::new(true),
            max_entries: max_entries.max(1),
            entries: RwLock::new(HashMap::new()),
            entry_count: AtomicUsize::new(0),
            hits: AtomicU64::new(0),
            misses: AtomicU64::new(0),
        }
    }

    pub(crate) fn set_enabled(&self, enabled: bool) {
        self.enabled.store(enabled, Ordering::Relaxed);
    }

    pub(crate) fn is_enabled(&self) -> bool {
        self.enabled.load(Ordering::Relaxed)
    }

    pub(crate) fn clear(&self) {
        let mut guard = self.entries.write().expect("glyph cache lock poisoned");
        guard.clear();
        self.entry_count.store(0, Ordering::Relaxed);
        self.hits.store(0, Ordering::Relaxed);
        self.misses.store(0, Ordering::Relaxed);
    }

    pub(crate) fn stats(&self) -> GlyphCacheStats {
        GlyphCacheStats {
            hits: self.hits.load(Ordering::Relaxed),
            misses: self.misses.load(Ordering::Relaxed),
            entries: self.entry_count.load(Ordering::Relaxed),
        }
    }

    /// Resolves normalized outlines for all `glyph_ids` belonging to `font`.
    ///
    /// Fast path: when all glyphs in the run are cached, acquires a single shared
    /// read lock and performs zero outline extraction or cubic-to-quadratic work.
    pub(crate) fn resolve_run(
        &self,
        font: &FontInstance,
        glyph_ids: &[u16],
    ) -> Vec<CachedGlyphOutline> {
        if glyph_ids.is_empty() {
            return Vec::new();
        }
        if !self.is_enabled() {
            self.misses
                .fetch_add(glyph_ids.len() as u64, Ordering::Relaxed);
            return glyph_ids
                .iter()
                .map(|&id| extract_normalized_glyph(font, id))
                .collect();
        }

        let mut results: Vec<Option<CachedGlyphOutline>> = vec![None; glyph_ids.len()];
        let mut hit_count = 0u64;
        let mut miss_count = 0u64;

        {
            let guard = self.entries.read().expect("glyph cache lock poisoned");
            if let Some(font_map) = guard.get(font) {
                for (slot, &id) in results.iter_mut().zip(glyph_ids) {
                    if let Some(cached) = font_map.get(&id) {
                        *slot = Some(cached.clone());
                        hit_count += 1;
                    } else {
                        miss_count += 1;
                    }
                }
            } else {
                miss_count = glyph_ids.len() as u64;
            }
        }

        if hit_count > 0 {
            self.hits.fetch_add(hit_count, Ordering::Relaxed);
        }

        if miss_count == 0 {
            return results
                .into_iter()
                .map(|entry| entry.expect("all glyphs were cache hits"))
                .collect();
        }

        self.misses.fetch_add(miss_count, Ordering::Relaxed);

        // Extract each missing unique glyph ID once outside the write lock.
        let mut newly_extracted: HashMap<u16, CachedGlyphOutline> = HashMap::new();
        for (slot, &id) in results.iter_mut().zip(glyph_ids) {
            if slot.is_none() {
                let outline = newly_extracted
                    .entry(id)
                    .or_insert_with(|| extract_normalized_glyph(font, id))
                    .clone();
                *slot = Some(outline);
            }
        }

        {
            let mut guard = self.entries.write().expect("glyph cache lock poisoned");
            if self.entry_count.load(Ordering::Relaxed) + newly_extracted.len() > self.max_entries {
                guard.clear();
                self.entry_count.store(0, Ordering::Relaxed);
            }
            let font_map = guard.entry(font.clone()).or_default();
            let mut inserted = 0usize;
            for (id, outline) in newly_extracted {
                if font_map.insert(id, outline).is_none() {
                    inserted += 1;
                }
            }
            if inserted > 0 {
                self.entry_count.fetch_add(inserted, Ordering::Relaxed);
            }
        }

        results
            .into_iter()
            .map(|entry| entry.expect("all missing glyphs were populated"))
            .collect()
    }
}

fn extract_normalized_glyph(font: &FontInstance, glyph_id: u16) -> CachedGlyphOutline {
    let gid = GlyphId(glyph_id);
    if !should_outline(font, gid) {
        return CachedGlyphOutline::ColorGlyph;
    }

    let inv_upem = 1.0 / font.units_per_em();
    let mut builder = NormalizedGlyphBuilder::new(inv_upem);
    if font.ttf().outline_glyph(gid, &mut builder).is_none() {
        return CachedGlyphOutline::Empty;
    }
    let path = builder.finish();
    if path.is_empty() {
        CachedGlyphOutline::Empty
    } else {
        CachedGlyphOutline::Outline(Arc::from(path.vpoints()))
    }
}

struct NormalizedGlyphBuilder {
    scale: f64,
    path: PathBuilder,
}

impl NormalizedGlyphBuilder {
    fn new(scale: f64) -> Self {
        Self {
            scale,
            path: PathBuilder::new(),
        }
    }

    fn finish(self) -> PathBuilder {
        self.path
    }

    #[inline]
    fn point(&self, x: f32, y: f32) -> DVec3 {
        DVec3::new(x as f64 * self.scale, y as f64 * self.scale, 0.0)
    }
}

impl OutlineBuilder for NormalizedGlyphBuilder {
    fn move_to(&mut self, x: f32, y: f32) {
        self.path.move_to(self.point(x, y));
    }

    fn line_to(&mut self, x: f32, y: f32) {
        self.path.line_to(self.point(x, y));
    }

    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        self.path.quad_to(self.point(x1, y1), self.point(x, y));
    }

    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        self.path
            .cubic_to(self.point(x1, y1), self.point(x2, y2), self.point(x, y));
    }

    fn close(&mut self) {
        self.path.close_path();
    }
}
