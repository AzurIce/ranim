//! Lightweight CPU timing spans, mirroring [`crate::upload_probe`] and the
//! GPU timer scopes: leaf-level named spans recorded into a thread-local
//! buffer, drained once per frame by the consumer (the preview profiler
//! panel).
//!
//! Spans are always recorded (a span costs two `Instant::now` reads, ~50ns)
//! and are **leaf-level only** — never nest them, so the frame total is the
//! sum of all spans without double counting. If nobody drains the buffer
//! (e.g. the CLI render worker thread), it self-clears at a span cap so
//! memory stays bounded.

use std::cell::RefCell;
use web_time::Instant;

/// Upper bound on buffered spans; exceeding it clears the buffer (the
/// consumer is expected to drain every frame).
const MAX_SPANS: usize = 256;

thread_local! {
    static SPANS: RefCell<Vec<SpanTiming>> = const { RefCell::new(Vec::new()) };
}

/// One measured leaf. A detail identifies work within the named stage.
#[derive(Debug, Clone, Copy)]
pub struct SpanTiming {
    /// Top-level stage shown in the profiler.
    pub label: &'static str,
    /// Optional breakdown, e.g. the exact payload type during reconciliation.
    pub detail: Option<&'static str>,
    /// Elapsed wall time in milliseconds.
    pub ms: f64,
}

/// A scoped CPU timing span. Records its timing into the thread-local
/// frame buffer when dropped.
#[must_use]
pub struct Span {
    label: &'static str,
    detail: Option<&'static str>,
    start: Instant,
}

impl Span {
    /// Attribute this leaf to a detail within its stage, using the same timer.
    pub fn with_detail(mut self, detail: &'static str) -> Self {
        self.detail = Some(detail);
        self
    }
}

impl Drop for Span {
    fn drop(&mut self) {
        let ms = self.start.elapsed().as_secs_f64() * 1e3;
        SPANS.with(|spans| {
            let mut spans = spans.borrow_mut();
            if spans.len() >= MAX_SPANS {
                spans.clear();
            }
            spans.push(SpanTiming {
                label: self.label,
                detail: self.detail,
                ms,
            });
        });
    }
}

/// Start a named leaf-level CPU span (records on scope exit):
///
/// ```ignore
/// let _span = cpu_probe::span("my_stage");
/// do_work();
/// ```
pub fn span(label: &'static str) -> Span {
    Span {
        label,
        detail: None,
        start: Instant::now(),
    }
}

/// Drain the spans recorded on this thread since the last call.
pub fn take_frame() -> Vec<SpanTiming> {
    SPANS.with(|spans| std::mem::take(&mut *spans.borrow_mut()))
}
