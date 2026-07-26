//! MCP (Model Context Protocol) stdio server: the model's ONLY path to fetch
//! web content once the plugin hook denies WebFetch. Must fail closed and
//! must NEVER return a silent empty result on denial — every refusal (policy
//! deny, filter block, operational error) comes back as a non-empty,
//! isError:true tool result the model can see and act on.
//!
//! Replaces the retired Python spike (plugin/mcp_stub/server.py); the
//! JSON-RPC method set and result shapes intentionally match it.
//!
//! Layered so the protocol logic is unit-testable without a subprocess or
//! network: `FetchService` is the seam. `WrapperFetchService` is the real
//! implementation (config -> policy -> proxy -> driver -> filter chain, via
//! fetch.rs/pipeline.rs — the same choke point the CLI `fetch` subcommand
//! uses). `handle_message` is pure and takes any `&dyn FetchService`.

use serde_json::{json, Value};

use crate::config::{self, LoadedConfig};
use crate::fetch::{self, FetchError};
use crate::filters::FilterOutcome;
use crate::pipeline;

pub const PROTOCOL_VERSION_DEFAULT: &str = "2025-06-18";
pub const SERVER_NAME: &str = "obscura";
pub const SERVER_VERSION: &str = "0.1.0";

// ---------------------------------------------------------------------
// Fetch service seam
// ---------------------------------------------------------------------

/// What a fetch attempt yields, already reduced from policy + pipeline +
/// filters into the shapes the MCP tool must render. Every non-Delivered
/// variant carries a human-readable reason — there is no variant that maps
/// to an empty tool result.
pub enum FetchOutcome {
    Delivered { metadata: String, markdown: String },
    /// Policy refusal, including a broken config (fail closed).
    Denied { rule: String, reason: String },
    /// A content filter in the chain blocked delivery.
    Blocked { by: String, reason: String },
    /// Operational failure: obscura binary missing, proxy/driver error, or a
    /// misconfigured filter chain.
    Error { message: String },
}

/// Indirection so the protocol layer (`handle_message`) is unit-testable
/// without a subprocess or network.
pub trait FetchService: Send + Sync {
    fn fetch(&self, url: &str, timeout_s: Option<u32>) -> FetchOutcome;
}

/// The real fetch service: loads config fresh on every call (so edits to
/// guardrails.toml take effect without restarting the server, and a config
/// that becomes broken fails the very next fetch closed) and drives the
/// same fetch -> pipeline -> filter chain the CLI `fetch` subcommand uses.
pub struct WrapperFetchService {
    pub explicit_config: Option<std::path::PathBuf>,
    pub obscura_bin: std::path::PathBuf,
}

impl FetchService for WrapperFetchService {
    fn fetch(&self, url: &str, timeout_s: Option<u32>) -> FetchOutcome {
        let loaded = match &self.explicit_config {
            Some(p) => config::load_explicit(p),
            None => config::load(),
        };

        let report = match fetch::run_fetch(&loaded, url, &self.obscura_bin, timeout_s) {
            Ok(report) => report,
            Err(FetchError::Denied { rule, reason }) => {
                return FetchOutcome::Denied { rule: rule.to_string(), reason };
            }
            Err(other) => return FetchOutcome::Error { message: other.to_string() },
        };

        // run_fetch only returns Ok when the config resolved to something
        // non-Broken; handled defensively here too (fail closed) rather
        // than assumed, matching main.rs's own effective_config() guard.
        let config = match &loaded {
            LoadedConfig::Loaded { config, .. } => config,
            LoadedConfig::Defaults(config) => config,
            LoadedConfig::Broken { source, error } => {
                return FetchOutcome::Denied {
                    rule: "policy.config-broken".to_string(),
                    reason: format!("config at {} is broken: {error}", source.display()),
                };
            }
        };

        // The single choke point (PRD G4): every byte of markdown passes
        // through the filter chain before it can reach the model.
        match pipeline::process(url, report, config) {
            Err(build_err) => FetchOutcome::Error { message: format!("filter chain misconfigured: {build_err}") },
            Ok(FilterOutcome::Blocked { by, reason, .. }) => FetchOutcome::Blocked { by, reason },
            Ok(FilterOutcome::Delivered { doc, filters_applied }) => {
                let metadata = render_metadata(url, &doc, &filters_applied);
                FetchOutcome::Delivered { metadata, markdown: doc.markdown }
            }
        }
    }
}

