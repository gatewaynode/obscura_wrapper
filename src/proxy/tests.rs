use super::*;
use crate::config::PolicyMode;
use std::sync::atomic::AtomicBool;

fn allow_policy(page_host: &str) -> ProxyPolicy {
    ProxyPolicy {
        policy: PolicyConfig {
            mode: PolicyMode::Allowlist,
            allow: vec![page_host.to_string()],
            deny: vec![],
            block_private_networks: false,
            obey_robots: false,
            allowed_ports: vec![80, 443, 8080, 8443],
        },
        subresources: SubresourcePolicy::AnyAllowed,
        page_host: page_host.to_string(),
    }
}

fn read_response(stream: &mut TcpStream) -> String {
    let mut buf = [0u8; 4096];
    let n = stream.read(&mut buf).unwrap_or(0);
    String::from_utf8_lossy(&buf[..n]).to_string()
}

#[test]
fn connect_allow_tunnels_bytes_end_to_end() {
    let origin = TcpListener::bind("127.0.0.1:0").unwrap();
    let origin_addr = origin.local_addr().unwrap();
    let echo = thread::spawn(move || {
        let (mut s, _) = origin.accept().unwrap();
        let mut buf = [0u8; 5];
        s.read_exact(&mut buf).unwrap();
        s.write_all(&buf).unwrap();
    });

    let resolver: Resolver = Arc::new(move |host, _port| {
        if host == "origin.test" { Ok(vec![origin_addr]) } else { Ok(vec![]) }
    });
    let mut policy = allow_policy("origin.test");
    policy.policy.allowed_ports.push(origin_addr.port());
    let proxy = EgressProxy::start_with_resolver(policy, resolver).unwrap();

    let mut client = TcpStream::connect(proxy.local_addr()).unwrap();
    write!(client, "CONNECT origin.test:{} HTTP/1.1\r\nHost: origin.test\r\n\r\n", origin_addr.port()).unwrap();
    let resp = read_response(&mut client);
    assert!(resp.starts_with("HTTP/1.1 200 Connection Established"), "{resp}");

    client.write_all(b"hello").unwrap();
    let mut echoed = [0u8; 5];
    client.read_exact(&mut echoed).unwrap();
    assert_eq!(&echoed, b"hello");

    echo.join().unwrap();
    proxy.shutdown();
}

#[test]
fn rebinding_hostname_resolving_to_private_ip_is_refused_with_403() {
    let mut policy = allow_policy("totally-public.test");
    policy.policy.block_private_networks = true;

    let resolver: Resolver = Arc::new(|host, _port| {
        if host == "totally-public.test" {
            // A benign-looking hostname that resolves to a private IP —
            // the rebinding scenario. The literal request never
            // mentions 127.0.0.1; only the resolver does.
            Ok(vec![SocketAddr::from(([127, 0, 0, 1], 9))])
        } else {
            Ok(vec![])
        }
    });
    let proxy = EgressProxy::start_with_resolver(policy, resolver).unwrap();

    let mut client = TcpStream::connect(proxy.local_addr()).unwrap();
    write!(client, "CONNECT totally-public.test:443 HTTP/1.1\r\nHost: totally-public.test\r\n\r\n").unwrap();
    let resp = read_response(&mut client);
    assert!(resp.starts_with("HTTP/1.1 403"), "expected 403, got: {resp}");

    // No tunnel: the proxy must have closed the connection, not left it
    // open for CONNECT-tunneled bytes.
    let mut buf = [0u8; 16];
    let n = client.read(&mut buf).unwrap_or(0);
    assert_eq!(n, 0, "connection should be closed after refusal, got {n} more bytes");

    let contacted = proxy.contacted();
    assert!(contacted.iter().any(|c| c.host == "totally-public.test" && !c.allowed));

    proxy.shutdown();
}

