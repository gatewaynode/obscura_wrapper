//! Content filters: the extensible choke-point stage. Filters run in the
//! configured order over a RetrievedDoc. Semantics (ARCHITECTURE.md):
//!   Pass            -> continue unchanged
//!   Modified(s)     -> replace markdown, continue
//!   Block { reason} -> stop, the fetch is refused (fail closed)
//! A filter that PANICS is treated as Block (fail closed) — a broken filter
//! must never fail open and leak unfiltered content. The future
//! injection-defense filter implements this same trait; no re-architecture.

use crate::pipeline::RetrievedDoc;

// Modified/Block are the extensibility contract for future filters (e.g. the
// injection defense); no built-in filter constructs them yet, so allow the
// unused-variant warning rather than fake a construction site.
#[allow(dead_code)]
pub enum FilterResult {
    Pass,
    Modified(String),
    Block { reason: String },
}

pub trait ContentFilter: Send + Sync {
    fn name(&self) -> &'static str;
    fn apply(&self, doc: &RetrievedDoc) -> FilterResult;
}

pub enum FilterOutcome {
    Delivered { doc: RetrievedDoc, filters_applied: Vec<String> },
    Blocked { by: String, reason: String, filters_applied: Vec<String> },
}

/// Run the chain in order. Block (or a panicking filter) short-circuits and
/// fails closed. `filters_applied` lists every filter that ran, in order.
pub fn run_chain(mut doc: RetrievedDoc, filters: &[Box<dyn ContentFilter>]) -> FilterOutcome {
    let mut applied = Vec::new();
    for f in filters {
        let name = f.name().to_string();
        applied.push(name.clone());
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| f.apply(&doc)));
        match result {
            Ok(FilterResult::Pass) => {}
            Ok(FilterResult::Modified(s)) => { doc.markdown = s; }
            Ok(FilterResult::Block { reason }) => {
                return FilterOutcome::Blocked { by: name, reason, filters_applied: applied };
            }
            Err(_) => {
                return FilterOutcome::Blocked { by: name, reason: "filter panicked (fail-closed)".to_string(), filters_applied: applied };
            }
        }
    }
    FilterOutcome::Delivered { doc, filters_applied: applied }
}

/// Build the filter chain from config names. Unknown name => Err (fail
/// closed: a misconfigured chain refuses fetches, never silently drops a
/// filter). Empty chain is legal (no filtering configured).
pub fn build_chain(names: &[String]) -> Result<Vec<Box<dyn ContentFilter>>, String> {
    let mut chain: Vec<Box<dyn ContentFilter>> = Vec::new();
    for name in names {
        match name.as_str() {
            "audit-log" => chain.push(Box::new(AuditLogFilter)),
            other => return Err(format!("unknown filter {other:?} in filters.chain")),
        }
    }
    Ok(chain)
}

/// Records a one-line audit summary per fetch to stderr and passes content
/// through untouched. Proves the choke point sees 100% of content (G4) and
/// is the template the injection-defense filter will follow.
pub struct AuditLogFilter;

impl ContentFilter for AuditLogFilter {
    fn name(&self) -> &'static str { "audit-log" }
    fn apply(&self, doc: &RetrievedDoc) -> FilterResult {
        eprintln!(
            "[filter:audit-log] url={} final_url={:?} status={:?} bytes={} elapsed_ms={} hosts={} truncated={}",
            doc.requested_url, doc.final_url, doc.http_status, doc.bytes(),
            doc.elapsed_ms, doc.hosts_contacted.len(), doc.truncated,
        );
        FilterResult::Pass
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};
    use std::time::SystemTime;

    /// Minimal RetrievedDoc for filter-chain tests — no fetch/subprocess.
    fn test_doc(markdown: &str) -> RetrievedDoc {
        RetrievedDoc {
            requested_url: "https://example.com/".to_string(),
            final_url: Some("https://example.com/".to_string()),
            title: None,
            http_status: Some(200),
            markdown: markdown.to_string(),
            truncated: false,
            timed_out: false,
            elapsed_ms: 10,
            exit_code: Some(0),
            hosts_contacted: Vec::new(),
            obscura_stderr: String::new(),
            fetched_at: SystemTime::now(),
        }
    }

    /// Clones doc.markdown into a shared cell and passes through unchanged —
    /// proves the choke point actually saw the content, byte for byte.
    struct RecordingFilter {
        name: &'static str,
        seen: Arc<Mutex<Option<String>>>,
    }

    impl ContentFilter for RecordingFilter {
        fn name(&self) -> &'static str { self.name }
        fn apply(&self, doc: &RetrievedDoc) -> FilterResult {
            *self.seen.lock().unwrap() = Some(doc.markdown.clone());
            FilterResult::Pass
        }
    }

    struct BlockingFilter;
    impl ContentFilter for BlockingFilter {
        fn name(&self) -> &'static str { "blocking" }
        fn apply(&self, _doc: &RetrievedDoc) -> FilterResult {
            FilterResult::Block { reason: "test block".to_string() }
        }
    }

