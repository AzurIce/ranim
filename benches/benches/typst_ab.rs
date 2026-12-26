//! A/B performance and geometric/semantic consistency benchmark:
//! Legacy (`typst_svg` -> regex strip -> `SvgItem::new` (`usvg`) -> `Vec<VItem>`)
//! vs Native (`ranim-typst` in-memory collector -> `Vec<VItem>`).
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
use ranim_core::{
    anchor::Aabb,
    traits::{FillColor, StrokeColor},
};
use ranim_items::vitem::{
    VItem,
    svg::SvgItem,
    typst::{compile_vitems, page_to_vitems, typst_svg},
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

fn legacy_to_vitems(source: &str) -> Vec<VItem> {
    Vec::<VItem>::from(SvgItem::new(typst_svg(source)))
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

fn total_points(items: &[VItem]) -> usize {
    items.iter().map(|item| item.vpoints().len()).sum()
}

fn print_consistency_and_cache_report() {
    let cases: [(&str, String); 5] = [
        (
            "ligatures_en",
            format!("{PAGE_AUTO}The quick brown fox jumps over office ffi."),
        ),
        (
            "multilingual_cjk",
            format!("{PAGE_AUTO}Hello 你好 αβγ $s_t$"),
        ),
        (
            "complex_math",
            format!(
                "{PAGE_AUTO}$ s_t = op(\"arg max\", limits: #true)_(a in A) Q(s_t, a) + (integral_0^oo e^(-x^2) dif x) / sqrt(pi) + mat(1, 2; 3, 4) $"
            ),
        ),
        (
            "styled_and_labeled",
            format!(
                "{PAGE_AUTO}#text(fill: rgb(\"#ff0000\"))[Red] <hl> \
                 #box[#rect(width: 20pt, height: 10pt, fill: rgb(\"#0000ff\"), stroke: 1.5pt + rgb(\"#00aa00\"))] <box_lbl>"
            ),
        ),
        ("large_document", LARGE_DOC.to_owned()),
    ];

    eprintln!(
        "\n=== Geometric & Semantic A/B Consistency Report (legacy typst_svg+usvg vs ranim-typst) ==="
    );
    eprintln!(
        "{:<18} | {:>9} | {:>12} | {:>18} | {:>10} | {:>6} | {:>6} | {:>6} | {:>6}",
        "Case",
        "VItems L/N",
        "Points L/N",
        "Size(pt) N",
        "MaxSizeErr",
        "Color",
        "Runs",
        "Labels",
        "Glyphs"
    );
    eprintln!("{}", "-".repeat(110));

    for (name, src) in &cases {
        let legacy = legacy_to_vitems(src);
        let direct_out = ranim_typst::compile(src).expect("direct compile failed");
        let direct: Vec<VItem> = direct_out
            .document
            .pages
            .iter()
            .flat_map(page_to_vitems)
            .collect();

        let [lmin, lmax] = legacy.aabb().expect("non-empty legacy benchmark case");
        let [dmin, dmax] = direct.aabb().expect("non-empty direct benchmark case");
        let lsize = lmax - lmin;
        let dsize = dmax - dmin;
        let max_err = (lsize.x - dsize.x).abs().max((lsize.y - dsize.y).abs());

        let color_ok = legacy.len() == direct.len()
            && legacy.iter().zip(&direct).all(|(l, d)| {
                let lf = l.fill_color().components;
                let df = d.fill_color().components;
                let ls = l.stroke_color().components;
                let ds = d.stroke_color().components;
                lf.iter().zip(df).all(|(a, b)| (a - b).abs() < 0.02)
                    && ls.iter().zip(ds).all(|(a, b)| (a - b).abs() < 0.02)
            });

        let page = &direct_out.document.pages[0];
        eprintln!(
            "{:<18} | {:>4}/{:<4} | {:>5}/{:<6} | {:>8.2}x{:<8.2} | {:>10.5} | {:>6} | {:>6} | {:>6} | {:>6}",
            name,
            legacy.len(),
            direct.len(),
            total_points(&legacy),
            total_points(&direct),
            dsize.x,
            dsize.y,
            max_err,
            if color_ok { "MATCH" } else { "DIFF" },
            page.text_runs.len(),
            page.groups.len(),
            page.glyphs.len(),
        );
    }

    // Measure glyph cache stats on 60 distinct cold cells and mixed 120-cell pressure workload.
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
    print_consistency_and_cache_report();

    // -------------------------------------------------------------------------
    // 1. Hot cache reuse: repeated compilation of HOT_CELL -> Vec<VItem>
    // -------------------------------------------------------------------------
    {
        let mut group = c.benchmark_group("typst_ab/1_hot_cache");
        // Warm up both caches before timing.
        let _ = legacy_to_vitems(HOT_CELL);
        let _ = compile_vitems(HOT_CELL).unwrap();

        let item_count = compile_vitems(HOT_CELL).unwrap().len() as u64;
        group.throughput(Throughput::Elements(item_count));

        group.bench_function("legacy_svg_to_vitems", |b| {
            b.iter(|| black_box(legacy_to_vitems(black_box(HOT_CELL))));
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

        let legacy_salt = AtomicU64::new(1);
        group.bench_function("legacy_svg_to_vitems", |b| {
            b.iter(|| {
                let salt = legacy_salt.fetch_add(1, Ordering::Relaxed);
                let mut total = 0usize;
                for idx in 0..60 {
                    let src = unique_short_cell(idx, salt);
                    total += legacy_to_vitems(&src).len();
                }
                black_box(total)
            });
        });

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

        // Fresh glyph cache cleared at the start of every 60-item batch (cold glyph cache, still hits within batch).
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
    // 3. Mixed pressure (60 hot + 60 cold = 120 cells, ~2500-5000+ VItems)
    // -------------------------------------------------------------------------
    {
        let mut group = c.benchmark_group("typst_ab/3_mixed_pressure_120");
        group.sample_size(15);
        group.measurement_time(Duration::from_secs(8));
        group.throughput(Throughput::Elements(120));

        let legacy_salt = AtomicU64::new(40_000);
        let _ = legacy_to_vitems(HOT_CELL);
        group.bench_function("legacy_svg_to_vitems", |b| {
            b.iter(|| {
                let salt = legacy_salt.fetch_add(1, Ordering::Relaxed);
                let mut out = Vec::with_capacity(4096);
                for _ in 0..60 {
                    out.extend(legacy_to_vitems(HOT_CELL));
                }
                for idx in 0..60 {
                    let src = unique_short_cell(idx, salt);
                    out.extend(legacy_to_vitems(&src));
                }
                black_box(out.len())
            });
        });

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

        let legacy_salt = AtomicU64::new(60_000);
        group.bench_function("legacy_svg_to_vitems", |b| {
            b.iter(|| {
                let salt = legacy_salt.fetch_add(1, Ordering::Relaxed);
                let src = format!("// doc run {salt}\n{LARGE_DOC}");
                black_box(legacy_to_vitems(&src).len())
            });
        });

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