/// Render the metadata block prefixed to every delivered result — compact,
/// clearly separated from the untrusted markdown by the `---` join in
/// `handle_tools_call`.
fn render_metadata(url: &str, doc: &pipeline::RetrievedDoc, filters_applied: &[String]) -> String {
    let final_url = doc.final_url.as_deref().unwrap_or("unknown");
    let title = doc.title.as_deref().unwrap_or("");
    let http_status = doc.http_status.map(|s| s.to_string()).unwrap_or_else(|| "unknown".to_string());
    let filters = filters_applied.join(", ");
    let hosts = doc
        .hosts_contacted
        .iter()
        .map(|c| format!("{}:{} [{}]", c.host, c.port, if c.allowed { "allow" } else { "deny" }))
        .collect::<Vec<_>>()
        .join(", ");
    format!(
        "obscura-wrapper fetch metadata:\n  \
         requested_url: {url}\n  \
         final_url: {final_url}\n  \
         title: {title}\n  \
         http_status: {http_status}\n  \
         bytes: {}\n  \
         elapsed_ms: {}\n  \
         truncated: {}\n  \
         filters_applied: {filters}\n  \
         hosts_contacted: {hosts}",
        doc.bytes(),
        doc.elapsed_ms,
        doc.truncated,
    )
}

// ---------------------------------------------------------------------
// Protocol layer (pure — no I/O, fully unit-testable)
// ---------------------------------------------------------------------

fn fetch_tool_def() -> Value {
    json!({
        "name": "fetch",
        "description": "Fetch a web page as markdown via the Obscura headless browser, under enforced guardrails.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "url": { "type": "string", "description": "http(s) URL to fetch" },
                "timeout_s": { "type": "integer", "description": "per-fetch timeout override, clamped to the configured maximum" },
                "selector": { "type": "string", "description": "CSS selector (unsupported in v0)" }
            },
            "required": ["url"]
        }
    })
}

fn make_result(id: &Value, result: Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "result": result })
}

fn make_error(id: &Value, code: i64, message: String) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } })
}

/// A tool RESULT (not a JSON-RPC error) carrying `isError`. Tool-level
/// failures — denial, block, bad arguments — are results the model sees in
/// its normal tool-response flow, matching the retired Python stub. Only
/// protocol-level failures (unknown method) use the JSON-RPC `error` object.
fn text_result(id: &Value, text: String, is_error: bool) -> Value {
    make_result(id, json!({ "content": [{ "type": "text", "text": text }], "isError": is_error }))
}

fn handle_initialize(id: &Value, params: Option<&Value>) -> Value {
    let protocol_version = params
        .and_then(|p| p.get("protocolVersion"))
        .and_then(Value::as_str)
        .unwrap_or(PROTOCOL_VERSION_DEFAULT);
    make_result(
        id,
        json!({
            "protocolVersion": protocol_version,
            "capabilities": { "tools": {} },
            "serverInfo": { "name": SERVER_NAME, "version": SERVER_VERSION }
        }),
    )
}

fn handle_tools_list(id: &Value) -> Value {
    make_result(id, json!({ "tools": [fetch_tool_def()] }))
}

/// Parse `timeout_s` out of the tool arguments. Absent or JSON null => None
/// (use the config default). Present and a positive integer => Some(u32),
/// saturating absurdly large values rather than overflowing. Anything else
/// (negative, zero, float, string, object) is a tool-error, never a silent
/// fallback to None — the caller asked for a specific timeout and got
/// something we can't honor.
fn parse_timeout_s(arguments: &Value) -> Result<Option<u32>, &'static str> {
    match arguments.get("timeout_s") {
        None | Some(Value::Null) => Ok(None),
        Some(v) => match v.as_i64() {
            Some(n) if n > 0 => Ok(Some(n.min(u32::MAX as i64) as u32)),
            _ => Err("timeout_s must be a positive integer"),
        },
    }
}

