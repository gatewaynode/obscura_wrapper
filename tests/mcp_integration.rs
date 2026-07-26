//! End-to-end integration test for the `mcp` subcommand, hermetic (no
//! external network, no real obscura). Mirrors tests/fetch_integration.rs:
//! a stub "browser" curls the target through the wrapper's egress proxy and
//! also emits the OBSCURA_META stderr line, so both the markdown path and
//! the MCP metadata-rendering path get exercised end to end over stdio.
//!
//! Localhost is blocked by the default policy, so the allow case must
//! explicitly opt in; the deny case proves the default still refuses it —
//! and, per the M3 fail-closed contract, that the refusal comes back as a
//! non-empty isError:true tool result, never a silent empty one.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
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

/// Stub obscura: forwards the post-`fetch` URL through `--proxy` via curl
/// (printing the body as "markdown" on stdout), AND emits one
/// `OBSCURA_META {...}` line on stderr so the MCP metadata path is
/// exercised too (mirrors driver.rs's OBSCURA_EMIT_META contract).
fn write_stub(dir: &Path) -> PathBuf {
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
        echo \"OBSCURA_META {\\\"final_url\\\": \\\"$url\\\", \\\"title\\\": \\\"Stub\\\", \\\"status\\\": 200}\" >&2\n\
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
    let dir = std::env::temp_dir().join(format!("obscura-wrapper-mcpit-{}-{}", std::process::id(), name));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn wrapper_bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_obscura-wrapper"))
}

/// Spawn `obscura-wrapper mcp` with the given args, feed it an `initialize`
/// line followed by a `tools/call` fetch line for `url`, close stdin, and
/// return the parsed JSON of every response line (stdout).
fn run_mcp_session(args: &[&str], url: &str) -> Vec<serde_json::Value> {
    let mut child = Command::new(wrapper_bin())
        .arg("mcp")
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();

    let mut stdin = child.stdin.take().unwrap();
    let init = r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}"#;
    let call = format!(
        r#"{{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{{"name":"fetch","arguments":{{"url":"{url}"}}}}}}"#
    );
    writeln!(stdin, "{init}").unwrap();
    writeln!(stdin, "{call}").unwrap();
    drop(stdin); // close stdin -> EOF -> server exits after draining

    let stdout = child.stdout.take().unwrap();
    let responses: Vec<serde_json::Value> = BufReader::new(stdout)
        .lines()
        .map_while(Result::ok)
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str(&l).unwrap_or_else(|e| panic!("bad JSON line {l:?}: {e}")))
        .collect();

    let status = child.wait().unwrap();
    assert!(status.success(), "mcp server should exit 0 on clean stdin EOF");
    responses
}

#[test]
fn mcp_fetch_allows_and_returns_content_with_metadata() {
    if !curl_available() {
        eprintln!("skipping: /usr/bin/curl not available");
        return;
    }
    let dir = scratch("allow");
    let stub = write_stub(&dir);
    let port = start_origin();

    let cfg = dir.join("guardrails.toml");
    std::fs::write(
        &cfg,
        format!("[policy]\nmode = \"allowlist\"\nallow = [\"127.0.0.1\"]\nblock_private_networks = false\nallowed_ports = [{port}]\n"),
    )
    .unwrap();

    let url = format!("http://127.0.0.1:{port}/");
    let cfg_str = cfg.display().to_string();
    let stub_str = stub.display().to_string();
    let responses = run_mcp_session(&["--config", &cfg_str, "--obscura-bin", &stub_str], &url);

    assert_eq!(responses.len(), 2, "expected initialize + tools/call responses: {responses:?}");
    assert_eq!(responses[0]["result"]["serverInfo"]["name"], "obscura");

    let call = &responses[1];
    assert_eq!(call["result"]["isError"], false, "unexpected error result: {call}");
    let text = call["result"]["content"][0]["text"].as_str().unwrap();
    assert!(text.contains(SENTINEL), "markdown should contain served content: {text}");
    assert!(text.contains("final_url"), "metadata block missing: {text}");
    assert!(text.contains("status: 200") || text.contains("http_status: 200"), "metadata missing status: {text}");

    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn mcp_fetch_denies_loopback_under_default_policy_never_silent() {
    let dir = scratch("deny");
    let stub = write_stub(&dir);
    let port = start_origin();

    // No --config: default policy blocks private networks.
    let url = format!("http://127.0.0.1:{port}/");
    let stub_str = stub.display().to_string();
    let responses = run_mcp_session(&["--obscura-bin", &stub_str], &url);

    assert_eq!(responses.len(), 2, "expected initialize + tools/call responses: {responses:?}");
    let call = &responses[1];
    assert_eq!(call["result"]["isError"], true, "denial must be isError:true: {call}");
    let text = call["result"]["content"][0]["text"].as_str().unwrap();
    assert!(!text.is_empty(), "denial must never be a silent empty result");
    assert!(text.contains("policy.private-ip"), "expected private-ip denial: {text}");
    assert!(!text.contains(SENTINEL), "no content should leak on denial");

    std::fs::remove_dir_all(&dir).ok();
}
