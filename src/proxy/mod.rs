//! Loopback egress proxy — the enforcement point. See ARCHITECTURE.md
//! "Egress proxy (proxy.rs)". One instance per fetch, bound to
//! 127.0.0.1:ephemeral only. Obscura's CONNECT (https) and absolute-form
//! (http) requests both land here; every host is resolved and checked
//! *here*, not by the caller, because that is the only place a
//! resolve-then-connect order can defeat DNS rebinding (a hostname that
//! answers public at policy-check time and private at connect time).
//! Every failure mode below fails closed: refuse and close, never proceed.
//!
//! Wire parsing lives in `request.rs`; this file is policy dispatch,
//! connection lifecycle, and the security-critical check order.

mod request;

use std::io::{self, BufReader, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream, ToSocketAddrs};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread;
use std::time::Duration;

use crate::config::{PolicyConfig, SubresourcePolicy};
use crate::policy::{self, Verdict};
use request::{classify, read_body, read_head, Target};

const MAX_HEADER_BYTES: usize = 8 * 1024;
// obscura is the only expected client of this proxy, but a compromised
// subprocess is exactly the threat model here, so bodies are bounded too.
const MAX_BODY_BYTES: usize = 10 * 1024 * 1024;
const MAX_CONCURRENT: usize = 32;
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const HEADER_READ_TIMEOUT: Duration = Duration::from_secs(15);
// Backstop against a stalling or keep-alive upstream: generous relative to
// the ~30s default fetch deadline so it never fires on a normal fetch, but
// bounded so a handler thread (and its concurrency permit) can't be pinned
// on a dead upstream forever.
const UPSTREAM_IDLE_TIMEOUT: Duration = Duration::from_secs(60);

pub struct ProxyPolicy {
    pub policy: PolicyConfig,
    pub subresources: SubresourcePolicy,
    /// Lowercased host of the page being fetched; page-origin lock
    /// compares resolved-target hosts (also lowercased, see
    /// `request::parse_connect_target`/`parse_forward_target`) against this.
    pub page_host: String,
}

/// Injectable DNS resolver so tests can simulate rebinding (a host that
/// resolves to a private IP) without touching real DNS.
pub type Resolver = Arc<dyn Fn(&str, u16) -> io::Result<Vec<SocketAddr>> + Send + Sync>;

#[derive(Debug, Clone)]
pub struct ContactRecord {
    pub host: String,
    pub port: u16,
    pub allowed: bool,
    pub detail: String,
}

pub struct EgressProxy {
    handle: Option<thread::JoinHandle<()>>,
    local_addr: SocketAddr,
    audit: Arc<Mutex<Vec<ContactRecord>>>,
    shutdown: Arc<AtomicBool>,
}

impl EgressProxy {
    pub fn start(policy: ProxyPolicy) -> io::Result<EgressProxy> {
        EgressProxy::start_with_resolver(policy, Arc::new(system_resolve))
    }

    pub fn start_with_resolver(policy: ProxyPolicy, resolver: Resolver) -> io::Result<EgressProxy> {
        // Loopback only, ephemeral port: never bind 0.0.0.0, never a fixed
        // port another process could race to bind first.
        let listener = TcpListener::bind(("127.0.0.1", 0))?;
        let local_addr = listener.local_addr()?;
        let audit = Arc::new(Mutex::new(Vec::new()));
        let shutdown = Arc::new(AtomicBool::new(false));
        let policy = Arc::new(policy);

        let audit_bg = Arc::clone(&audit);
        let shutdown_bg = Arc::clone(&shutdown);
        let handle = thread::spawn(move || accept_loop(listener, policy, resolver, audit_bg, shutdown_bg));

        Ok(EgressProxy {
            handle: Some(handle),
            local_addr,
            audit,
            shutdown,
        })
    }

    pub fn local_addr(&self) -> SocketAddr {
        self.local_addr
    }

    pub fn contacted(&self) -> Vec<ContactRecord> {
        self.audit.lock().unwrap().clone()
    }

