//! Pure policy evaluation: (config, URL) -> Verdict. No I/O, no panics on
//! any input. DNS-resolved IP checking is out of scope here (M2 proxy's
//! job); this covers literal-IP URLs and host-pattern matching only.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

use crate::config::{LoadedConfig, PolicyConfig, PolicyMode};
use crate::urlparse::{self, ParsedUrl};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    Allow,
    Deny { rule: &'static str, reason: String },
}

fn deny(rule: &'static str, reason: impl Into<String>) -> Verdict {
    Verdict::Deny {
        rule,
        reason: reason.into(),
    }
}

pub fn evaluate(loaded: &LoadedConfig, url: &str) -> Verdict {
    let config = match loaded {
        LoadedConfig::Broken { source, error } => {
            return deny(
                "policy.config-broken",
                format!("config at {} is broken: {error}", source.display()),
            );
        }
        LoadedConfig::Loaded { config, .. } => config,
        LoadedConfig::Defaults(config) => config,
    };

    let parsed = match urlparse::parse(url) {
        Ok(p) => p,
        Err(e) => return deny("policy.url-parse", format!("could not parse url: {}", e.0)),
    };

    if parsed.scheme != "http" && parsed.scheme != "https" {
        return deny(
            "policy.scheme",
            format!("scheme {:?} is not http or https", parsed.scheme),
        );
    }

    if config.policy.block_private_networks {
        if let Some(reason) = private_ip_reason(&parsed) {
            return deny("policy.private-ip", reason);
        }
    }

    let effective_port = parsed.port.unwrap_or(if parsed.scheme == "https" { 443 } else { 80 });
    if !port_allowed(&config.policy, effective_port) {
        return deny("policy.port", format!("port {effective_port} is not in the allowed set"));
    }

    host_list_verdict(&config.policy, &parsed.host)
}

fn private_ip_reason(parsed: &ParsedUrl) -> Option<String> {
    if parsed.is_ipv6_literal {
        // urlparse guarantees is_ipv6_literal implies a successful
        // Ipv6Addr parse (invalid literals like "fe80:::1" are rejected
        // at parse time), so `.ok()?` here is unreachable, not a silent
        // fail-open — kept as `?` rather than `.expect()` to avoid a
        // panic surface if that guarantee ever regresses.
        let ip: Ipv6Addr = parsed.host.parse().ok()?;
        ip_block_reason(IpAddr::V6(ip))
    } else {
        // Only a subset of hosts are literal IPv4 dotted-quad; anything
        // else (regular hostnames) simply fails to parse here and is left
        // to host-list matching.
        let ip: Ipv4Addr = parsed.host.parse().ok()?;
        ip_block_reason(IpAddr::V4(ip))
    }
}

/// Single source of truth for "is this resolved/literal IP in a blocked
/// range". Used both for literal-IP URLs here and, via the proxy, for
/// DNS-resolved addresses (the rebinding-proof check ARCHITECTURE.md
/// describes — pre-flight checks here cover literal IPs only).
pub fn ip_block_reason(ip: IpAddr) -> Option<String> {
    match ip {
        IpAddr::V4(v4) => ipv4_block_reason(&v4),
        IpAddr::V6(v6) => ipv6_block_reason(&v6),
    }
}

fn ipv4_block_reason(ip: &Ipv4Addr) -> Option<String> {
    if ip.is_loopback() {
        return Some(format!("{ip} is a loopback address"));
    }
    if ip.is_private() {
        return Some(format!("{ip} is an RFC1918 private address"));
    }
    if ip.is_link_local() {
        return Some(format!("{ip} is a link-local address"));
    }
    if ip.is_unspecified() {
        return Some(format!("{ip} is the unspecified address"));
    }
    if ip.is_broadcast() {
        return Some(format!("{ip} is the broadcast address"));
    }
    None
}

