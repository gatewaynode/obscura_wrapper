//! End-to-end integration test for the `fetch` subcommand, hermetic (no
//! external network, no real obscura). A stub "browser" (a shell script that
//! curls the target *through the wrapper's egress proxy*) stands in for
//! obscura, so this exercises the real config→policy→proxy→driver→emit path
//! and the proxy's forward tunnel against a local origin.
//!
//! Localhost is blocked by the default policy on purpose, so the allow case
//! must explicitly opt in (allowlist 127.0.0.1 + block_private_networks =
//! false); the deny case proves the default still refuses it.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::thread;

const SENTINEL: &str = "SENTINEL_CONTENT_9f3a";

fn curl_available() -> bool {
    Path::new("/usr/bin/curl").exists()
}

/// A local origin server on 127.0.0.1:0 that answers every request with a
/// fixed HTML body. Runs until the process exits (daemon thread).
fn start_origin() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut s) = stream else { continue };
            thread::spawn(move || {
                let mut buf = [0u8; 2048];
                let _ = s.read(&mut buf); // drain request; content is fixed
                let body = format!("<html><body><h1>{SENTINEL}</h1></body></html>");
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                let _ = s.write_all(resp.as_bytes());
            });
        }
    });
    port
}

fn write_stub(dir: &Path) -> PathBuf {
    // Ignores obscura's flags except --proxy and the post-`fetch` URL, then
    // curls that URL through the proxy and prints the body as "markdown".
    let script = "#!/bin/sh\n\
        proxy=\"\"\n\
        url=\"\"\n\
        prev=\"\"\n\
        seen_fetch=0\n\
        for a in \"$@\"; do\n\
        \x20 if [ \"$prev\" = \"--proxy\" ]; then proxy=\"$a\"; fi\n\
        \x20 if [ \"$seen_fetch\" = \"1\" ] && [ -z \"$url\" ]; then url=\"$a\"; fi\n\
        \x20 if [ \"$a\" = \"fetch\" ]; then seen_fetch=1; fi\n\
        \x20 prev=\"$a\"\n\
        done\n\
        curl -s -x \"$proxy\" \"$url\"\n";
    let path = dir.join("stub-obscura");
    std::fs::write(&path, script).unwrap();
    use std::os::unix::fs::PermissionsExt;
    let mut perms = std::fs::metadata(&path).unwrap().permissions();
    perms.set_mode(0o755);
    std::fs::set_permissions(&path, perms).unwrap();
    path
}

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("obscura-wrapper-it-{}-{}", std::process::id(), name));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn wrapper_bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_obscura-wrapper"))
}

#[test]
fn fetch_allows_and_returns_content_through_proxy() {
    if !curl_available() {
        eprintln!("skipping: /usr/bin/curl not available");
        return;
    }
    let dir = scratch("allow");
    let stub = write_stub(&dir);
    let port = start_origin();

    // Opt in explicitly: localhost is blocked by default, so an allowlist +
    // disabling the private-network block is required to reach it.
    let cfg = dir.join("guardrails.toml");
    std::fs::write(&cfg, format!("[policy]\nmode = \"allowlist\"\nallow = [\"127.0.0.1\"]\nblock_private_networks = false\nallowed_ports = [{port}]\n")).unwrap();

    let out = Command::new(wrapper_bin())
        .arg("fetch")
        .arg(format!("http://127.0.0.1:{port}/"))
        .arg("--config")
        .arg(&cfg)
        .arg("--obscura-bin")
        .arg(&stub)
        .output()
        .unwrap();

    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "expected success; stderr:\n{stderr}");
    assert!(stdout.contains(SENTINEL), "markdown should contain served content; got:\n{stdout}\nstderr:\n{stderr}");
    // The proxy audit log (on stderr) must show the allowed origin.
    assert!(stderr.contains("127.0.0.1") && stderr.contains("allow"), "audit log missing allowed host:\n{stderr}");

    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn fetch_denies_loopback_under_default_policy() {
    let dir = scratch("deny");
    let stub = write_stub(&dir);
    let port = start_origin();

    // No --config: default policy blocks private networks. The fetch must be
    // refused at the pre-check, before the stub is ever spawned.
    let out = Command::new(wrapper_bin())
        .arg("fetch")
        .arg(format!("http://127.0.0.1:{port}/"))
        .arg("--obscura-bin")
        .arg(&stub)
        .output()
        .unwrap();

    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(1), "policy denial should exit 1; stderr:\n{stderr}");
    assert!(stderr.contains("policy.private-ip"), "expected private-ip denial:\n{stderr}");
    assert!(!stdout.contains(SENTINEL), "no content should be returned on denial");

    std::fs::remove_dir_all(&dir).ok();
}
