//! Performance and glyph-cache benchmark for `ranim-typst` and [`TypstItem`].
//!
//! Run in release mode:
//! ```bash
//! CARGO_BUILD_JOBS=8 cargo bench -p benches --bench typst_ab
//! ```

use std::{
    hint::black_box,
    sync::atomic::{AtomicU64, Ordering},
    time::Duration,
};

use criterion::{Criterion, Throughput, criterion_group, criterion_main};
use ranim_items::vitem::{
    VItem,
    typst::{TypstItem, compile_vitems, page_to_vitems},
};
use ranim_typst::{CompileOptions, TypstCompiler};

const PAGE_AUTO: &str = "#set page(width: auto, height: auto, margin: 0pt)\n";

const HOT_CELL: &str = "#set page(width: auto, height: auto, margin: 0pt)\n\
$ sum_(k=1)^n 1 / k^2 = pi^2 / 6, quad integral_0^1 x^2 dif x = 1 / 3 $\n\n\
office official waffle ffi αβγδ";

const LARGE_DOC: &str = r##"#set page(width: 320pt, height: auto, margin: 12pt)
= Typst Direct Vector Pipeline <title>

Ranim compiles Typst markup directly in memory, preserving #text(fill: rgb("#e11d48"))[colored runs] <highlight>,
ligatures such as *office*, *official*, *waffle*, and *affluent*, plus multilingual scripts like Hello 你好 αβγδ.