fn handle_tools_call(id: &Value, params: Option<&Value>, service: &dyn FetchService) -> Value {
    let empty = json!({});
    let params = params.unwrap_or(&empty);
    let name = params.get("name").and_then(Value::as_str).unwrap_or("");
    if name != "fetch" {
        return text_result(id, format!("unknown tool: {name:?}"), true);
    }

    let arguments = params.get("arguments").cloned().unwrap_or_else(|| json!({}));

    // selector is unsupported in v0 — reject before touching the fetch
    // service at all (no network activity for an argument we can't honor).
    if arguments.get("selector").is_some_and(|s| !s.is_null()) {
        return text_result(id, "selector is unsupported in v0".to_string(), true);
    }

    let Some(url) = arguments.get("url").and_then(Value::as_str) else {
        return text_result(id, "missing required argument: url".to_string(), true);
    };

    let timeout_s = match parse_timeout_s(&arguments) {
        Ok(t) => t,
        Err(msg) => return text_result(id, msg.to_string(), true),
    };

    match service.fetch(url, timeout_s) {
        FetchOutcome::Delivered { metadata, markdown } => {
            text_result(id, format!("{metadata}\n\n---\n\n{markdown}"), false)
        }
        // Fail-closed guarantee, made concrete: a denial is never an empty
        // result — the rule and reason always ride along in the text.
        FetchOutcome::Denied { rule, reason } => text_result(id, format!("denied [{rule}]: {reason}"), true),
        FetchOutcome::Blocked { by, reason } => text_result(id, format!("blocked by filter [{by}]: {reason}"), true),
        FetchOutcome::Error { message } => text_result(id, format!("fetch failed: {message}"), true),
    }
}

/// Core dispatch. Pure: no I/O, takes any `&dyn FetchService`. Returns
/// `None` for messages that get no response — notifications (no `id`), the
/// `notifications/initialized` handshake message, and unknown notifications.
pub fn handle_message(msg: &Value, service: &dyn FetchService) -> Option<Value> {
    let method = msg.get("method").and_then(Value::as_str).unwrap_or("");

    if method == "notifications/initialized" {
        return None;
    }

    // Presence of "id" is what distinguishes a request from a notification
    // per JSON-RPC 2.0; absence (not merely null) means "do not respond".
    let Some(id) = msg.get("id") else {
        return None;
    };

    match method {
        "initialize" => Some(handle_initialize(id, msg.get("params"))),
        "tools/list" => Some(handle_tools_list(id)),
        "tools/call" => Some(handle_tools_call(id, msg.get("params"), service)),
        other => Some(make_error(id, -32601, format!("Method not found: {other}"))),
    }
}

// ---------------------------------------------------------------------
// Server loop
// ---------------------------------------------------------------------