fn ipv6_block_reason(ip: &Ipv6Addr) -> Option<String> {
    if ip.is_loopback() {
        return Some(format!("{ip} is a loopback address"));
    }
    if ip.is_unspecified() {
        return Some(format!("{ip} is the unspecified address"));
    }
    let o = ip.octets();
    // fe80::/10
    if o[0] == 0xfe && (o[1] & 0xc0) == 0x80 {
        return Some(format!("{ip} is a link-local address (fe80::/10)"));
    }
    // fc00::/7 (unique local)
    if (o[0] & 0xfe) == 0xfc {
        return Some(format!("{ip} is a unique-local address (fc00::/7)"));
    }
    // IPv4-mapped ::ffff:a.b.c.d — check the embedded IPv4 against the
    // same ranges so mapped-form SSRF attempts don't sneak past.
    if o[..10].iter().all(|&b| b == 0) && o[10] == 0xff && o[11] == 0xff {
        let embedded = Ipv4Addr::new(o[12], o[13], o[14], o[15]);
        if let Some(inner) = ipv4_block_reason(&embedded) {
            return Some(format!("{ip} is an IPv4-mapped address: {inner}"));
        }
    }
    None
}

/// `*.example.com` matches any subdomain at any depth but not the apex
/// itself; anything else is an exact, case-insensitive hostname match.
/// (Any other `*` placement is rejected at config-validation time, so it
/// never reaches here.)
fn host_matches_pattern(host: &str, pattern: &str) -> bool {
    let pattern = pattern.to_ascii_lowercase();
    if let Some(suffix) = pattern.strip_prefix("*.") {
        host.len() > suffix.len()
            && host.ends_with(suffix)
            && host.as_bytes()[host.len() - suffix.len() - 1] == b'.'
    } else {
        host == pattern
    }
}

fn matches_any(host: &str, patterns: &[String]) -> bool {
    patterns.iter().any(|p| host_matches_pattern(host, p))
}

/// Host allow/deny/mode evaluation, shared by `evaluate` (pre-flight,
/// literal hosts) and the proxy (resolved hostnames) so the two never
/// drift apart.
pub fn host_list_verdict(policy: &PolicyConfig, host: &str) -> Verdict {
    match policy.mode {
        PolicyMode::Denylist => {
            if matches_any(host, &policy.deny) {
                deny("policy.denylist", format!("host {host} matches a deny pattern"))
            } else {
                Verdict::Allow
            }
        }
        PolicyMode::Allowlist => {
            // Deny wins over allow even if the same host also matches an
            // allow pattern.
            if matches_any(host, &policy.deny) {
                return deny("policy.denylist", format!("host {host} matches a deny pattern"));
            }
            if matches_any(host, &policy.allow) {
                Verdict::Allow
            } else {
                deny(
                    "policy.allowlist",
                    format!("host {host} does not match any allow pattern"),
                )
            }
        }
    }
}