$ s_t = op("arg max", limits: #true)_(a in A) Q(s_t, a), quad
  integral_0^oo e^(-x^2) dif x = sqrt(pi) / 2, quad
  mat(1, 2, 3; 4, 5, 6; 7, 8, 9) $ <main_eq>

For every $n >= 1$, the partial harmonic series satisfies
$ H_n = sum_(k=1)^n 1/k = ln n + gamma + 1/(2n) - 1/(12n^2) + O(1/n^4) $.
Additional prose ensures dozens of text runs, multiple baselines, and hundreds of repeated glyphs
so the normalized `(FontInstance, GlyphId)` outline cache can amortize cubic-to-quadratic lowering
across the entire page.

$ nabla times bold(E) = - (partial bold(B)) / (partial t), quad
  nabla times bold(B) = mu_0 bold(J) + mu_0 epsilon_0 (partial bold(E)) / (partial t) $ <maxwell>
"##;

fn unique_short_cell(idx: usize, run_salt: u64) -> String {
    let vars = ["x", "y", "z", "t", "u", "v"];
    let ops = ["+", "-", "*"];
    let words = [
        "office",
        "official",
        "waffle",
        "affluent",
        "alpha",
        "你好世界",
    ];
    let v = vars[idx % vars.len()];
    let op = ops[idx % ops.len()];
    let w = words[idx % words.len()];
    let n = idx + 1;
    let m = (idx % 7) + 2;
    format!(
        "// run {run_salt} cell {idx}\n\
         {PAGE_AUTO}$ f_{n}({v}) = ({v}^{m} {op} {n}) / ({v} + {m}) + sum_(k=1)^{m} {v}^k / k! $\n\n\
         {w} ffi cell-{n} αβγ"
    )
}

fn direct_to_vitems_uncached(compiler: &TypstCompiler, source: &str) -> Vec<VItem> {
    let output = compiler
        .compile_uncached(source, CompileOptions::default())
        .expect("ranim-typst compile failed");
    output
        .document
        .pages
        .iter()
        .flat_map(page_to_vitems)
        .collect()
}

fn print_cache_report() {
    let cold_compiler = TypstCompiler::new();
    let mut cold_vitems = 0usize;
    for idx in 0..60 {
        let src = unique_short_cell(idx, 999_999);
        cold_vitems += direct_to_vitems_uncached(&cold_compiler, &src).len();
    }
    let stats_60 = cold_compiler.glyph_cache_stats();

    let pressure_compiler = TypstCompiler::new();
    let mut pressure_vitems = 0usize;
    for _ in 0..60 {
        let out = pressure_compiler.compile(HOT_CELL).unwrap();
        pressure_vitems += out.document.pages.iter().flat_map(page_to_vitems).count();
    }
    for idx in 0..60 {
        let src = unique_short_cell(idx, 888_888);
        let out = pressure_compiler.compile(&src).unwrap();
        pressure_vitems += out.document.pages.iter().flat_map(page_to_vitems).count();
    }
    let stats_120 = pressure_compiler.glyph_cache_stats();

    eprintln!(
        "\nWorkload stats: 60-cold => {cold_vitems} VItems, glyph cache hits={} misses={} entries={} (hit rate {:.1}%)",
        stats_60.hits,
        stats_60.misses,
        stats_60.entries,
        stats_60.hit_rate() * 100.0
    );
    eprintln!(
        "Workload stats: 120-pressure (60 hot + 60 cold) => {pressure_vitems} VItems, glyph cache hits={} misses={} entries={} (hit rate {:.1}%)\n",
        stats_120.hits,
        stats_120.misses,
        stats_120.entries,
        stats_120.hit_rate() * 100.0
    );
}

fn typst_ab_benches(c: &mut Criterion) {
    print_cache_report();

    // -------------------------------------------------------------------------
    // 1. Hot cache reuse: repeated compilation of HOT_CELL
    // -------------------------------------------------------------------------
    {
        let mut group = c.benchmark_group("typst_ab/1_hot_cache");
        let _ = compile_vitems(HOT_CELL).unwrap();
        let _ = TypstItem::new(HOT_CELL);

        let item_count = compile_vitems(HOT_CELL).unwrap().len() as u64;
        group.throughput(Throughput::Elements(item_count));

        group.bench_function("typst_item_hot_cache", |b| {
            b.iter(|| black_box(TypstItem::new(black_box(HOT_CELL))));
        });
        group.bench_function("ranim_typst_to_vitems", |b| {
            b.iter(|| black_box(compile_vitems(black_box(HOT_CELL)).unwrap()));
        });
        group.bench_function("ranim_typst_arc_hit_only", |b| {
            b.iter(|| black_box(ranim_typst::compile(black_box(HOT_CELL)).unwrap()));
        });
        group.finish();
    }

    // -------------------------------------------------------------------------
    // 2. 60 distinct short formulas/ligatures/CJK cold compile -> Vec<VItem>
    // -------------------------------------------------------------------------
    {
        let mut group = c.benchmark_group("typst_ab/2_cold_60_unique");
        group.sample_size(15);
        group.measurement_time(Duration::from_secs(8));
        group.throughput(Throughput::Elements(60));

        // Warm glyph cache across the 60 distinct cold compiles (realistic sustained usage).
        let glyph_cached_compiler = TypstCompiler::new();
        for idx in 0..60 {
            let _ = direct_to_vitems_uncached(&glyph_cached_compiler, &unique_short_cell(idx, 0));
        }
        let cached_salt = AtomicU64::new(10_000);
        group.bench_function("ranim_typst_glyph_cached", |b| {
            b.iter(|| {
                let salt = cached_salt.fetch_add(1, Ordering::Relaxed);
                let mut total = 0usize;
                for idx in 0..60 {
                    let src = unique_short_cell(idx, salt);
                    total += direct_to_vitems_uncached(&glyph_cached_compiler, &src).len();
                }
                black_box(total)
            });
        });

        // Fresh glyph cache cleared at the start of every 60-item batch.
        let fresh_batch_compiler = TypstCompiler::new();
        let fresh_salt = AtomicU64::new(20_000);
        group.bench_function("ranim_typst_cold_start_batch", |b| {
            b.iter(|| {
                fresh_batch_compiler.clear_glyph_cache();
                let salt = fresh_salt.fetch_add(1, Ordering::Relaxed);
                let mut total = 0usize;
                for idx in 0..60 {
                    let src = unique_short_cell(idx, salt);
                    total += direct_to_vitems_uncached(&fresh_batch_compiler, &src).len();
                }
                black_box(total)
            });
        });

        // Glyph cache explicitly disabled (isolates glyph outline cache contribution).
        let no_glyph_cache_compiler = TypstCompiler::new();
        no_glyph_cache_compiler.set_glyph_cache_enabled(false);
        let uncached_salt = AtomicU64::new(30_000);
        group.bench_function("ranim_typst_no_glyph_cache", |b| {
            b.iter(|| {
                let salt = uncached_salt.fetch_add(1, Ordering::Relaxed);
                let mut total = 0usize;
                for idx in 0..60 {
                    let src = unique_short_cell(idx, salt);
                    total += direct_to_vitems_uncached(&no_glyph_cache_compiler, &src).len();
                }
                black_box(total)
            });
        });

        group.finish();
    }

    // -------------------------------------------------------------------------
    // 3. Mixed pressure (60 hot + 60 cold = 120 cells)
    // -------------------------------------------------------------------------
    {
        let mut group = c.benchmark_group("typst_ab/3_mixed_pressure_120");
        group.sample_size(15);
        group.measurement_time(Duration::from_secs(8));
        group.throughput(Throughput::Elements(120));

        let compiler = TypstCompiler::new();
        let _ = compiler.compile(HOT_CELL).unwrap();
        let direct_salt = AtomicU64::new(50_000);
        group.bench_function("ranim_typst_to_vitems", |b| {
            b.iter(|| {
                let salt = direct_salt.fetch_add(1, Ordering::Relaxed);
                let mut out = Vec::with_capacity(4096);
                for _ in 0..60 {
                    let doc = compiler.compile(HOT_CELL).unwrap();
                    out.extend(doc.document.pages.iter().flat_map(page_to_vitems));
                }
                for idx in 0..60 {
                    let src = unique_short_cell(idx, salt);
                    let doc = compiler.compile(&src).unwrap();
                    out.extend(doc.document.pages.iter().flat_map(page_to_vitems));
                }
                black_box(out.len())
            });
        });

        group.finish();
    }

    // -------------------------------------------------------------------------
    // 4. Single large document (multi-line paragraphs + dense math, cold compile)
    // -------------------------------------------------------------------------
    {
        let mut group = c.benchmark_group("typst_ab/4_large_document_cold");
        group.sample_size(20);
        group.measurement_time(Duration::from_secs(6));

        let doc_vitems = compile_vitems(LARGE_DOC).unwrap().len() as u64;
        group.throughput(Throughput::Elements(doc_vitems));

        let cached_compiler = TypstCompiler::new();
        let _ = direct_to_vitems_uncached(&cached_compiler, LARGE_DOC);
        let cached_salt = AtomicU64::new(70_000);
        group.bench_function("ranim_typst_glyph_cached", |b| {
            b.iter(|| {
                let salt = cached_salt.fetch_add(1, Ordering::Relaxed);
                let src = format!("// doc run {salt}\n{LARGE_DOC}");
                black_box(direct_to_vitems_uncached(&cached_compiler, &src).len())
            });
        });

        let no_glyph_compiler = TypstCompiler::new();
        no_glyph_compiler.set_glyph_cache_enabled(false);
        let uncached_salt = AtomicU64::new(80_000);
        group.bench_function("ranim_typst_no_glyph_cache", |b| {
            b.iter(|| {
                let salt = uncached_salt.fetch_add(1, Ordering::Relaxed);
                let src = format!("// doc run {salt}\n{LARGE_DOC}");
                black_box(direct_to_vitems_uncached(&no_glyph_compiler, &src).len())
            });
        });

        group.finish();
    }
}

criterion_group! {
    name = benches;
    config = Criterion::default();
    targets = typst_ab_benches
}
criterion_main!(benches);
