//! Wire-level request parsing: bytes off the socket -> `Target`. No policy
//! knowledge here — policy checks live in `super::evaluate_host`. Kept
//! separate so the parsing surface (the part that sees fully untrusted
//! bytes first) can be read and audited on its own.

use std::io::{self, BufReader, Read};
use std::net::TcpStream;

use super::{MAX_BODY_BYTES, MAX_HEADER_BYTES};

pub(super) struct RequestHead {
    pub(super) method: String,
    pub(super) target: String,
    pub(super) version: String,
    pub(super) header_lines: Vec<String>,
}

pub(super) fn read_head(reader: &mut BufReader<TcpStream>) -> io::Result<RequestHead> {
    let mut raw = Vec::with_capacity(512);
    let mut byte = [0u8; 1];
    loop {
        if raw.len() >= MAX_HEADER_BYTES {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "request headers exceed max size"));
        }
        match reader.read(&mut byte) {
            Ok(0) => return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "closed before headers complete")),
            Ok(_) => raw.push(byte[0]),
            Err(e) => return Err(e),
        }
        if raw.ends_with(b"\r\n\r\n") {
            break;
        }
    }
    let text = String::from_utf8(raw).map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "non-utf8 request head"))?;
    let mut lines = text.split("\r\n");
    let request_line = lines.next().unwrap_or("");
    let mut parts = request_line.split(' ');
    let method = non_empty(parts.next())?;
    let target = non_empty(parts.next())?;
    let version = parts.next().unwrap_or("HTTP/1.1").to_string();
    let header_lines = lines.filter(|l| !l.is_empty()).map(str::to_string).collect();
    Ok(RequestHead { method, target, version, header_lines })
}

fn non_empty(part: Option<&str>) -> io::Result<String> {
    match part {
        Some(s) if !s.is_empty() => Ok(s.to_string()),
        _ => Err(io::Error::new(io::ErrorKind::InvalidData, "malformed request line")),
    }
}

fn header_value<'a>(lines: &'a [String], name: &str) -> Option<&'a str> {
    lines.iter().find_map(|l| {
        let (k, v) = l.split_once(':')?;
        k.trim().eq_ignore_ascii_case(name).then(|| v.trim())
    })
}

pub(super) fn read_body(reader: &mut BufReader<TcpStream>, header_lines: &[String]) -> io::Result<Vec<u8>> {
    let len = header_value(header_lines, "content-length")
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or(0);
    if len == 0 {
        return Ok(Vec::new());
    }
    if len > MAX_BODY_BYTES {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "request body exceeds max size"));
    }
    let mut buf = vec![0u8; len];
    reader.read_exact(&mut buf)?;
    Ok(buf)
}

pub(super) enum Target {
    Connect { host: String, port: u16 },
    Forward { method: String, host: String, port: u16, path: String, version: String, header_lines: Vec<String>, body: Vec<u8> },
}

/// Splits a `host:port` or bracketed `[ipv6]:port` authority. Port is
/// optional in the return; callers decide whether their scheme requires it.
/// The bool says whether the host was bracketed (i.e. an IPv6 literal),
/// which `crate::urlparse::normalize_host` needs to pick its branch.
fn split_authority(s: &str) -> Option<(String, Option<u16>, bool)> {
    if let Some(rest) = s.strip_prefix('[') {
        let close = rest.find(']')?;
        let host = rest[..close].to_string();
        let after = &rest[close + 1..];
        return match after.strip_prefix(':') {
            Some(p) => Some((host, Some(p.parse().ok()?), true)),
            None if after.is_empty() => Some((host, None, true)),
            None => None,
        };
    }
    if s.is_empty() {
        return None;
    }
    match s.rsplit_once(':') {
        Some((h, p)) if !h.is_empty() && !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()) => {
            Some((h.to_string(), Some(p.parse().ok()?), false))
        }
        _ => Some((s.to_string(), None, false)),
    }
}

/// Runs the host through the same canonicalization `urlparse::parse` uses
/// for ordinary fetch URLs. The proxy sees hostnames urlparse never touches
/// (CONNECT authority-form), so without sharing this function a trailing
/// dot or non-canonical numeric host would be denylist-invisible here while
/// still being blocked at the M1 pre-check — two normalizers drifting
/// apart is exactly how a hard guardrail gets bypassed.
fn normalize(host: &str, is_ipv6_literal: bool) -> Option<String> {
    crate::urlparse::normalize_host(host, is_ipv6_literal).ok()
}

/// CONNECT's target is always `host:port` — a request with no port is
/// refused rather than guessing 443, since guessing on ambiguous input is
/// exactly the kind of leniency that grows into a bypass.
fn parse_connect_target(raw: &str) -> Option<(String, u16)> {
    let (host, port, is_ipv6) = split_authority(raw)?;
    let port = port?;
    let host = normalize(&host, is_ipv6)?;
    Some((host, port))
}

fn parse_forward_target(raw: &str) -> Option<(String, u16, String)> {
    let after = raw.strip_prefix("http://")?;
    let (authority, path) = match after.find(['/', '?', '#']) {
        Some(i) => (&after[..i], after[i..].to_string()),
        None => (after, "/".to_string()),
    };
    let (host, port, is_ipv6) = split_authority(authority)?;
    let host = normalize(&host, is_ipv6)?;
    let path = if path.is_empty() { "/".to_string() } else { path };
    Some((host, port.unwrap_or(80), path))
}

pub(super) fn classify(head: &RequestHead, body: Vec<u8>) -> Option<Target> {
    if head.method.eq_ignore_ascii_case("CONNECT") {
        let (host, port) = parse_connect_target(&head.target)?;
        Some(Target::Connect { host, port })
    } else {
        let (host, port, path) = parse_forward_target(&head.target)?;
        Some(Target::Forward {
            method: head.method.clone(),
            host,
            port,
            path,
            version: head.version.clone(),
            header_lines: head.header_lines.clone(),
            body,
        })
    }
}