/// True iff `port` is in the configured allowlist. An empty allowlist
/// denies every port (fail closed). Shared by `evaluate` (pre-flight) and
/// the proxy (connect-time) so the two never drift.
pub fn port_allowed(policy: &PolicyConfig, port: u16) -> bool {
    policy.allowed_ports.contains(&port)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{BrowserConfig, Config, ConfigSource, FiltersConfig, LimitsConfig, PolicyConfig};
    use std::path::PathBuf;

    fn base_config() -> Config {
        Config::default()
    }

    fn loaded(config: Config) -> LoadedConfig {
        LoadedConfig::Loaded {
            config,
            source: ConfigSource::File(PathBuf::from("guardrails.toml")),
        }
    }

    fn assert_allow(v: &Verdict) {
        assert_eq!(*v, Verdict::Allow, "{v:?}");
    }

    fn assert_deny_rule(v: &Verdict, expected_rule: &str) {
        match v {
            Verdict::Deny { rule, .. } => assert_eq!(*rule, expected_rule, "verdict: {v:?}"),
            Verdict::Allow => panic!("expected deny({expected_rule}), got Allow"),
        }
    }

    #[test]
    fn broken_config_denies_even_a_fine_url() {
        let broken = LoadedConfig::Broken {
            source: PathBuf::from("guardrails.toml"),
            error: "bad".to_string(),
        };
        let v = evaluate(&broken, "https://example.com/");
        assert_deny_rule(&v, "policy.config-broken");
    }

    #[test]
    fn broken_config_denies_even_a_garbage_url() {
        let broken = LoadedConfig::Broken {
            source: PathBuf::from("guardrails.toml"),
            error: "bad".to_string(),
        };
        let v = evaluate(&broken, "not a url at all");
        assert_deny_rule(&v, "policy.config-broken");
    }

    #[test]
    fn defaults_allow_public_https() {
        let v = evaluate(&LoadedConfig::Defaults(base_config()), "https://example.com/");
        assert_allow(&v);
    }

    #[test]
    fn scheme_denies_ftp_file_javascript_data_none() {
        let cfg = LoadedConfig::Defaults(base_config());
        for bad in [
            "ftp://example.com/",
            "file:///etc/passwd",
            "javascript:alert(1)",
            "data:text/html,hi",
            "example.com/no-scheme",
        ] {
            let v = evaluate(&cfg, bad);
            match bad {
                // no "://", or (file:///) an empty authority -> caught by
                // the url parser itself, before the scheme check runs.
                "javascript:alert(1)" | "data:text/html,hi" | "example.com/no-scheme"
                | "file:///etc/passwd" => {
                    assert_deny_rule(&v, "policy.url-parse");
                }
                _ => assert_deny_rule(&v, "policy.scheme"),
            }
        }
    }

    #[test]
    fn userinfo_denies() {
        let cfg = LoadedConfig::Defaults(base_config());
        let v = evaluate(&cfg, "https://trusted.com@evil.com/");
        assert_deny_rule(&v, "policy.url-parse");
    }

    #[test]
    fn percent_encoded_host_denies() {
        let cfg = LoadedConfig::Defaults(base_config());
        let v = evaluate(&cfg, "http://exa%6dple.com/");
        assert_deny_rule(&v, "policy.url-parse");
    }

    #[test]
    fn private_ip_literals_deny() {
        let cfg = LoadedConfig::Defaults(base_config());
        let cases = [
            "http://127.0.0.1/",
            "http://10.0.0.1/",
            "http://172.16.0.1/",
            "http://192.168.1.1/",
            "http://169.254.1.1/",
            "http://[::1]/",
            "http://[fe80::1]/",
            "http://[fc00::1]/",
            "http://[::ffff:10.0.0.1]/",
            "http://0.0.0.0/",
        ];
        for url in cases {
            let v = evaluate(&cfg, url);
            assert_deny_rule(&v, "policy.private-ip");
        }
    }

    #[test]
    fn public_ip_literal_allowed_by_default() {
        let cfg = LoadedConfig::Defaults(base_config());
        let v = evaluate(&cfg, "http://1.1.1.1/");
        assert_allow(&v);
    }

    #[test]
    fn block_private_networks_false_permits_private_ip() {
        let mut config = base_config();
        config.policy.block_private_networks = false;
        let v = evaluate(&LoadedConfig::Defaults(config), "http://10.0.0.1/");
        assert_allow(&v);
    }

    #[test]
    fn denylist_exact_match_denies() {
        let mut config = base_config();
        config.policy.deny = vec!["evil.example".to_string()];
        let v = evaluate(&LoadedConfig::Defaults(config), "https://evil.example/");
        assert_deny_rule(&v, "policy.denylist");
    }

    #[test]
    fn denylist_wildcard_matches_subdomain_not_apex() {
        let mut config = base_config();
        config.policy.deny = vec!["*.evil.example".to_string()];
        let cfg = LoadedConfig::Defaults(config);
        assert_deny_rule(&evaluate(&cfg, "https://a.evil.example/"), "policy.denylist");
        assert_deny_rule(&evaluate(&cfg, "https://a.b.evil.example/"), "policy.denylist");
        assert_allow(&evaluate(&cfg, "https://evil.example/"));
    }

    #[test]
    fn allowlist_unlisted_host_denied() {
        let mut config = base_config();
        config.policy.mode = PolicyMode::Allowlist;
        config.policy.allow = vec!["good.example".to_string()];
        let v = evaluate(&LoadedConfig::Defaults(config), "https://other.example/");
        assert_deny_rule(&v, "policy.allowlist");
    }

    #[test]
    fn allowlist_listed_host_allowed() {
        let mut config = base_config();
        config.policy.mode = PolicyMode::Allowlist;
        config.policy.allow = vec!["good.example".to_string()];
        let v = evaluate(&LoadedConfig::Defaults(config), "https://good.example/");
        assert_allow(&v);
    }

    #[test]
    fn allowlist_deny_beats_allow_when_both_match() {
        let mut config = base_config();
        config.policy.mode = PolicyMode::Allowlist;
        config.policy.allow = vec!["shared.example".to_string()];
        config.policy.deny = vec!["shared.example".to_string()];
        let v = evaluate(&LoadedConfig::Defaults(config), "https://shared.example/");
        assert_deny_rule(&v, "policy.denylist");
    }

    #[test]
    fn denylist_catches_trailing_dot_fqdn_bypass() {
        // "evil.example." and "evil.example" resolve identically; the
        // trailing DNS dot must not let this slip past the deny pattern.
        let mut config = base_config();
        config.policy.deny = vec!["evil.example".to_string()];
        let v = evaluate(&LoadedConfig::Defaults(config), "https://evil.example./");
        assert_deny_rule(&v, "policy.denylist");
    }

    #[test]
    fn numeric_host_parser_differentials_deny_at_url_parse() {
        let cfg = LoadedConfig::Defaults(base_config());
        for url in [
            "http://127.1/",
            "http://0x7f.0.0.1/",
            "http://0177.0.0.1/",
            "http://2130706433/",
        ] {
            assert_deny_rule(&evaluate(&cfg, url), "policy.url-parse");
        }
    }

    #[test]
    fn invalid_bracketed_ipv6_denies_at_url_parse() {
        let cfg = LoadedConfig::Defaults(base_config());
        assert_deny_rule(&evaluate(&cfg, "http://[fe80:::1]/"), "policy.url-parse");
    }

    #[test]
    fn host_and_pattern_case_insensitive() {
        let mut config = base_config();
        config.policy.deny = vec!["Evil.Example".to_string()];
        let v = evaluate(&LoadedConfig::Defaults(config), "https://EVIL.EXAMPLE/");
        assert_deny_rule(&v, "policy.denylist");
    }

    #[test]
    fn port_present_does_not_break_matching() {
        let mut config = base_config();
        config.policy.deny = vec!["evil.example".to_string()];
        let v = evaluate(&LoadedConfig::Defaults(config), "https://evil.example:8443/");
        assert_deny_rule(&v, "policy.denylist");
    }

    #[test]
    fn unparseable_url_denies() {
        let cfg = LoadedConfig::Defaults(base_config());
        assert_deny_rule(&evaluate(&cfg, "http://"), "policy.url-parse");
        assert_deny_rule(&evaluate(&cfg, "not a url"), "policy.url-parse");
    }

    #[test]
    fn host_matches_pattern_semantics() {
        assert!(host_matches_pattern("example.com", "example.com"));
        assert!(host_matches_pattern("a.example.com", "*.example.com"));
        assert!(host_matches_pattern("a.b.example.com", "*.example.com"));
        assert!(!host_matches_pattern("example.com", "*.example.com"));
        assert!(!host_matches_pattern("notexample.com", "*.example.com"));
        assert!(!host_matches_pattern("bexample.com", "*.example.com"));
    }

    #[test]
    fn default_ports_allow_standard_web_ports() {
        let cfg = LoadedConfig::Defaults(base_config());
        for url in ["http://example.com/", "https://example.com/", "http://example.com:8080/", "https://example.com:8443/"] {
            assert_allow(&evaluate(&cfg, url));
        }
    }

    #[test]
    fn non_allowlisted_port_denied() {
        let cfg = LoadedConfig::Defaults(base_config());
        assert_deny_rule(&evaluate(&cfg, "https://example.com:9999/"), "policy.port");
    }

    #[test]
    fn scheme_default_port_used_when_absent() {
        // http default 80 and https default 443 are both in the default set,
        // so a portless URL is allowed; a scheme whose default is not listed
        // would be denied.
        let mut config = base_config();
        config.policy.allowed_ports = vec![443];
        let cfg = LoadedConfig::Defaults(config);
        assert_allow(&evaluate(&cfg, "https://example.com/"));
        assert_deny_rule(&evaluate(&cfg, "http://example.com/"), "policy.port");
    }

    #[test]
    fn empty_allowed_ports_denies_every_port() {
        let mut config = base_config();
        config.policy.allowed_ports = vec![];
        let cfg = LoadedConfig::Defaults(config);
        assert_deny_rule(&evaluate(&cfg, "https://example.com/"), "policy.port");
    }

    #[test]
    fn unused_config_field_smoke() {
        // Silence dead_code-ish worries in constructors used only by tests;
        // exercises full struct construction paths for BrowserConfig etc.
        let c = Config {
            policy: PolicyConfig::default(),
            limits: LimitsConfig::default(),
            browser: BrowserConfig::default(),
            filters: FiltersConfig::default(),
        };
        assert!(matches!(evaluate(&loaded(c), "https://example.com/"), Verdict::Allow));
    }
}