    struct PanicFilter;
    impl ContentFilter for PanicFilter {
        fn name(&self) -> &'static str { "panicky" }
        fn apply(&self, _doc: &RetrievedDoc) -> FilterResult {
            panic!("simulated broken filter");
        }
    }

    struct ModifyFilter(&'static str);
    impl ContentFilter for ModifyFilter {
        fn name(&self) -> &'static str { "modifier" }
        fn apply(&self, _doc: &RetrievedDoc) -> FilterResult {
            FilterResult::Modified(self.0.to_string())
        }
    }

    #[test]
    fn choke_point_sees_full_markdown() {
        let seen = Arc::new(Mutex::new(None));
        let recorder = RecordingFilter { name: "recording", seen: Arc::clone(&seen) };
        let doc = test_doc("full untrusted content, 100% of it");
        let chain: Vec<Box<dyn ContentFilter>> = vec![Box::new(recorder)];

        let outcome = run_chain(doc, &chain);

        assert_eq!(seen.lock().unwrap().as_deref(), Some("full untrusted content, 100% of it"));
        match outcome {
            FilterOutcome::Delivered { doc, filters_applied } => {
                assert_eq!(doc.markdown, "full untrusted content, 100% of it");
                assert_eq!(filters_applied, vec!["recording".to_string()]);
            }
            FilterOutcome::Blocked { by, reason, .. } => panic!("expected Delivered, got Blocked by {by}: {reason}"),
        }
    }

    #[test]
    fn block_short_circuits_remaining_filters() {
        let seen1 = Arc::new(Mutex::new(None));
        let seen2 = Arc::new(Mutex::new(None));
        let chain: Vec<Box<dyn ContentFilter>> = vec![
            Box::new(RecordingFilter { name: "recording", seen: Arc::clone(&seen1) }),
            Box::new(BlockingFilter),
            Box::new(RecordingFilter { name: "recording2", seen: Arc::clone(&seen2) }),
        ];
        let doc = test_doc("content");

        let outcome = run_chain(doc, &chain);

        assert!(seen1.lock().unwrap().is_some(), "first filter should have run");
        assert!(seen2.lock().unwrap().is_none(), "third filter must never run after a block");
        match outcome {
            FilterOutcome::Blocked { by, filters_applied, .. } => {
                assert_eq!(by, "blocking");
                assert_eq!(filters_applied, vec!["recording".to_string(), "blocking".to_string()]);
            }
            FilterOutcome::Delivered { .. } => panic!("expected Blocked"),
        }
    }

    #[test]
    fn panic_becomes_block_fail_closed() {
        // Silence the default panic-to-stderr noise for this expected panic.
        let prev_hook = std::panic::take_hook();
        std::panic::set_hook(Box::new(|_| {}));

        let chain: Vec<Box<dyn ContentFilter>> = vec![Box::new(PanicFilter)];
        let doc = test_doc("content");
        let outcome = run_chain(doc, &chain);

        std::panic::set_hook(prev_hook);

        match outcome {
            FilterOutcome::Blocked { by, reason, .. } => {
                assert_eq!(by, "panicky");
                assert!(reason.contains("panic"), "reason should mention panic: {reason}");
            }
            FilterOutcome::Delivered { .. } => panic!("a panicking filter must fail closed (Block), not Delivered"),
        }
    }

    #[test]
    fn modified_chains_into_next_filter() {
        let seen = Arc::new(Mutex::new(None));
        let chain: Vec<Box<dyn ContentFilter>> = vec![
            Box::new(ModifyFilter("X")),
            Box::new(RecordingFilter { name: "recording", seen: Arc::clone(&seen) }),
        ];
        let doc = test_doc("original");

        let outcome = run_chain(doc, &chain);

        assert_eq!(seen.lock().unwrap().as_deref(), Some("X"), "second filter must see the modified content");
        match outcome {
            FilterOutcome::Delivered { doc, .. } => assert_eq!(doc.markdown, "X"),
            FilterOutcome::Blocked { by, reason, .. } => panic!("expected Delivered, got Blocked by {by}: {reason}"),
        }
    }

    #[test]
    fn build_chain_known_unknown_and_empty() {
        assert!(build_chain(&["audit-log".to_string()]).is_ok());
        assert!(build_chain(&["nope".to_string()]).is_err());
        let empty = build_chain(&[]).unwrap();
        assert!(empty.is_empty());
    }

    #[test]
    fn empty_chain_delivers_unchanged() {
        let chain: Vec<Box<dyn ContentFilter>> = Vec::new();
        let doc = test_doc("unchanged content");
        let outcome = run_chain(doc, &chain);
        match outcome {
            FilterOutcome::Delivered { doc, filters_applied } => {
                assert_eq!(doc.markdown, "unchanged content");
                assert!(filters_applied.is_empty());
            }
            FilterOutcome::Blocked { by, reason, .. } => panic!("expected Delivered, got Blocked by {by}: {reason}"),
        }
    }
}
