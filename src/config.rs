//! guardrails.toml schema + config cascade. See ARCHITECTURE.md "Config cascade".
//!
//! Fail-closed contract: any file that is found but fails to parse or
//! validate becomes `LoadedConfig::Broken`, which policy.rs turns into a
//! deny-all regardless of the requested URL. No merging across cascade
//! levels — first found wins.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields, default)]
pub struct PolicyConfig {
    pub mode: PolicyMode,
    pub allow: Vec<String>,
    pub deny: Vec<String>,
    pub block_private_networks: bool,
    pub obey_robots: bool,
    pub allowed_ports: Vec<u16>,
}

impl Default for PolicyConfig {
    fn default() -> Self {
        PolicyConfig {
            mode: PolicyMode::Denylist,
            allow: Vec::new(),
            deny: Vec::new(),
            block_private_networks: true,
            obey_robots: false,
            allowed_ports: vec![80, 443, 8080, 8443],
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum PolicyMode {
    Denylist,
    Allowlist,
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields, default)]
pub struct LimitsConfig {
    pub max_response_bytes: u64,
    pub fetch_timeout_s: u32,
    pub js_heap_mb: u32,
}

impl Default for LimitsConfig {
    fn default() -> Self {
        LimitsConfig {
            max_response_bytes: 2_000_000,
            fetch_timeout_s: 30,
            js_heap_mb: 256,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum SubresourcePolicy {
    AnyAllowed,
    PageOrigin,
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields, default)]
pub struct BrowserConfig {
    pub javascript: bool,
    pub stealth: bool,
    pub subresources: SubresourcePolicy,
    pub user_agent: String,
}

impl Default for BrowserConfig {
    fn default() -> Self {
        BrowserConfig {
            javascript: true,
            stealth: false,
            subresources: SubresourcePolicy::AnyAllowed,
            user_agent: String::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields, default)]
pub struct FiltersConfig {
    pub chain: Vec<String>,
}

impl Default for FiltersConfig {
    fn default() -> Self {
        FiltersConfig {
            chain: vec!["audit-log".to_string()],
        }
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields, default)]
pub struct Config {
    pub policy: PolicyConfig,
    pub limits: LimitsConfig,
    pub browser: BrowserConfig,
    pub filters: FiltersConfig,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            policy: PolicyConfig::default(),
            limits: LimitsConfig::default(),
            browser: BrowserConfig::default(),
            filters: FiltersConfig::default(),
        }
    }
}

/// Where a successfully-loaded config came from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConfigSource {
    File(PathBuf),
    /// Org network config location: reserved for a future milestone. No
    /// network fetch is implemented, so `Candidate::OrgStub` never
    /// resolves to this variant today — it exists so callers (main.rs)
    /// already have a match arm ready when the real fetch lands.
    #[allow(dead_code)]
    OrgNetworkStub,
}

#[derive(Debug, Clone, PartialEq)]
pub enum LoadedConfig {
    Loaded { config: Config, source: ConfigSource },
    Defaults(Config),
    Broken { source: PathBuf, error: String },
}

/// Candidate cascade entries. A `File` path is checked for existence; if it
/// exists, parse+validate decide Loaded vs Broken (no fallthrough to the
/// next candidate on a broken file — that would let a corrupt project
/// config silently degrade to a laxer one). `OrgStub` never resolves.
pub enum Candidate {
    File(PathBuf),
    OrgStub,
}

/// Validate an already-parsed `Config`. Returns `Err(reason)` on the first
/// violation found; callers turn this into `Broken`.
fn validate(config: &Config) -> Result<(), String> {
    if !config.browser.javascript {
        return Err("javascript = false is not supported in v0".to_string());
    }
    if !(1..=300).contains(&config.limits.fetch_timeout_s) {
        return Err(format!(
            "limits.fetch_timeout_s must be in 1..=300, got {}",
            config.limits.fetch_timeout_s
        ));
    }
    if config.limits.max_response_bytes == 0 {
        return Err("limits.max_response_bytes must be > 0".to_string());
    }
    for port in &config.policy.allowed_ports {
        if *port == 0 {
            return Err("policy.allowed_ports entries must be > 0".to_string());
        }
    }
    for (label, list) in [("policy.allow", &config.policy.allow), ("policy.deny", &config.policy.deny)] {
        for pattern in list {
            validate_pattern(pattern).map_err(|e| format!("{label} entry {pattern:?}: {e}"))?;
        }
    }
    Ok(())
}

/// Patterns accepted by policy.rs host matching: a plain hostname, or a
/// `*.` prefix followed by a plain hostname. Reject empty entries,
/// whitespace, and any other placement of `*` here so policy.rs never has
/// to reason about glob forms it doesn't implement.
fn validate_pattern(pattern: &str) -> Result<(), String> {
    if pattern.is_empty() {
        return Err("must be non-empty".to_string());
    }
    if pattern.chars().any(char::is_whitespace) {
        return Err("must not contain whitespace".to_string());
    }
    let rest = if let Some(r) = pattern.strip_prefix("*.") {
        r
    } else {
        pattern
    };
    if rest.contains('*') {
        return Err("'*' is only allowed as a leading \"*.\" wildcard".to_string());
    }
    if rest.is_empty() {
        return Err("must have a hostname after \"*.\"".to_string());
    }
    if !rest
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-')
    {
        return Err("must contain only a-z 0-9 . -".to_string());
    }
    Ok(())
}

fn parse_and_validate(text: &str, path: &Path) -> LoadedConfig {
    match toml::from_str::<Config>(text) {
        Ok(config) => match validate(&config) {
            Ok(()) => LoadedConfig::Loaded {
                config,
                source: ConfigSource::File(path.to_path_buf()),
            },
            Err(error) => LoadedConfig::Broken {
                source: path.to_path_buf(),
                error,
            },
        },
        Err(error) => LoadedConfig::Broken {
            source: path.to_path_buf(),
            error: error.to_string(),
        },
    }
}

/// Core cascade logic: first candidate that resolves to an existing file
/// wins (parsed/validated then and there, no fallthrough on failure). If
/// none exist, built-in defaults.
pub fn load_from(candidates: &[Candidate]) -> LoadedConfig {
    for candidate in candidates {
        match candidate {
            Candidate::File(path) => {
                if !path.is_file() {
                    continue;
                }
                let text = match std::fs::read_to_string(path) {
                    Ok(t) => t,
                    Err(e) => {
                        return LoadedConfig::Broken {
                            source: path.clone(),
                            error: format!("failed to read: {e}"),
                        };
                    }
                };
                return parse_and_validate(&text, path);
            }
            Candidate::OrgStub => {
                // Org network config: not implemented. Never treated as
                // "found", so the cascade falls through to defaults.
                continue;
            }
        }
    }
    LoadedConfig::Defaults(Config::default())
}

fn xdg_candidate() -> Option<PathBuf> {
    let base = match std::env::var("XDG_CONFIG_HOME") {
        Ok(v) if !v.is_empty() => PathBuf::from(v),
        _ => {
            let home = std::env::var("HOME").ok()?;
            if home.is_empty() {
                return None;
            }
            PathBuf::from(home).join(".config")
        }
    };
    Some(base.join("obscura-wrapper").join("guardrails.toml"))
}

/// Default candidate list rooted at the process cwd and real env. Kept
/// separate from `load_from` so tests can supply explicit paths without
/// touching cwd or environment variables.
pub fn default_candidates() -> Vec<Candidate> {
    let mut candidates = vec![Candidate::File(PathBuf::from("./guardrails.toml"))];
    if let Some(xdg) = xdg_candidate() {
        candidates.push(Candidate::File(xdg));
    }
    candidates.push(Candidate::OrgStub);
    candidates
}

pub fn load() -> LoadedConfig {
    load_from(&default_candidates())
}

/// Load from a single explicit path, bypassing the cascade entirely.
/// Missing or broken file => Broken (deny-all), matching `--config`'s
/// documented behavior.
pub fn load_explicit(path: &Path) -> LoadedConfig {
    if !path.is_file() {
        return LoadedConfig::Broken {
            source: path.to_path_buf(),
            error: "file not found".to_string(),
        };
    }
    match std::fs::read_to_string(path) {
        Ok(text) => parse_and_validate(&text, path),
        Err(e) => LoadedConfig::Broken {
            source: path.to_path_buf(),
            error: format!("failed to read: {e}"),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    static COUNTER: AtomicU64 = AtomicU64::new(0);

    /// Unique scratch dir per test, under std::env::temp_dir(), no tempfile crate.
    fn scratch_dir() -> PathBuf {
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let pid = std::process::id();
        let dir = std::env::temp_dir().join(format!("obscura-wrapper-test-{pid}-{n}"));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn write(dir: &Path, name: &str, contents: &str) -> PathBuf {
        let p = dir.join(name);
        std::fs::write(&p, contents).unwrap();
        p
    }

    #[test]
    fn defaults_when_nothing_found() {
        let dir = scratch_dir();
        let candidates = vec![
            Candidate::File(dir.join("nope1.toml")),
            Candidate::File(dir.join("nope2.toml")),
            Candidate::OrgStub,
        ];
        let loaded = load_from(&candidates);
        assert_eq!(loaded, LoadedConfig::Defaults(Config::default()));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn cascade_first_found_wins_no_merge() {
        let dir = scratch_dir();
        let first = write(&dir, "first.toml", "[policy]\nmode = \"allowlist\"\n");
        let second = write(&dir, "second.toml", "[policy]\nmode = \"denylist\"\ndeny = [\"evil.example\"]\n");
        let candidates = vec![Candidate::File(first.clone()), Candidate::File(second)];
        let loaded = load_from(&candidates);
        match loaded {
            LoadedConfig::Loaded { config, source } => {
                assert_eq!(config.policy.mode, PolicyMode::Allowlist);
                assert!(config.policy.deny.is_empty(), "must not merge second candidate's deny list");
                assert_eq!(source, ConfigSource::File(first));
            }
            other => panic!("expected Loaded, got {other:?}"),
        }
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn broken_on_toml_syntax_error() {
        let dir = scratch_dir();
        let p = write(&dir, "guardrails.toml", "not valid toml [[[");
        let loaded = load_from(&[Candidate::File(p.clone())]);
        assert!(matches!(loaded, LoadedConfig::Broken { source, .. } if source == p));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn broken_on_unknown_key() {
        let dir = scratch_dir();
        let p = write(&dir, "guardrails.toml", "[policy]\ntypo_field = true\n");
        let loaded = load_from(&[Candidate::File(p)]);
        assert!(matches!(loaded, LoadedConfig::Broken { .. }));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn broken_on_javascript_false() {
        let dir = scratch_dir();
        let p = write(&dir, "guardrails.toml", "[browser]\njavascript = false\n");
        let loaded = load_from(&[Candidate::File(p)]);
        match loaded {
            LoadedConfig::Broken { error, .. } => {
                assert!(error.contains("javascript = false is not supported in v0"));
            }
            other => panic!("expected Broken, got {other:?}"),
        }
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn broken_on_bad_pattern_inner_star() {
        let dir = scratch_dir();
        let p = write(&dir, "guardrails.toml", "[policy]\ndeny = [\"ev*il.example\"]\n");
        let loaded = load_from(&[Candidate::File(p)]);
        assert!(matches!(loaded, LoadedConfig::Broken { .. }));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn broken_on_out_of_range_timeout() {
        let dir = scratch_dir();
        let p = write(&dir, "guardrails.toml", "[limits]\nfetch_timeout_s = 0\n");
        let loaded = load_from(&[Candidate::File(p)]);
        assert!(matches!(loaded, LoadedConfig::Broken { .. }));

        let dir2 = scratch_dir();
        let p2 = write(&dir2, "guardrails.toml", "[limits]\nfetch_timeout_s = 301\n");
        let loaded2 = load_from(&[Candidate::File(p2)]);
        assert!(matches!(loaded2, LoadedConfig::Broken { .. }));
        std::fs::remove_dir_all(&dir).ok();
        std::fs::remove_dir_all(&dir2).ok();
    }

    #[test]
    fn broken_on_zero_max_response_bytes() {
        let dir = scratch_dir();
        let p = write(&dir, "guardrails.toml", "[limits]\nmax_response_bytes = 0\n");
        let loaded = load_from(&[Candidate::File(p)]);
        assert!(matches!(loaded, LoadedConfig::Broken { .. }));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn broken_on_whitespace_pattern() {
        let dir = scratch_dir();
        let p = write(&dir, "guardrails.toml", "[policy]\nallow = [\"evil example.com\"]\n");
        let loaded = load_from(&[Candidate::File(p)]);
        assert!(matches!(loaded, LoadedConfig::Broken { .. }));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn broken_on_empty_pattern() {
        let dir = scratch_dir();
        let p = write(&dir, "guardrails.toml", "[policy]\nallow = [\"\"]\n");
        let loaded = load_from(&[Candidate::File(p)]);
        assert!(matches!(loaded, LoadedConfig::Broken { .. }));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn valid_full_config_loads() {
        let dir = scratch_dir();
        let text = r#"
[policy]
mode = "allowlist"
allow = ["example.com", "*.trusted.example"]
deny = ["evil.example"]
block_private_networks = true
obey_robots = false

[limits]
max_response_bytes = 1000000
fetch_timeout_s = 15
js_heap_mb = 128

[browser]
javascript = true
stealth = false
subresources = "page-origin"
user_agent = "custom-agent"

[filters]
chain = ["audit-log"]
"#;
        let p = write(&dir, "guardrails.toml", text);
        let loaded = load_from(&[Candidate::File(p)]);
        assert!(matches!(loaded, LoadedConfig::Loaded { .. }), "{loaded:?}");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn org_stub_never_resolves_falls_through_to_defaults() {
        let loaded = load_from(&[Candidate::OrgStub]);
        assert_eq!(loaded, LoadedConfig::Defaults(Config::default()));
    }

    #[test]
    fn explicit_missing_file_is_broken() {
        let dir = scratch_dir();
        let p = dir.join("missing.toml");
        let loaded = load_explicit(&p);
        assert!(matches!(loaded, LoadedConfig::Broken { .. }));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn subresources_bad_enum_value_is_broken() {
        let dir = scratch_dir();
        let p = write(&dir, "guardrails.toml", "[browser]\nsubresources = \"weird\"\n");
        let loaded = load_from(&[Candidate::File(p)]);
        assert!(matches!(loaded, LoadedConfig::Broken { .. }));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn default_policy_has_standard_web_ports() {
        assert_eq!(PolicyConfig::default().allowed_ports, vec![80, 443, 8080, 8443]);
    }

    #[test]
    fn broken_on_zero_allowed_port() {
        let dir = scratch_dir();
        let p = write(&dir, "guardrails.toml", "[policy]\nallowed_ports = [80, 0, 443]\n");
        let loaded = load_from(&[Candidate::File(p)]);
        assert!(matches!(loaded, LoadedConfig::Broken { .. }));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn custom_allowed_ports_loads() {
        let dir = scratch_dir();
        let p = write(&dir, "guardrails.toml", "[policy]\nallowed_ports = [8443]\n");
        let loaded = load_from(&[Candidate::File(p)]);
        match loaded {
            LoadedConfig::Loaded { config, .. } => assert_eq!(config.policy.allowed_ports, vec![8443]),
            other => panic!("expected Loaded, got {other:?}"),
        }
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn empty_allowed_ports_is_legal_deny_all() {
        let dir = scratch_dir();
        let p = write(&dir, "guardrails.toml", "[policy]\nallowed_ports = []\n");
        let loaded = load_from(&[Candidate::File(p)]);
        match loaded {
            LoadedConfig::Loaded { config, .. } => assert!(config.policy.allowed_ports.is_empty()),
            other => panic!("expected Loaded (empty list is fail-closed, not an error), got {other:?}"),
        }
        std::fs::remove_dir_all(&dir).ok();
    }
}