    pub fn shutdown(mut self) {
        self.shutdown.store(true, Ordering::SeqCst);
        // accept() is blocking with no timeout; a self-connect is the
        // simplest std-only way to wake it. The shutdown flag is checked
        // before this spurious connection is ever dispatched to a handler.
        let _ = TcpStream::connect(self.local_addr);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

fn system_resolve(host: &str, port: u16) -> io::Result<Vec<SocketAddr>> {
    (host, port).to_socket_addrs().map(|it| it.collect())
}

fn accept_loop(
    listener: TcpListener,
    policy: Arc<ProxyPolicy>,
    resolver: Resolver,
    audit: Arc<Mutex<Vec<ContactRecord>>>,
    shutdown: Arc<AtomicBool>,
) {
    // A pre-filled bounded channel doubles as a counting semaphore: each
    // handler thread must draw a permit before it's spawned and returns it
    // on completion. When all 32 are out, `recv()` blocks the accept loop
    // itself, so excess connections simply wait in the OS backlog.
    let (permit_tx, permit_rx) = mpsc::sync_channel::<()>(MAX_CONCURRENT);
    for _ in 0..MAX_CONCURRENT {
        let _ = permit_tx.send(());
    }

    loop {
        let stream = match listener.accept() {
            Ok((s, _)) => s,
            Err(_) => break,
        };
        if shutdown.load(Ordering::SeqCst) {
            break;
        }
        if permit_rx.recv().is_err() {
            break;
        }
        let policy = Arc::clone(&policy);
        let resolver = Arc::clone(&resolver);
        let audit = Arc::clone(&audit);
        let release = permit_tx.clone();
        thread::spawn(move || {
            // Drop-guarded so a panicking handler still returns its permit
            // — otherwise a single bad connection permanently shrinks the
            // pool below MAX_CONCURRENT.
            let _permit = PermitGuard(release);
            handle_connection(stream, &policy, &resolver, &audit);
        });
    }
}

struct PermitGuard(mpsc::SyncSender<()>);

impl Drop for PermitGuard {
    fn drop(&mut self) {
        let _ = self.0.send(());
    }
}

fn handle_connection(client: TcpStream, policy: &ProxyPolicy, resolver: &Resolver, audit: &Mutex<Vec<ContactRecord>>) {
    let _ = client.set_read_timeout(Some(HEADER_READ_TIMEOUT));
    let Ok(cloned) = client.try_clone() else { return };
    let mut reader = BufReader::new(cloned);

    let head = match read_head(&mut reader) {
        Ok(h) => h,
        Err(_) => return, // malformed / oversize / timed out: close, no response, no panic
    };
    let is_connect = head.method.eq_ignore_ascii_case("CONNECT");
    let body = if is_connect {
        Vec::new()
    } else {
        match read_body(&mut reader, &head.header_lines) {
            Ok(b) => b,
            Err(_) => return,
        }
    };
    // A CONNECT client that doesn't wait for our 200 before writing tunnel
    // bytes (e.g. TLS ClientHello) can have those bytes already sitting in
    // the BufReader's internal buffer, past the "\r\n\r\n" we stopped at.
    // Capture them before `reader` (and its clone of the socket) is
    // dropped, or the start of the tunnel is silently lost.
    let leftover = if is_connect { reader.buffer().to_vec() } else { Vec::new() };
    drop(reader);

    // Tunnels and response bodies can legitimately run long; the read
    // timeout exists only to bound how long a client can stall mid-headers.
    let _ = client.set_read_timeout(None);

    let Some(target) = classify(&head, body) else { return };

    match target {
        Target::Connect { host, port } => handle_connect(client, host, port, leftover, policy, resolver, audit),
        Target::Forward { method, host, port, path, version, header_lines, body } => {
            handle_forward(client, &method, &host, port, &path, &version, &header_lines, &body, policy, resolver, audit)
        }
    }
}

/// The security core. Order matters and every branch is fail-closed:
/// host-list -> page-origin lock -> port allowlist -> resolve -> per-IP
/// private-range check on every resolved address. Only after all pass do
/// we hand back addresses to connect to.
fn evaluate_host(policy: &ProxyPolicy, resolver: &Resolver, host: &str, port: u16) -> Result<Vec<SocketAddr>, (u16, String)> {
    match policy::host_list_verdict(&policy.policy, host) {
        Verdict::Allow => {}
        Verdict::Deny { rule, reason } => return Err((403, format!("{rule}: {reason}"))),
    }

    if policy.subresources == SubresourcePolicy::PageOrigin && host != policy.page_host {
        return Err((
            403,
            format!("policy.page-origin-lock: {host} is not the page host {}", policy.page_host),
        ));
    }

    if !policy::port_allowed(&policy.policy, port) {
        return Err((403, format!("policy.port: port {port} is not in the allowed set")));
    }

    let addrs = match resolver(host, port) {
        Ok(a) if !a.is_empty() => a,
        Ok(_) => return Err((502, format!("dns resolution of {host} returned no addresses"))),
        Err(e) => return Err((502, format!("dns resolution of {host} failed: {e}"))),
    };

    if policy.policy.block_private_networks {
        // Check every resolved address, not just the one we'll connect to:
        // a rebinding host only needs one route to a private IP, and under
        // a blocking policy that alone makes the whole hostname hostile —
        // this is what closes the DNS-rebinding gap literal-IP pre-checks
        // in policy.rs cannot (they never see the resolved address).
        for addr in &addrs {
            if let Some(reason) = policy::ip_block_reason(addr.ip()) {
                return Err((403, format!("policy.private-ip: resolved address {} for {host} is blocked: {reason}", addr.ip())));
            }
        }
    }

    Ok(addrs)
}

/// Connects to one of the addresses `evaluate_host` already vetted. Must
/// not re-resolve the hostname here — that would reopen the rebinding
/// window `evaluate_host` just closed.
fn connect_vetted(addrs: &[SocketAddr]) -> io::Result<TcpStream> {
    let mut last_err = None;
    for addr in addrs {
        match TcpStream::connect_timeout(addr, CONNECT_TIMEOUT) {
            Ok(s) => return Ok(s),
            Err(e) => last_err = Some(e),
        }
    }
    Err(last_err.unwrap_or_else(|| io::Error::new(io::ErrorKind::AddrNotAvailable, "no addresses to connect")))
}

fn status_text(code: u16) -> &'static str {
    if code == 502 { "Bad Gateway" } else { "Forbidden" }
}

fn write_status(stream: &mut TcpStream, code: u16, reason: &str) {
    let _ = stream.write_all(format!("HTTP/1.1 {code} {reason}\r\n\r\n").as_bytes());
}

fn record(audit: &Mutex<Vec<ContactRecord>>, host: &str, port: u16, allowed: bool, detail: &str) {
    audit.lock().unwrap().push(ContactRecord {
        host: host.to_string(),
        port,
        allowed,
        detail: detail.to_string(),
    });
}

fn handle_connect(mut client: TcpStream, host: String, port: u16, leftover: Vec<u8>, policy: &ProxyPolicy, resolver: &Resolver, audit: &Mutex<Vec<ContactRecord>>) {
    match evaluate_host(policy, resolver, &host, port) {
        Ok(addrs) => match connect_vetted(&addrs) {
            Ok(mut upstream) => {
                let _ = upstream.set_read_timeout(Some(UPSTREAM_IDLE_TIMEOUT));
                record(audit, &host, port, true, "connected");
                let established = client.write_all(b"HTTP/1.1 200 Connection Established\r\n\r\n").is_ok();
                // Leftover bytes are the earliest tunnel data and must reach
                // upstream before anything pump() reads off the client, or
                // the tunnel starts corrupted.
                let leftover_ok = leftover.is_empty() || upstream.write_all(&leftover).is_ok();
                if established && leftover_ok {
                    pump(client, upstream);
                }
            }
            Err(e) => {
                record(audit, &host, port, false, &format!("connect failed: {e}"));
                write_status(&mut client, 502, "Bad Gateway");
            }
        },
        Err((code, reason)) => {
            record(audit, &host, port, false, &reason);
            write_status(&mut client, code, status_text(code));
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn handle_forward(
    mut client: TcpStream,
    method: &str,
    host: &str,
    port: u16,
    path: &str,
    version: &str,
    header_lines: &[String],
    body: &[u8],
    policy: &ProxyPolicy,
    resolver: &Resolver,
    audit: &Mutex<Vec<ContactRecord>>,
) {
    match evaluate_host(policy, resolver, host, port) {
        Ok(addrs) => match connect_vetted(&addrs) {
            Ok(mut upstream) => {
                let _ = upstream.set_read_timeout(Some(UPSTREAM_IDLE_TIMEOUT));
                record(audit, host, port, true, "connected");
                if forward_http(&mut upstream, method, path, version, header_lines, body).is_ok() {
                    let mut buf = [0u8; 8192];
                    loop {
                        match upstream.read(&mut buf) {
                            Ok(0) | Err(_) => break,
                            Ok(n) => {
                                if client.write_all(&buf[..n]).is_err() {
                                    break;
                                }
                            }
                        }
                    }
                }
            }
            Err(e) => {
                record(audit, host, port, false, &format!("connect failed: {e}"));
                write_status(&mut client, 502, "Bad Gateway");
            }
        },
        Err((code, reason)) => {
            record(audit, host, port, false, &reason);
            write_status(&mut client, code, status_text(code));
        }
    }
}

fn forward_http(upstream: &mut TcpStream, method: &str, path: &str, version: &str, header_lines: &[String], body: &[u8]) -> io::Result<()> {
    write!(upstream, "{method} {path} {version}\r\n")?;
    for line in header_lines {
        if !is_connection_header(line) {
            write!(upstream, "{line}\r\n")?;
        }
    }
    // We do one request per connection and never reuse the upstream
    // socket, so tell it not to keep-alive: without this a compliant
    // upstream may hold the connection open past its response, and the
    // read loop below would otherwise wait on UPSTREAM_IDLE_TIMEOUT instead
    // of the far cheaper EOF. Any inbound Connection/Proxy-Connection
    // header is dropped above so this is the only one upstream sees.
    write!(upstream, "Connection: close\r\n")?;
    write!(upstream, "\r\n")?;
    if !body.is_empty() {
        upstream.write_all(body)?;
    }
    Ok(())
}

fn is_connection_header(line: &str) -> bool {
    line.split_once(':')
        .map(|(k, _)| {
            let k = k.trim();
            k.eq_ignore_ascii_case("connection") || k.eq_ignore_ascii_case("proxy-connection")
        })
        .unwrap_or(false)
}

/// Bidirectional byte pump for a CONNECT tunnel: one direction on this
/// thread, the other on a spawned thread, each shutting down the other
/// stream's write half on EOF/error so both sides unwind together.
fn pump(client: TcpStream, upstream: TcpStream) {
    let (c_read, u_write) = match (client.try_clone(), upstream.try_clone()) {
        (Ok(c), Ok(u)) => (c, u),
        _ => return,
    };
    let mut u_read = upstream;
    let mut c_write = client;

    let t = thread::spawn(move || {
        let mut c_read = c_read;
        let mut u_write = u_write;
        let mut buf = [0u8; 8192];
        loop {
            match c_read.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    if u_write.write_all(&buf[..n]).is_err() {
                        break;
                    }
                }
            }
        }
        let _ = u_write.shutdown(std::net::Shutdown::Write);
    });

    let mut buf = [0u8; 8192];
    loop {
        match u_read.read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                if c_write.write_all(&buf[..n]).is_err() {
                    break;
                }
            }
        }
    }
    let _ = c_write.shutdown(std::net::Shutdown::Write);
    let _ = t.join();
}

#[cfg(test)]
mod tests;