#[test]
fn denylist_refuses_without_ever_resolving() {
    let mut policy = allow_policy("blocked.test");
    policy.policy.mode = PolicyMode::Denylist;
    policy.policy.allow = vec![];
    policy.policy.deny = vec!["blocked.test".to_string()];

    let resolved = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&resolved);
    let resolver: Resolver = Arc::new(move |_h, _p| {
        flag.store(true, Ordering::SeqCst);
        Ok(vec![SocketAddr::from(([93, 184, 216, 34], 443))])
    });
    let proxy = EgressProxy::start_with_resolver(policy, resolver).unwrap();

    let mut client = TcpStream::connect(proxy.local_addr()).unwrap();
    write!(client, "CONNECT blocked.test:443 HTTP/1.1\r\n\r\n").unwrap();
    let resp = read_response(&mut client);
    assert!(resp.starts_with("HTTP/1.1 403"), "{resp}");
    assert!(!resolved.load(Ordering::SeqCst), "denylist must short-circuit before DNS resolution");

    proxy.shutdown();
}

#[test]
fn page_origin_lock_blocks_cross_origin_allows_same_origin() {
    let origin = TcpListener::bind("127.0.0.1:0").unwrap();
    let origin_addr = origin.local_addr().unwrap();
    let t = thread::spawn(move || {
        let _ = origin.accept();
    });

    let policy = ProxyPolicy {
        policy: PolicyConfig {
            mode: PolicyMode::Allowlist,
            allow: vec!["a.test".to_string(), "b.test".to_string()],
            deny: vec![],
            block_private_networks: false,
            obey_robots: false,
            allowed_ports: vec![80, 443, 8080, 8443],
        },
        subresources: SubresourcePolicy::PageOrigin,
        page_host: "a.test".to_string(),
    };

    let resolver: Resolver = Arc::new(move |_host, _port| Ok(vec![origin_addr]));
    let proxy = EgressProxy::start_with_resolver(policy, resolver).unwrap();

    let mut cross = TcpStream::connect(proxy.local_addr()).unwrap();
    write!(cross, "CONNECT b.test:443 HTTP/1.1\r\n\r\n").unwrap();
    assert!(read_response(&mut cross).starts_with("HTTP/1.1 403"));

    let mut same = TcpStream::connect(proxy.local_addr()).unwrap();
    write!(same, "CONNECT a.test:443 HTTP/1.1\r\n\r\n").unwrap();
    assert!(read_response(&mut same).starts_with("HTTP/1.1 200"));

    proxy.shutdown();
    t.join().unwrap();
}

#[test]
fn resolve_failure_returns_502() {
    let mut policy = allow_policy("empty.test");
    policy.policy.allow = vec!["empty.test".to_string(), "err.test".to_string()];

    let resolver: Resolver = Arc::new(|host, _port| {
        if host == "empty.test" {
            Ok(vec![])
        } else {
            Err(io::Error::new(io::ErrorKind::Other, "simulated resolver failure"))
        }
    });
    let proxy = EgressProxy::start_with_resolver(policy, resolver).unwrap();

    for host in ["empty.test", "err.test"] {
        let mut client = TcpStream::connect(proxy.local_addr()).unwrap();
        write!(client, "CONNECT {host}:443 HTTP/1.1\r\n\r\n").unwrap();
        let resp = read_response(&mut client);
        assert!(resp.starts_with("HTTP/1.1 502"), "host {host}: {resp}");
    }

    proxy.shutdown();
}

#[test]
fn malformed_request_line_closes_without_panic() {
    let resolver: Resolver = Arc::new(|_h, _p| Ok(vec![]));
    let proxy = EgressProxy::start_with_resolver(allow_policy("x.test"), resolver).unwrap();

    let mut client = TcpStream::connect(proxy.local_addr()).unwrap();
    client.write_all(b"garbage not http\r\n\r\n").unwrap();
    let mut buf = [0u8; 64];
    let n = client.read(&mut buf).unwrap_or(0);
    assert_eq!(n, 0, "malformed request should close without a response");

    proxy.shutdown();
}

#[test]
fn oversize_headers_close_without_panic() {
    let resolver: Resolver = Arc::new(|_h, _p| Ok(vec![]));
    let proxy = EgressProxy::start_with_resolver(allow_policy("x.test"), resolver).unwrap();

    let mut client = TcpStream::connect(proxy.local_addr()).unwrap();
    let junk = "A".repeat(MAX_HEADER_BYTES + 1000);
    let _ = client.write_all(format!("GET http://x.test/ HTTP/1.1\r\nX-Junk: {junk}\r\n\r\n").as_bytes());
    let mut buf = [0u8; 64];
    let n = client.read(&mut buf).unwrap_or(0);
    assert_eq!(n, 0, "oversize headers should close without a response");

    proxy.shutdown();
}

