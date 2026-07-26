//! End-to-end fetch orchestration: the seam where policy, the egress proxy,
//! and the subprocess driver compose. See ARCHITECTURE.md "Fetch Sequence".
//!
//! Order is deliberate and fail-closed: the URL is policy-checked up front
//! (cheap reject before spawning anything), then the proxy is started
//! carrying this fetch's policy so every host obscura actually reaches —
//! page, redirect, or subresource — is re-checked at connect time against
//! resolved IPs. The pre-check is an early-out; the proxy is the real
//! enforcement point.

use std::path::Path;
use std::time::Duration;

use crate::config::LoadedConfig;
use crate::driver::{self, DriverConfig};
use crate::policy::{self, Verdict};
use crate::proxy::{ContactRecord, EgressProxy, ProxyPolicy};
use crate::urlparse;

/// Wall-clock grace beyond obscura's own `--timeout` before the driver hard
/// kills it — covers the case where obscura's internal deadline fails.
const KILL_GRACE: Duration = Duration::from_secs(5);

pub struct FetchReport {
    pub markdown: Vec<u8>,
    pub truncated: bool,
    pub timed_out: bool,
    pub elapsed: Duration,
    pub exit_code: Option<i32>,
    pub contacted: Vec<ContactRecord>,
    pub stderr: String,
    pub final_url: Option<String>,
    pub title: Option<String>,
    pub http_status: Option<u16>,
}

pub enum FetchError {
    /// Policy refused the URL before any network activity (includes a broken
    /// config, which `policy::evaluate` renders as a deny).
    Denied { rule: &'static str, reason: String },
    ObscuraMissing(std::path::PathBuf),
    Proxy(std::io::Error),
    Driver(std::io::Error),
}

impl std::fmt::Display for FetchError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            FetchError::Denied { rule, reason } => write!(f, "denied [{rule}]: {reason}"),
            FetchError::ObscuraMissing(p) => write!(f, "obscura binary not found at {}", p.display()),
            FetchError::Proxy(e) => write!(f, "egress proxy failed to start: {e}"),
            FetchError::Driver(e) => write!(f, "obscura subprocess failed: {e}"),
        }
    }
}

pub fn run_fetch(loaded: &LoadedConfig, url: &str, obscura_bin: &Path, timeout_override_s: Option<u32>) -> Result<FetchReport, FetchError> {
    // 1. Pre-flight policy check. A Broken config denies here (fail closed)
    //    before we touch the network or spawn a subprocess.
    match policy::evaluate(loaded, url) {
        Verdict::Allow => {}
        Verdict::Deny { rule, reason } => return Err(FetchError::Denied { rule, reason }),
    }

    // evaluate() returned Allow, so the config is Loaded/Defaults (not
    // Broken) and the URL parsed — both re-derived here without unwrap risk.
    let config = match loaded {
        LoadedConfig::Loaded { config, .. } => config,
        LoadedConfig::Defaults(config) => config,
        LoadedConfig::Broken { source, error } => {
            return Err(FetchError::Denied {
                rule: "policy.config-broken",
                reason: format!("config at {} is broken: {error}", source.display()),
            });
        }
    };
    let page_host = match urlparse::parse(url) {
        Ok(p) => p.host,
        Err(e) => {
            return Err(FetchError::Denied {
                rule: "policy.url-parse",
                reason: format!("could not parse url: {}", e.0),
            });
        }
    };

    if !obscura_bin.is_file() {
        return Err(FetchError::ObscuraMissing(obscura_bin.to_path_buf()));
    }

    // 2. Start the per-fetch egress proxy carrying this fetch's policy. The
    //    page host doubles as the page-origin-lock anchor for strict mode.
    let proxy_policy = ProxyPolicy {
        policy: config.policy.clone(),
        subresources: config.browser.subresources,
        page_host,
    };
    let proxy = EgressProxy::start(proxy_policy).map_err(FetchError::Proxy)?;
    let proxy_addr = proxy.local_addr();

    // 3. Drive obscura through the proxy under the configured limits. An
    //    override may only ever shrink the effective timeout, never extend
    //    it past the configured ceiling — clamp(1, ceiling) enforces that.
    let timeout_s = timeout_override_s
        .map(|t| t.clamp(1, config.limits.fetch_timeout_s))
        .unwrap_or(config.limits.fetch_timeout_s);
    let dcfg = DriverConfig {
        obscura_bin: obscura_bin.to_path_buf(),
        url: url.to_string(),
        proxy_addr,
        timeout_s,
        grace: KILL_GRACE,
        max_response_bytes: config.limits.max_response_bytes,
        js_heap_mb: config.limits.js_heap_mb,
        stealth: config.browser.stealth,
        user_agent: config.browser.user_agent.clone(),
        storage_root: std::env::temp_dir(),
    };
    let out = driver::run(&dcfg).map_err(FetchError::Driver)?;

    // Snapshot the audit log before tearing the proxy down.
    let contacted = proxy.contacted();
    proxy.shutdown();

    Ok(FetchReport {
        markdown: out.markdown,
        truncated: out.truncated,
        timed_out: out.timed_out,
        elapsed: out.elapsed,
        exit_code: out.exit_code,
        contacted,
        stderr: out.stderr,
        final_url: out.final_url,
        title: out.title,
        http_status: out.http_status,
    })
}