/// Read newline-delimited JSON-RPC from stdin, write responses to stdout
/// (one line each), diagnostics only to stderr. A malformed line is logged
/// and skipped, not fatal — a hostile or buggy client must not be able to
/// kill the server the model depends on for every fetch. Returns on EOF.
pub fn serve(service: &dyn FetchService) -> std::io::Result<()> {
    use std::io::{BufRead, Write};

    let stdin = std::io::stdin();
    let mut stdout = std::io::stdout();

    for line in stdin.lock().lines() {
        let line = line?;
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }

        let msg: Value = match serde_json::from_str(trimmed) {
            Ok(v) => v,
            Err(e) => {
                eprintln!("[obscura-mcp] skipping malformed line ({e}): {:.200}", trimmed);
                continue;
            }
        };

        if let Some(response) = handle_message(&msg, service) {
            writeln!(stdout, "{response}")?;
            stdout.flush()?;
        }
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Mutex;

    /// Test double that returns a preset `FetchOutcome`, rebuilt fresh on
    /// every call (`FetchOutcome` isn't `Clone`). Also records call count
    /// and the last (url, timeout_s) it was invoked with.
    struct CannedService {
        kind: CannedKind,
        calls: AtomicUsize,
        last_call: Mutex<Option<(String, Option<u32>)>>,
    }

    enum CannedKind {
        Delivered { metadata: String, markdown: String },
        Denied { rule: String, reason: String },
    }

    impl CannedService {
        fn new(kind: CannedKind) -> Self {
            CannedService { kind, calls: AtomicUsize::new(0), last_call: Mutex::new(None) }
        }
    }

    impl FetchService for CannedService {
        fn fetch(&self, url: &str, timeout_s: Option<u32>) -> FetchOutcome {
            self.calls.fetch_add(1, Ordering::SeqCst);
            *self.last_call.lock().unwrap() = Some((url.to_string(), timeout_s));
            match &self.kind {
                CannedKind::Delivered { metadata, markdown } => {
                    FetchOutcome::Delivered { metadata: metadata.clone(), markdown: markdown.clone() }
                }
                CannedKind::Denied { rule, reason } => {
                    FetchOutcome::Denied { rule: rule.clone(), reason: reason.clone() }
                }
            }
        }
    }

    /// A service that must never be called — used to prove argument
    /// validation short-circuits before any fetch is attempted.
    struct PanicService;
    impl FetchService for PanicService {
        fn fetch(&self, _url: &str, _timeout_s: Option<u32>) -> FetchOutcome {
            panic!("fetch() must not be called for this input");
        }
    }

    fn tools_call_msg(id: i64, arguments: Value) -> Value {
        json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": "tools/call",
            "params": { "name": "fetch", "arguments": arguments }
        })
    }

    #[test]
    fn initialize_reports_server_info_and_echoes_protocol_version() {
        let service = PanicService;
        let msg = json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": { "protocolVersion": "1999-01-01" } });
        let resp = handle_message(&msg, &service).unwrap();
        assert_eq!(resp["result"]["serverInfo"]["name"], "obscura");
        assert_eq!(resp["result"]["protocolVersion"], "1999-01-01");
    }

    #[test]
    fn initialize_defaults_protocol_version_when_absent() {
        let service = PanicService;
        let msg = json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize" });
        let resp = handle_message(&msg, &service).unwrap();
        assert_eq!(resp["result"]["protocolVersion"], PROTOCOL_VERSION_DEFAULT);
    }

    #[test]
    fn tools_list_reports_fetch_tool_with_required_url() {
        let service = PanicService;
        let msg = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" });
        let resp = handle_message(&msg, &service).unwrap();
        let tools = resp["result"]["tools"].as_array().unwrap();
        assert_eq!(tools.len(), 1);
        assert_eq!(tools[0]["name"], "fetch");
        let required = tools[0]["inputSchema"]["required"].as_array().unwrap();
        assert!(required.iter().any(|v| v == "url"));
    }

    #[test]
    fn notifications_initialized_gets_no_response() {
        let service = PanicService;
        let msg = json!({ "jsonrpc": "2.0", "method": "notifications/initialized" });
        assert!(handle_message(&msg, &service).is_none());
    }

    #[test]
    fn notification_without_id_gets_no_response_even_for_known_method() {
        let service = PanicService;
        let msg = json!({ "jsonrpc": "2.0", "method": "tools/list" });
        assert!(handle_message(&msg, &service).is_none());
    }

    #[test]
    fn unknown_method_with_id_is_jsonrpc_error() {
        let service = PanicService;
        let msg = json!({ "jsonrpc": "2.0", "id": 7, "method": "totally/bogus" });
        let resp = handle_message(&msg, &service).unwrap();
        assert_eq!(resp["error"]["code"], -32601);
        assert!(resp["error"]["message"].as_str().unwrap().contains("totally/bogus"));
    }

    #[test]
    fn unknown_notification_gets_no_response() {
        let service = PanicService;
        let msg = json!({ "jsonrpc": "2.0", "method": "totally/bogus" });
        assert!(handle_message(&msg, &service).is_none());
    }

    #[test]
    fn tools_call_delivered_carries_metadata_and_markdown_separated() {
        let service = CannedService::new(CannedKind::Delivered {
            metadata: "obscura-wrapper fetch metadata:\n  requested_url: x".to_string(),
            markdown: "# Hello world".to_string(),
        });
        let msg = tools_call_msg(1, json!({ "url": "https://example.com/" }));
        let resp = handle_message(&msg, &service).unwrap();
        assert_eq!(resp["result"]["isError"], false);
        let text = resp["result"]["content"][0]["text"].as_str().unwrap();
        assert!(text.contains("fetch metadata"), "missing metadata marker: {text}");
        assert!(text.contains("# Hello world"), "missing markdown body: {text}");
        assert!(text.contains("\n\n---\n\n"), "missing separator: {text}");
    }

    #[test]
    fn tools_call_denied_never_returns_silent_empty_result() {
        let service = CannedService::new(CannedKind::Denied {
            rule: "policy.private-ip".to_string(),
            reason: "10.0.0.1 is an RFC1918 private address".to_string(),
        });
        let msg = tools_call_msg(1, json!({ "url": "http://10.0.0.1/" }));
        let resp = handle_message(&msg, &service).unwrap();
        assert_eq!(resp["result"]["isError"], true);
        let text = resp["result"]["content"][0]["text"].as_str().unwrap();
        assert!(!text.is_empty(), "denial must never be a silent empty result");
        assert!(text.contains("denied [policy.private-ip]"), "text: {text}");
    }

    #[test]
    fn tools_call_selector_is_rejected_without_calling_service() {
        let service = PanicService;
        let msg = tools_call_msg(1, json!({ "url": "https://example.com/", "selector": "h1" }));
        let resp = handle_message(&msg, &service).unwrap();
        assert_eq!(resp["result"]["isError"], true);
        let text = resp["result"]["content"][0]["text"].as_str().unwrap();
        assert!(text.contains("selector is unsupported"), "text: {text}");
    }

    #[test]
    fn tools_call_missing_url_is_rejected_without_calling_service() {
        let service = PanicService;
        let msg = tools_call_msg(1, json!({}));
        let resp = handle_message(&msg, &service).unwrap();
        assert_eq!(resp["result"]["isError"], true);
        let text = resp["result"]["content"][0]["text"].as_str().unwrap();
        assert!(text.contains("missing required argument: url"), "text: {text}");
    }

    #[test]
    fn tools_call_unknown_tool_name_is_rejected() {
        let service = PanicService;
        let msg = json!({
            "jsonrpc": "2.0", "id": 1, "method": "tools/call",
            "params": { "name": "not-fetch", "arguments": {} }
        });
        let resp = handle_message(&msg, &service).unwrap();
        assert_eq!(resp["result"]["isError"], true);
        let text = resp["result"]["content"][0]["text"].as_str().unwrap();
        assert!(text.contains("unknown tool"), "text: {text}");
    }

    #[test]
    fn timeout_s_is_passed_through_to_the_service() {
        let service = CannedService::new(CannedKind::Delivered { metadata: "m".to_string(), markdown: "d".to_string() });
        let msg = tools_call_msg(1, json!({ "url": "https://example.com/", "timeout_s": 5 }));
        handle_message(&msg, &service).unwrap();
        let (url, timeout_s) = service.last_call.lock().unwrap().clone().unwrap();
        assert_eq!(url, "https://example.com/");
        assert_eq!(timeout_s, Some(5));
        assert_eq!(service.calls.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn timeout_s_absent_passes_none_to_the_service() {
        let service = CannedService::new(CannedKind::Delivered { metadata: "m".to_string(), markdown: "d".to_string() });
        let msg = tools_call_msg(1, json!({ "url": "https://example.com/" }));
        handle_message(&msg, &service).unwrap();
        let (_, timeout_s) = service.last_call.lock().unwrap().clone().unwrap();
        assert_eq!(timeout_s, None);
    }

    #[test]
    fn timeout_s_zero_or_negative_is_a_tool_error() {
        let service = PanicService;
        for bad in [json!(0), json!(-1), json!("nope"), json!(1.5)] {
            let msg = tools_call_msg(1, json!({ "url": "https://example.com/", "timeout_s": bad }));
            let resp = handle_message(&msg, &service).unwrap();
            assert_eq!(resp["result"]["isError"], true, "bad timeout_s should error: {bad:?}");
            let text = resp["result"]["content"][0]["text"].as_str().unwrap();
            assert!(text.contains("timeout_s must be a positive integer"), "text: {text}");
        }
    }
}