#[test]
fn audit_log_records_allowed_and_refused_attempts() {
    let origin = TcpListener::bind("127.0.0.1:0").unwrap();
    let origin_addr = origin.local_addr().unwrap();
    let t = thread::spawn(move || {
        let _ = origin.accept();
    });

    let mut policy = allow_policy("ok.test");
    policy.policy.allow = vec!["ok.test".to_string()];
    policy.policy.allowed_ports.push(origin_addr.port());

    let resolver: Resolver = Arc::new(move |host, _port| {
        if host == "ok.test" { Ok(vec![origin_addr]) } else { Ok(vec![]) }
    });
    let proxy = EgressProxy::start_with_resolver(policy, resolver).unwrap();

    let mut allowed = TcpStream::connect(proxy.local_addr()).unwrap();
    write!(allowed, "CONNECT ok.test:{} HTTP/1.1\r\n\r\n", origin_addr.port()).unwrap();
    let _ = read_response(&mut allowed);

    let mut refused = TcpStream::connect(proxy.local_addr()).unwrap();
    write!(refused, "CONNECT nope.test:443 HTTP/1.1\r\n\r\n").unwrap();
    let _ = read_response(&mut refused);

    let contacted = proxy.contacted();
    assert!(contacted.iter().any(|c| c.host == "ok.test" && c.allowed), "{contacted:?}");
    assert!(contacted.iter().any(|c| c.host == "nope.test" && !c.allowed), "{contacted:?}");

    proxy.shutdown();
    t.join().unwrap();
}

#[test]
fn http_forward_allow_and_deny() {
    let origin = TcpListener::bind("127.0.0.1:0").unwrap();
    let origin_addr = origin.local_addr().unwrap();
    let t = thread::spawn(move || {
        let (mut s, _) = origin.accept().unwrap();
        let mut buf = [0u8; 1024];
        let n = s.read(&mut buf).unwrap();
        assert!(String::from_utf8_lossy(&buf[..n]).starts_with("GET / HTTP/1.1"));
        s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nhi").unwrap();
    });

    let mut policy = allow_policy("fwd.test");
    policy.policy.allow = vec!["fwd.test".to_string()];
    policy.policy.allowed_ports.push(origin_addr.port());

    let resolver: Resolver = Arc::new(move |host, _port| {
        if host == "fwd.test" { Ok(vec![origin_addr]) } else { Ok(vec![]) }
    });
    let proxy = EgressProxy::start_with_resolver(policy, resolver).unwrap();

    let mut allowed = TcpStream::connect(proxy.local_addr()).unwrap();
    write!(allowed, "GET http://fwd.test:{}/ HTTP/1.1\r\nHost: fwd.test\r\n\r\n", origin_addr.port()).unwrap();
    let resp = read_response(&mut allowed);
    assert!(resp.starts_with("HTTP/1.1 200 OK"), "{resp}");
    assert!(resp.ends_with("hi"), "{resp}");

    let mut denied = TcpStream::connect(proxy.local_addr()).unwrap();
    write!(denied, "GET http://not-allowed.test/ HTTP/1.1\r\n\r\n").unwrap();
    let resp2 = read_response(&mut denied);
    assert!(resp2.starts_with("HTTP/1.1 403"), "{resp2}");

    proxy.shutdown();
    t.join().unwrap();
}

// --- FIX 1: host normalization must match urlparse.rs, or a hard
// guardrail (denylist) can be evaded by a page-controllable host form. ---

