//! Output pipeline: the single choke point (PRD G4). Every fetched document
//! is assembled into a RetrievedDoc and passed through the configured filter
//! chain before any byte reaches the caller. See ARCHITECTURE.md "Output
//! pipeline". Filters fail closed (filters.rs).

use std::time::SystemTime;

use crate::config::Config;
use crate::fetch::FetchReport;
use crate::filters::{self, ContentFilter, FilterOutcome};

/// One host the egress proxy was asked to reach during this fetch.
#[derive(Debug, Clone)]
pub struct HostContact {
    pub host: String,
    pub port: u16,
    pub allowed: bool,
    pub detail: String,
}

/// A fully retrieved document, pre-filter. `markdown` is UNTRUSTED content.
#[derive(Debug, Clone)]
pub struct RetrievedDoc {
    pub requested_url: String,
    pub final_url: Option<String>,
    pub title: Option<String>,
    pub http_status: Option<u16>,
    pub markdown: String,
    pub truncated: bool,
    pub timed_out: bool,
    pub elapsed_ms: u128,
    pub exit_code: Option<i32>,
    pub hosts_contacted: Vec<HostContact>,
    /// Obscura's own diagnostic stderr (errors/warnings), meta line already
    /// stripped by the driver. Surfaced to the operator and available to
    /// filters as fetch signal — never mixed into `markdown`.
    pub obscura_stderr: String,
    /// Surfaced in the MCP metadata block (mcp.rs); not shown in CLI output.
    #[allow(dead_code)]
    pub fetched_at: SystemTime,
}

impl RetrievedDoc {
    pub fn bytes(&self) -> usize { self.markdown.len() }
}

/// Assemble a RetrievedDoc from a completed fetch. `markdown` is decoded
/// lossily from the captured bytes (already byte-capped by the driver).
pub fn assemble(requested_url: &str, report: FetchReport) -> RetrievedDoc {
    let markdown = String::from_utf8_lossy(&report.markdown).into_owned();
    let hosts_contacted = report.contacted.iter().map(|c| HostContact {
        host: c.host.clone(), port: c.port, allowed: c.allowed, detail: c.detail.clone(),
    }).collect();
    RetrievedDoc {
        requested_url: requested_url.to_string(),
        final_url: report.final_url,
        title: report.title,
        http_status: report.http_status,
        markdown,
        truncated: report.truncated,
        timed_out: report.timed_out,
        elapsed_ms: report.elapsed.as_millis(),
        exit_code: report.exit_code,
        hosts_contacted,
        obscura_stderr: report.stderr,
        fetched_at: SystemTime::now(),
    }
}

/// Run the full pipeline: assemble → build the configured filter chain →
/// run it. An unknown filter name is a fail-closed error (Err), NOT a
/// silent skip. Returns the filter outcome (Delivered or Blocked).
pub fn process(requested_url: &str, report: FetchReport, config: &Config) -> Result<FilterOutcome, String> {
    let doc = assemble(requested_url, report);
    let chain: Vec<Box<dyn ContentFilter>> = filters::build_chain(&config.filters.chain)?;
    Ok(filters::run_chain(doc, &chain))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::proxy::ContactRecord;
    use std::time::Duration;

    /// Build a FetchReport by hand for pipeline tests — no subprocess.
    fn sample_report() -> FetchReport {
        FetchReport {
            markdown: b"# Hello\nworld".to_vec(),
            truncated: false,
            timed_out: false,
            elapsed: Duration::from_millis(123),
            exit_code: Some(0),
            contacted: vec![ContactRecord {
                host: "example.com".to_string(),
                port: 443,
                allowed: true,
                detail: "ok".to_string(),
            }],
            stderr: String::new(),
            final_url: Some("https://example.com/".to_string()),
            title: Some("Example".to_string()),
            http_status: Some(200),
        }
    }

    #[test]
    fn assemble_maps_fields_correctly() {
        let doc = assemble("https://example.com/", sample_report());
        assert_eq!(doc.requested_url, "https://example.com/");
        assert_eq!(doc.final_url.as_deref(), Some("https://example.com/"));
        assert_eq!(doc.title.as_deref(), Some("Example"));
        assert_eq!(doc.http_status, Some(200));
        assert_eq!(doc.markdown, "# Hello\nworld");
        assert!(!doc.truncated);
        assert!(!doc.timed_out);
        assert_eq!(doc.elapsed_ms, 123);
        assert_eq!(doc.exit_code, Some(0));
        assert_eq!(doc.hosts_contacted.len(), 1);
        assert_eq!(doc.hosts_contacted[0].host, "example.com");
        assert_eq!(doc.hosts_contacted[0].port, 443);
        assert!(doc.hosts_contacted[0].allowed);
        assert_eq!(doc.bytes(), doc.markdown.len());
    }

    #[test]
    fn process_unknown_filter_fails_closed() {
        let mut config = Config::default();
        config.filters.chain = vec!["not-a-real-filter".to_string()];
        let result = process("https://example.com/", sample_report(), &config);
        assert!(result.is_err(), "unknown filter must be Err (fail closed), not a silent skip");
    }

    #[test]
    fn process_default_chain_delivers_markdown_intact() {
        let config = Config::default();
        assert_eq!(config.filters.chain, vec!["audit-log".to_string()]);
        let result = process("https://example.com/", sample_report(), &config).unwrap();
        match result {
            FilterOutcome::Delivered { doc, filters_applied } => {
                assert_eq!(doc.markdown, "# Hello\nworld");
                assert_eq!(filters_applied, vec!["audit-log".to_string()]);
            }
            FilterOutcome::Blocked { by, reason, .. } => panic!("expected Delivered, got Blocked by {by}: {reason}"),
        }
    }
}
