//! Minimal, security-first URL parser. Extracts only scheme/host/port —
//! policy.rs needs nothing else. Fails closed on anything unexpected;
//! never panics on any input (fuzz-safe by construction: pure &str slicing
//! + char checks, no indexing that isn't verified in-bounds first).
//!
//! Host normalization is deliberately strict rather than permissive: a
//! trailing DNS dot is stripped (so "evil.example." and "evil.example"
//! match the same host-list patterns — they resolve identically), and any
//! host whose final dot-label looks like a WHATWG "numeric" host (all
//! digits, or 0x/0X-prefixed) must be a strict, canonical IPv4 dotted-quad
//! or the whole URL is rejected. This closes the gap where a browser-grade
//! parser (or getaddrinfo) would treat "127.1" / "0x7f.0.0.1" /
//! "2130706433" as 127.0.0.1 while a naive parser waves it through as an
//! ordinary hostname — see WHATWG URL host parsing.

use std::net::{Ipv4Addr, Ipv6Addr};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedUrl {
    pub scheme: String,
    /// Lowercased. For IPv6 literals, the bracket-free address (e.g. "::1").
    pub host: String,
    pub port: Option<u16>,
    pub is_ipv6_literal: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseError(pub &'static str);

pub fn parse(url: &str) -> Result<ParsedUrl, ParseError> {
    // Reject control chars, whitespace, backslash anywhere up front — these
    // are the classic parser-confusion vectors (e.g. backslash treated as
    // '/' by some HTTP clients but not by us).
    if url
        .chars()
        .any(|c| c.is_control() || c.is_whitespace() || c == '\\')
    {
        return Err(ParseError("control character, whitespace, or backslash in url"));
    }

    let Some(scheme_end) = url.find("://") else {
        return Err(ParseError("missing \"://\""));
    };
    let scheme = &url[..scheme_end];
    if scheme.is_empty() {
        return Err(ParseError("empty scheme"));
    }
    let scheme = scheme.to_ascii_lowercase();

    let rest = &url[scheme_end + 3..];
    let authority_end = rest
        .find(['/', '?', '#'])
        .unwrap_or(rest.len());
    let authority = &rest[..authority_end];

    // Userinfo defeats host confusion (https://trusted.com@evil.com/): if
    // an '@' appears anywhere in the authority, refuse outright rather
    // than trying to correctly split it out.
    if authority.contains('@') {
        return Err(ParseError("userinfo (@) not allowed in authority"));
    }

    if authority.is_empty() {
        return Err(ParseError("empty host"));
    }

    let (host_raw, port_raw, is_ipv6_literal) = if let Some(inner) = authority.strip_prefix('[') {
        let Some(close) = inner.find(']') else {
            return Err(ParseError("unterminated IPv6 literal"));
        };
        let host = &inner[..close];
        let after = &inner[close + 1..];
        let port = if let Some(p) = after.strip_prefix(':') {
            Some(p)
        } else if after.is_empty() {
            None
        } else {
            return Err(ParseError("unexpected characters after IPv6 literal"));
        };
        (host, port, true)
    } else {
        // Non-bracketed: at most one ':' (host:port). A bare literal IPv6
        // address must be bracketed per RFC 3986; unbracketed multi-colon
        // authorities are ambiguous and rejected.
        match authority.matches(':').count() {
            0 => (authority, None, false),
            1 => {
                let idx = authority.find(':').unwrap();
                (&authority[..idx], Some(&authority[idx + 1..]), false)
            }
            _ => return Err(ParseError("ambiguous unbracketed host:port")),
        }
    };

    let host_final = normalize_host(host_raw, is_ipv6_literal)?;

    let port = match port_raw {
        None => None,
        Some(p) => {
            if p.is_empty() || !p.chars().all(|c| c.is_ascii_digit()) {
                return Err(ParseError("port must be numeric"));
            }
            let Ok(n) = p.parse::<u32>() else {
                return Err(ParseError("port out of range"));
            };
            if n == 0 || n > 65535 {
                return Err(ParseError("port out of range"));
            }
            Some(n as u16)
        }
    };

    Ok(ParsedUrl {
        scheme,
        host: host_final,
        port,
        is_ipv6_literal,
    })
}

/// Canonicalizes a host exactly as `parse()` does after authority
/// splitting: reject percent-encoding, validate/lowercase an IPv6 literal,
/// or strip a trailing DNS dot and apply the WHATWG numeric-host rule to an
/// ordinary hostname. Public so the egress proxy (which sees hostnames
/// this parser never touches — CONNECT authority, not a full URL) can
/// normalize through the exact same rules before matching host-list
/// policy; two independently-drifting normalizers is how a denylist gets
/// bypassed by e.g. a trailing dot.
pub fn normalize_host(host: &str, is_ipv6_literal: bool) -> Result<String, ParseError> {
    if host.is_empty() {
        return Err(ParseError("empty host"));
    }
    if host.contains('%') {
        return Err(ParseError("percent-encoding not allowed in host"));
    }

    if is_ipv6_literal {
        // Authoritative validation: a successful parse guarantees a real
        // 128-bit address (rejects "fe80:::1", over-long groups, etc.),
        // so `is_ipv6_literal == true` downstream is a hard guarantee,
        // not merely "looked like one" per a manual charset check.
        if host.parse::<Ipv6Addr>().is_err() {
            return Err(ParseError("invalid IPv6 literal"));
        }
        return Ok(host.to_ascii_lowercase());
    }

    // Strip exactly one trailing DNS dot (FQDN form), then refuse any
    // remaining empty label — leading dot, consecutive dots, or a host
    // that was nothing but dots.
    let trimmed = host.strip_suffix('.').unwrap_or(host);
    if trimmed.is_empty() {
        return Err(ParseError("empty host"));
    }
    if trimmed.split('.').any(|label| label.is_empty()) {
        return Err(ParseError("host contains an empty label"));
    }
    if !trimmed
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-')
    {
        return Err(ParseError("host contains disallowed characters"));
    }
    // WHATWG numeric-host rule: if the last label is all-digit or
    // 0x/0X-prefixed, the whole host must be a strict IPv4 dotted-quad or
    // we fail closed rather than let it through as an ordinary hostname
    // that DNS/getaddrinfo would resolve as an IP.
    let last_label = trimmed.rsplit('.').next().unwrap_or(trimmed);
    if is_numeric_label(last_label) && trimmed.parse::<Ipv4Addr>().is_err() {
        return Err(ParseError("numeric host is not a canonical IPv4 dotted-quad"));
    }
    Ok(trimmed.to_ascii_lowercase())
}

/// WHATWG "numeric" host label: all ASCII digits, or 0x/0X-prefixed (hex
/// form, including the bare "0x" prefix with nothing after it). We never
/// interpret octal/hex/dword values ourselves — a numeric label just
/// forces the whole host through a strict decimal-dotted-quad check.
fn is_numeric_label(label: &str) -> bool {
    if !label.is_empty() && label.bytes().all(|b| b.is_ascii_digit()) {
        return true;
    }
    let b = label.as_bytes();
    b.len() >= 2 && b[0] == b'0' && (b[1] == b'x' || b[1] == b'X')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_simple_http() {
        let p = parse("http://example.com/path").unwrap();
        assert_eq!(p.scheme, "http");
        assert_eq!(p.host, "example.com");
        assert_eq!(p.port, None);
    }

    #[test]
    fn parses_https_with_port() {
        let p = parse("https://example.com:8443/path").unwrap();
        assert_eq!(p.host, "example.com");
        assert_eq!(p.port, Some(8443));
    }

    #[test]
    fn parses_bracketed_ipv6() {
        let p = parse("http://[::1]:8080/").unwrap();
        assert_eq!(p.host, "::1");
        assert_eq!(p.port, Some(8080));
        assert!(p.is_ipv6_literal);
    }

    #[test]
    fn parses_bracketed_ipv6_no_port() {
        let p = parse("http://[fe80::1]/").unwrap();
        assert_eq!(p.host, "fe80::1");
        assert_eq!(p.port, None);
    }

    #[test]
    fn lowercases_scheme_and_host() {
        let p = parse("HTTP://EXAMPLE.com/").unwrap();
        assert_eq!(p.scheme, "http");
        assert_eq!(p.host, "example.com");
    }

    #[test]
    fn rejects_no_scheme_separator() {
        assert!(parse("example.com/path").is_err());
    }

    #[test]
    fn rejects_empty_scheme() {
        assert!(parse("://example.com/").is_err());
    }

    #[test]
    fn rejects_userinfo() {
        assert!(parse("https://trusted.com@evil.com/").is_err());
        assert!(parse("https://user:pass@evil.com/").is_err());
    }

    #[test]
    fn rejects_control_chars() {
        assert!(parse("http://example.com/\u{0000}").is_err());
        assert!(parse("http://exa\u{0007}mple.com/").is_err());
    }

    #[test]
    fn rejects_whitespace() {
        assert!(parse("http://example .com/").is_err());
        assert!(parse("http://example.com/ path").is_err());
    }

    #[test]
    fn rejects_backslash() {
        assert!(parse("http://example.com\\@evil.com/").is_err());
        assert!(parse("http:\\\\example.com/").is_err());
    }

    #[test]
    fn rejects_percent_encoded_host() {
        assert!(parse("http://example%2ecom/").is_err());
        assert!(parse("http://ex%61mple.com/").is_err());
    }

    #[test]
    fn rejects_empty_host() {
        assert!(parse("http:///path").is_err());
        assert!(parse("http://:8080/").is_err());
    }

    #[test]
    fn rejects_unterminated_ipv6() {
        assert!(parse("http://[::1/path").is_err());
    }

    #[test]
    fn rejects_ambiguous_unbracketed_multi_colon() {
        assert!(parse("http://::1/path").is_err());
    }

    #[test]
    fn rejects_bad_port() {
        assert!(parse("http://example.com:abc/").is_err());
        assert!(parse("http://example.com:0/").is_err());
        assert!(parse("http://example.com:65536/").is_err());
        assert!(parse("http://example.com:/").is_err());
        assert!(parse("http://example.com:99999999999/").is_err());
    }

    #[test]
    fn rejects_bad_host_charset() {
        assert!(parse("http://exa_mple.com/").is_err());
        assert!(parse("http://exam ple.com/").is_err());
        assert!(parse("http://example.com!/").is_err());
    }

    #[test]
    fn parses_ipv4_mapped_ipv6() {
        let p = parse("http://[::ffff:10.0.0.1]/").unwrap();
        assert_eq!(p.host, "::ffff:10.0.0.1");
        assert!(p.is_ipv6_literal);
    }

    #[test]
    fn accepts_query_and_fragment_after_authority() {
        let p = parse("https://example.com/path?x=1#frag").unwrap();
        assert_eq!(p.host, "example.com");
    }

    #[test]
    fn authority_ends_at_bare_path_query_fragment() {
        assert!(parse("http://example.com?x=1").is_ok());
        assert!(parse("http://example.com#frag").is_ok());
        assert!(parse("http://example.com").is_ok());
    }

    // --- Fix 1: trailing-dot / empty-label ---

    #[test]
    fn trailing_dot_is_stripped() {
        let p = parse("http://evil.example./").unwrap();
        assert_eq!(p.host, "evil.example");
    }

    #[test]
    fn rejects_empty_labels() {
        assert!(parse("http://a..b/").is_err());
        assert!(parse("http://.example.com/").is_err());
        assert!(parse("http://./").is_err());
    }

    // --- Fix 2: numeric-host parser differential ---

    #[test]
    fn rejects_non_canonical_numeric_hosts() {
        for url in [
            "http://127.1/",
            "http://0x7f.0.0.1/",
            "http://0177.0.0.1/",
            "http://2130706433/",
            "http://1.2.3.4.5/",
            "http://01.2.3.4/",
        ] {
            assert!(parse(url).is_err(), "expected parse error for {url}");
        }
    }

    #[test]
    fn accepts_canonical_ipv4_literal() {
        let p = parse("http://1.1.1.1/").unwrap();
        assert_eq!(p.host, "1.1.1.1");
    }

    #[test]
    fn non_numeric_final_label_is_ordinary_hostname() {
        let p = parse("http://example.com123/").unwrap();
        assert_eq!(p.host, "example.com123");
    }

    // --- Fix 3: invalid bracketed IPv6 must fail closed at parse time ---

    #[test]
    fn rejects_invalid_bracketed_ipv6() {
        assert!(parse("http://[fe80:::1]/").is_err());
        assert!(parse("http://[12345::1]/").is_err());
    }

    // --- normalize_host: direct tests (the proxy calls this exact
    // function so its behavior can't drift from parse()'s) ---

    #[test]
    fn normalize_host_strips_trailing_dot() {
        assert_eq!(normalize_host("evil.example.", false).unwrap(), "evil.example");
    }

    #[test]
    fn normalize_host_rejects_empty_label() {
        assert!(normalize_host("a..b", false).is_err());
        assert!(normalize_host(".", false).is_err());
    }

    #[test]
    fn normalize_host_rejects_non_canonical_numeric_hosts() {
        assert!(normalize_host("127.1", false).is_err());
        assert!(normalize_host("0x7f.0.0.1", false).is_err());
    }

    #[test]
    fn normalize_host_accepts_canonical_ipv4_and_ipv6() {
        assert_eq!(normalize_host("1.1.1.1", false).unwrap(), "1.1.1.1");
        assert_eq!(normalize_host("::1", true).unwrap(), "::1");
    }

    #[test]
    fn normalize_host_lowercases() {
        assert_eq!(normalize_host("EXAMPLE.com", false).unwrap(), "example.com");
        assert_eq!(normalize_host("FE80::1", true).unwrap(), "fe80::1");
    }
}