#[test]
fn connect_trailing_dot_host_still_matches_denylist() {
    let mut policy = allow_policy("evil.example");
    policy.policy.mode = PolicyMode::Denylist;
    policy.policy.allow = vec![];
    policy.policy.deny = vec!["evil.example".to_string()];

    let resolver: Resolver = Arc::new(|_h, _p| Ok(vec![SocketAddr::from(([93, 184, 216, 34], 443))]));
    let proxy = EgressProxy::start_with_resolver(policy, resolver).unwrap();

    let mut client = TcpStream::connect(proxy.local_addr()).unwrap();
    // Trailing dot: "evil.example." and "evil.example" resolve identically,
    // so an exact-match compare against the raw host would let this slip
    // past the deny pattern if the proxy didn't normalize like urlparse.rs.
    write!(client, "CONNECT evil.example.:443 HTTP/1.1\r\n\r\n").unwrap();
    let resp = read_response(&mut client);
    assert!(resp.starts_with("HTTP/1.1 403"), "trailing-dot denylist bypass not closed: {resp}");

    proxy.shutdown();
}

#[test]
fn connect_non_canonical_numeric_host_is_rejected_at_parse() {
    let resolver: Resolver = Arc::new(|_h, _p| Ok(vec![SocketAddr::from(([93, 184, 216, 34], 443))]));
    let proxy = EgressProxy::start_with_resolver(allow_policy("x.test"), resolver).unwrap();

    let mut client = TcpStream::connect(proxy.local_addr()).unwrap();
    // "127.1" is a getaddrinfo/browser-grade alias for 127.0.0.1 but not a
    // canonical dotted-quad; normalize_host rejects it outright rather than
    // letting it reach policy as an ordinary hostname.
    write!(client, "CONNECT 127.1:443 HTTP/1.1\r\n\r\n").unwrap();
    let mut buf = [0u8; 64];
    let n = client.read(&mut buf).unwrap_or(0);
    assert_eq!(n, 0, "non-canonical numeric host should be rejected at parse, not reach policy");

    proxy.shutdown();
}

#[test]
fn connect_trailing_dot_host_normalizes_and_still_matches_allowlist() {
    let origin = TcpListener::bind("127.0.0.1:0").unwrap();
    let origin_addr = origin.local_addr().unwrap();
    let t = thread::spawn(move || {
        let _ = origin.accept();
    });

    let mut policy = allow_policy("good.test");
    policy.policy.allow = vec!["good.test".to_string()];
    policy.policy.allowed_ports.push(origin_addr.port());

    let resolver: Resolver = Arc::new(move |host, _port| {
        if host == "good.test" { Ok(vec![origin_addr]) } else { Ok(vec![]) }
    });
    let proxy = EgressProxy::start_with_resolver(policy, resolver).unwrap();

    let mut client = TcpStream::connect(proxy.local_addr()).unwrap();
    write!(client, "CONNECT good.test.:{} HTTP/1.1\r\n\r\n", origin_addr.port()).unwrap();
    let resp = read_response(&mut client);
    assert!(resp.starts_with("HTTP/1.1 200"), "normalization should canonicalize then match: {resp}");

    proxy.shutdown();
    t.join().unwrap();
}

// --- FIX 2: an upstream that never closes must not hang the handler
// thread forever; the forward path forces `Connection: close` so a
// compliant upstream ends the response on its own. ---

#[test]
fn http_forward_replaces_connection_header_and_completes_without_content_length() {
    let origin = TcpListener::bind("127.0.0.1:0").unwrap();
    let origin_addr = origin.local_addr().unwrap();
    let t = thread::spawn(move || {
        let (mut s, _) = origin.accept().unwrap();
        let mut buf = [0u8; 1024];
        let n = s.read(&mut buf).unwrap();
        let req = String::from_utf8_lossy(&buf[..n]).to_ascii_lowercase();
        assert!(req.contains("connection: close"), "{req}");
        assert!(!req.contains("keep-alive"), "{req}");
        // No Content-Length: the client's read loop can only know the
        // response is done because this (compliant) upstream closes the
        // socket, which is exactly what "Connection: close" asks it to do.
        s.write_all(b"HTTP/1.1 200 OK\r\n\r\nno-length-body").unwrap();
    });

    let mut policy = allow_policy("noclen.test");
    policy.policy.allow = vec!["noclen.test".to_string()];
    policy.policy.allowed_ports.push(origin_addr.port());
    let resolver: Resolver = Arc::new(move |host, _port| {
        if host == "noclen.test" { Ok(vec![origin_addr]) } else { Ok(vec![]) }
    });
    let proxy = EgressProxy::start_with_resolver(policy, resolver).unwrap();

    let mut client = TcpStream::connect(proxy.local_addr()).unwrap();
    write!(client, "GET http://noclen.test:{}/ HTTP/1.1\r\nConnection: keep-alive\r\n\r\n", origin_addr.port()).unwrap();
    let resp = read_response(&mut client);
    assert!(resp.starts_with("HTTP/1.1 200 OK"), "{resp}");
    assert!(resp.ends_with("no-length-body"), "{resp}");

    proxy.shutdown();
    t.join().unwrap();
}

// --- FIX 3: bytes a CONNECT client writes immediately after the header
// terminator (before waiting for our 200) must not be lost from the
// BufReader's internal buffer when the tunnel starts. ---

#[test]
fn connect_leftover_buffered_bytes_reach_upstream() {
    let origin = TcpListener::bind("127.0.0.1:0").unwrap();
    let origin_addr = origin.local_addr().unwrap();
    let received: Arc<Mutex<Vec<u8>>> = Arc::new(Mutex::new(Vec::new()));
    let received_bg = Arc::clone(&received);
    let t = thread::spawn(move || {
        let (mut s, _) = origin.accept().unwrap();
        let mut buf = [0u8; 5];
        s.read_exact(&mut buf).unwrap();
        *received_bg.lock().unwrap() = buf.to_vec();
    });

    let resolver: Resolver = Arc::new(move |host, _port| {
        if host == "origin.test" { Ok(vec![origin_addr]) } else { Ok(vec![]) }
    });
    let mut policy = allow_policy("origin.test");
    policy.policy.allowed_ports.push(origin_addr.port());
    let proxy = EgressProxy::start_with_resolver(policy, resolver).unwrap();

    let mut client = TcpStream::connect(proxy.local_addr()).unwrap();
    // Headers and tunnel payload in a single write(): on loopback this
    // reliably lands in one read() on the proxy's side, reproducing a
    // client that doesn't wait for 200 before sending TLS bytes.
    let mut req = format!("CONNECT origin.test:{} HTTP/1.1\r\nHost: origin.test\r\n\r\n", origin_addr.port()).into_bytes();
    req.extend_from_slice(b"early");
    client.write_all(&req).unwrap();

    let resp = read_response(&mut client);
    assert!(resp.starts_with("HTTP/1.1 200 Connection Established"), "{resp}");

    t.join().unwrap();
    assert_eq!(&received.lock().unwrap()[..], b"early", "buffered leftover bytes were lost before the tunnel");

    proxy.shutdown();
}

// --- FIX 4: a panicking handler must still return its concurrency permit.
// Tested directly against PermitGuard rather than by forcing a real
// connection-handler panic, which the parser's fail-closed design makes
// otherwise impossible to trigger deterministically. ---

#[test]
fn permit_guard_returns_permit_on_handler_panic() {
    let (tx, rx) = mpsc::sync_channel::<()>(1);
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _guard = PermitGuard(tx.clone());
        panic!("simulated handler panic");
    }));
    assert!(result.is_err());
    assert!(rx.try_recv().is_ok(), "permit should be returned even when the handler panics");
}

#[test]
fn connect_disallowed_port_refused_with_403() {
    // Host is allowlisted, but the port is not in allowed_ports (default
    // set does not include 9999), so the proxy must refuse before resolving.
    let resolved = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&resolved);
    let resolver: Resolver = Arc::new(move |_h, _p| {
        flag.store(true, Ordering::SeqCst);
        Ok(vec![SocketAddr::from(([93, 184, 216, 34], 9999))])
    });
    let proxy = EgressProxy::start_with_resolver(allow_policy("origin.test"), resolver).unwrap();

    let mut client = TcpStream::connect(proxy.local_addr()).unwrap();
    write!(client, "CONNECT origin.test:9999 HTTP/1.1\r\nHost: origin.test\r\n\r\n").unwrap();
    let resp = read_response(&mut client);
    assert!(resp.starts_with("HTTP/1.1 403"), "disallowed port should be refused: {resp}");
    assert!(!resolved.load(Ordering::SeqCst), "port check must short-circuit before DNS resolution");

    proxy.shutdown();
}
