//! Obscura subprocess driver. See ARCHITECTURE.md "Subprocess driver
//! (driver.rs)". Spawns and supervises one `obscura fetch` invocation under
//! hard limits the subprocess cannot itself be trusted to honor: a fresh
//! storage dir, a stripped environment, a byte-capped stdout, and a
//! deadline kill that fires even if obscura's own `--timeout` fails.

use std::io::{self, Read};
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::process::{ChildStderr, ChildStdout, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

// A hostile page's own stderr chatter is otherwise unbounded.
const STDERR_CAP_BYTES: usize = 64 * 1024;
const POLL_INTERVAL: Duration = Duration::from_millis(25);
const STDOUT_CHUNK: usize = 8 * 1024;

pub struct DriverConfig {
    pub obscura_bin: PathBuf,
    pub url: String,
    pub proxy_addr: SocketAddr,
    pub timeout_s: u32,
    pub grace: Duration,
    pub max_response_bytes: u64,
    pub js_heap_mb: u32,
    pub stealth: bool,
    pub user_agent: String,
    pub storage_root: PathBuf,
}

pub struct FetchOutput {
    pub markdown: Vec<u8>,
    pub stderr: String,
    pub exit_code: Option<i32>,
    pub truncated: bool,
    pub timed_out: bool,
    pub elapsed: Duration,
    pub final_url: Option<String>,
    pub title: Option<String>,
    pub http_status: Option<u16>,
}

static STORAGE_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Exact, ordered argument vector for `obscura fetch`. Pure and I/O-free so
/// the dangerous-flag-absence and safe-flag-presence guarantees are
/// testable without a subprocess. `--allow-private-network` must never
/// appear here — that flag disables obscura's own SSRF block.
fn build_args(cfg: &DriverConfig, storage_dir: &Path) -> Vec<String> {
    // `--v8-flags` is a GLOBAL obscura option (not a `fetch` subcommand
    // flag), so it must precede the subcommand or obscura rejects it. The
    // rest are fetch-level flags and follow the subcommand + URL.
    let mut args = vec![
        "--v8-flags".to_string(),
        format!("--max-old-space-size={}", cfg.js_heap_mb),
        "fetch".to_string(),
        cfg.url.clone(),
        "--dump".to_string(),
        "markdown".to_string(),
        "--quiet".to_string(),
        "--timeout".to_string(),
        cfg.timeout_s.to_string(),
        "--proxy".to_string(),
        format!("http://{}", cfg.proxy_addr),
        "--storage-dir".to_string(),
        storage_dir.display().to_string(),
    ];
    if cfg.stealth {
        args.push("--stealth".to_string());
    }
    if !cfg.user_agent.is_empty() {
        args.push("--user-agent".to_string());
        args.push(cfg.user_agent.clone());
    }
    args
}

fn fresh_storage_dir(root: &Path) -> io::Result<PathBuf> {
    let n = STORAGE_COUNTER.fetch_add(1, Ordering::Relaxed);
    let pid = std::process::id();
    let dir = root.join(format!("obscura-fetch-{pid}-{n}"));
    std::fs::create_dir_all(&dir)?;
    Ok(dir)
}

/// Spawn `obscura fetch` and supervise it to completion, kill, or deadline.
/// The per-fetch storage dir is always removed before returning, on every
/// exit path, so a killed or errored fetch never leaks state to the next.
pub fn run(cfg: &DriverConfig) -> io::Result<FetchOutput> {
    let storage_dir = fresh_storage_dir(&cfg.storage_root)?;
    let result = run_inner(cfg, &storage_dir);
    let _ = std::fs::remove_dir_all(&storage_dir);
    result
}

fn run_inner(cfg: &DriverConfig, storage_dir: &Path) -> io::Result<FetchOutput> {
    let args = build_args(cfg, storage_dir);

    let mut command = Command::new(&cfg.obscura_bin);
    command.args(&args);
    // obscura reads OBSCURA_* env vars (proxy, stealth, and notably
    // OBSCURA_ALLOW_PRIVATE_NETWORK) that would silently override the
    // flags above if inherited from the caller's shell. Everything
    // obscura needs is passed explicitly by flag, so the environment is
    // wiped rather than filtered.
    command.env_clear();
    command.env("PATH", "/usr/bin:/bin");
    // Opt into obscura's structured metadata line (patch 0001): one
    // `OBSCURA_META {json}` line on stderr carrying final_url/title/status.
    // Safe to set under env_clear — it only enables reporting, grants nothing.
    command.env("OBSCURA_EMIT_META", "1");
    command.stdin(Stdio::null());
    command.stdout(Stdio::piped());
    command.stderr(Stdio::piped());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        // Isolates signal delivery between us and the child; termination
        // is still done directly via Child::kill, not a group signal.
        command.process_group(0);
    }

    let start = Instant::now();
    let mut child = command.spawn()?;
    let stdout = child.stdout.take().expect("stdout is piped");
    let stderr = child.stderr.take().expect("stderr is piped");

    let truncated = Arc::new(AtomicBool::new(false));
    let kill_requested = Arc::new(AtomicBool::new(false));

    let max_bytes = cfg.max_response_bytes;
    let truncated_bg = Arc::clone(&truncated);
    let kill_bg = Arc::clone(&kill_requested);
    let stdout_handle = thread::spawn(move || drain_stdout(stdout, max_bytes, &truncated_bg, &kill_bg));
    let stderr_handle = thread::spawn(move || drain_stderr(stderr));

    let deadline = start + Duration::from_secs(cfg.timeout_s as u64) + cfg.grace;
    let mut timed_out = false;

    let exit_status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        let now = Instant::now();
        if now >= deadline || kill_requested.load(Ordering::SeqCst) {
            // Distinguish the deadline from a mere byte-cap kill: only the
            // former is a timeout from the caller's point of view.
            if now >= deadline {
                timed_out = true;
            }
            let _ = child.kill();
            break child.wait()?;
        }
        thread::sleep(POLL_INTERVAL);
    };

    let elapsed = start.elapsed();
    // Readers hit EOF once the child is dead (killed or exited), so these
    // joins cannot hang past the loop above.
    let markdown = stdout_handle.join().unwrap_or_default();
    let stderr_bytes = stderr_handle.join().unwrap_or_default();
    let stderr_str = String::from_utf8_lossy(&stderr_bytes).into_owned();
    let (final_url, title, http_status, stderr_str) = extract_meta(&stderr_str);

    Ok(FetchOutput {
        markdown,
        stderr: stderr_str,
        exit_code: exit_status.code(),
        truncated: truncated.load(Ordering::SeqCst),
        timed_out,
        elapsed,
        final_url,
        title,
        http_status,
    })
}

/// Reads stdout to EOF, capping the retained bytes at `max_bytes`. Once the
/// cap is hit, reading continues but bytes are discarded: this keeps the
/// pipe draining so the child can never block on a full stdout buffer
/// before the supervisor loop notices `kill_requested` and kills it.
fn drain_stdout(mut stdout: ChildStdout, max_bytes: u64, truncated: &AtomicBool, kill_requested: &AtomicBool) -> Vec<u8> {
    let cap = max_bytes as usize;
    let mut buf = Vec::new();
    let mut chunk = [0u8; STDOUT_CHUNK];
    loop {
        let n = match stdout.read(&mut chunk) {
            Ok(0) | Err(_) => break,
            Ok(n) => n,
        };
        if buf.len() < cap {
            let take = (cap - buf.len()).min(n);
            buf.extend_from_slice(&chunk[..take]);
            if buf.len() >= cap {
                truncated.store(true, Ordering::SeqCst);
                kill_requested.store(true, Ordering::SeqCst);
            }
        }
    }
    buf
}

fn drain_stderr(mut stderr: ChildStderr) -> Vec<u8> {
    let mut buf = Vec::new();
    let mut chunk = [0u8; STDOUT_CHUNK];
    loop {
        let n = match stderr.read(&mut chunk) {
            Ok(0) | Err(_) => break,
            Ok(n) => n,
        };
        if buf.len() < STDERR_CAP_BYTES {
            let take = (STDERR_CAP_BYTES - buf.len()).min(n);
            buf.extend_from_slice(&chunk[..take]);
        }
    }
    buf
}

/// Extract obscura's opt-in `OBSCURA_META {json}` line from captured stderr.
/// Returns (final_url, title, http_status, stderr_without_meta_line). Fail-safe:
/// any parse failure yields all-None and leaves stderr untouched — we never
/// emit a guessed/wrong value. Only the FIRST well-formed line is honored.
fn extract_meta(stderr: &str) -> (Option<String>, Option<String>, Option<u16>, String) {
    for line in stderr.lines() {
        if let Some(rest) = line.strip_prefix("OBSCURA_META ") {
            if let Ok(v) = serde_json::from_str::<serde_json::Value>(rest.trim()) {
                let final_url = v.get("final_url").and_then(|x| x.as_str()).map(str::to_string);
                let title = v.get("title").and_then(|x| x.as_str()).map(str::to_string);
                let http_status = v.get("status").and_then(|x| x.as_u64())
                    .filter(|n| *n <= u16::MAX as u64).map(|n| n as u16);
                // Strip the meta line from the surfaced stderr so the audit
                // stream stays human-readable diagnostics only.
                let cleaned: String = stderr.lines().filter(|l| !l.starts_with("OBSCURA_META ")).collect::<Vec<_>>().join("\n");
                return (final_url, title, http_status, cleaned);
            }
        }
    }
    (None, None, None, stderr.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;
    use std::sync::atomic::AtomicU64 as TestCounter;

    static TEST_COUNTER: TestCounter = TestCounter::new(0);

    /// Unique scratch dir per test, under std::env::temp_dir(), no
    /// tempfile crate — mirrors config.rs's test helper.
    fn scratch_dir() -> PathBuf {
        let n = TEST_COUNTER.fetch_add(1, Ordering::Relaxed);
        let pid = std::process::id();
        let dir = std::env::temp_dir().join(format!("obscura-wrapper-driver-test-{pid}-{n}"));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn write_stub(dir: &Path, name: &str, script: &str) -> PathBuf {
        let path = dir.join(name);
        std::fs::write(&path, script).unwrap();
        let mut perms = std::fs::metadata(&path).unwrap().permissions();
        perms.set_mode(0o755);
        std::fs::set_permissions(&path, perms).unwrap();
        path
    }

    fn base_cfg(obscura_bin: PathBuf, storage_root: PathBuf) -> DriverConfig {
        DriverConfig {
            obscura_bin,
            url: "https://example.com/".to_string(),
            proxy_addr: "127.0.0.1:38080".parse().unwrap(),
            timeout_s: 30,
            grace: Duration::from_secs(5),
            max_response_bytes: 2_000_000,
            js_heap_mb: 256,
            stealth: false,
            user_agent: String::new(),
            storage_root,
        }
    }

    #[test]
    fn build_args_baseline() {
        let cfg = base_cfg(PathBuf::from("/usr/bin/obscura"), PathBuf::from("/tmp/root"));
        let storage_dir = PathBuf::from("/tmp/root/obscura-fetch-1-1");
        let args = build_args(&cfg, &storage_dir);
        let expected = vec![
            "--v8-flags".to_string(),
            "--max-old-space-size=256".to_string(),
            "fetch".to_string(),
            "https://example.com/".to_string(),
            "--dump".to_string(),
            "markdown".to_string(),
            "--quiet".to_string(),
            "--timeout".to_string(),
            "30".to_string(),
            "--proxy".to_string(),
            "http://127.0.0.1:38080".to_string(),
            "--storage-dir".to_string(),
            storage_dir.display().to_string(),
        ];
        assert_eq!(args, expected);
        assert!(!args.contains(&"--allow-private-network".to_string()));
    }

    #[test]
    fn build_args_stealth_toggle() {
        let mut cfg = base_cfg(PathBuf::from("/usr/bin/obscura"), PathBuf::from("/tmp/root"));
        let storage_dir = PathBuf::from("/tmp/root/x");

        cfg.stealth = true;
        assert!(build_args(&cfg, &storage_dir).iter().any(|a| a == "--stealth"));

        cfg.stealth = false;
        assert!(!build_args(&cfg, &storage_dir).iter().any(|a| a == "--stealth"));
    }

    #[test]
    fn build_args_user_agent_toggle() {
        let mut cfg = base_cfg(PathBuf::from("/usr/bin/obscura"), PathBuf::from("/tmp/root"));
        let storage_dir = PathBuf::from("/tmp/root/x");

        cfg.user_agent = "custom-ua/1.0".to_string();
        let with_ua = build_args(&cfg, &storage_dir);
        let idx = with_ua.iter().position(|a| a == "--user-agent").expect("--user-agent present");
        assert_eq!(with_ua[idx + 1], "custom-ua/1.0");

        cfg.user_agent = String::new();
        assert!(!build_args(&cfg, &storage_dir).iter().any(|a| a == "--user-agent"));
    }

    #[test]
    fn captures_markdown_stdout() {
        let dir = scratch_dir();
        let bin = write_stub(&dir, "obscura", "#!/bin/sh\necho STUB_MARKDOWN_OUTPUT\n");
        let storage_root = dir.join("storage");
        std::fs::create_dir_all(&storage_root).unwrap();
        let cfg = base_cfg(bin, storage_root);

        let out = run(&cfg).unwrap();
        assert!(String::from_utf8_lossy(&out.markdown).contains("STUB_MARKDOWN_OUTPUT"));
        assert!(!out.truncated);
        assert!(!out.timed_out);
        assert_eq!(out.exit_code, Some(0));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn enforces_byte_cap() {
        let dir = scratch_dir();
        // A pure-builtin infinite loop (no forked `yes`/external process):
        // Child::kill only signals the immediate child pid, so the stub
        // must never fork, or a forked grandchild could outlive the kill
        // and keep the stdout pipe open past EOF. This never terminates on
        // its own, proving the cap is what stops it.
        let bin = write_stub(&dir, "obscura", "#!/bin/sh\nwhile :; do echo 0123456789abcdef0123456789abcdef; done\n");
        let storage_root = dir.join("storage");
        std::fs::create_dir_all(&storage_root).unwrap();
        let mut cfg = base_cfg(bin, storage_root);
        cfg.max_response_bytes = 4096;

        let start = Instant::now();
        let out = run(&cfg).unwrap();
        let took = start.elapsed();

        assert!(out.truncated);
        assert!(out.markdown.len() <= 4096 && !out.markdown.is_empty());
        assert!(took < Duration::from_secs(5), "cap should short-circuit well before the 30s deadline, took {took:?}");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn kills_on_deadline() {
        let dir = scratch_dir();
        // Same no-fork constraint as above: a busy-loop instead of an
        // external `sleep`, so this is the exact pid Child::kill signals.
        let bin = write_stub(&dir, "obscura", "#!/bin/sh\nwhile :; do :; done\n");
        let storage_root = dir.join("storage");
        std::fs::create_dir_all(&storage_root).unwrap();
        let mut cfg = base_cfg(bin, storage_root);
        cfg.timeout_s = 1;
        cfg.grace = Duration::from_millis(300);

        let out = run(&cfg).unwrap();
        assert!(out.timed_out);
        assert!(out.elapsed >= Duration::from_millis(900), "elapsed {:?}", out.elapsed);
        assert!(out.elapsed < Duration::from_secs(5), "elapsed {:?}", out.elapsed);
        // SIGKILL leaves no exit code, evidence the process was killed
        // rather than exiting on its own after `sleep 30`.
        assert!(out.exit_code.is_none(), "expected signal-killed process, got exit_code={:?}", out.exit_code);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn clears_environment() {
        let dir = scratch_dir();
        let bin = write_stub(&dir, "obscura", "#!/bin/sh\nenv\n");
        let storage_root = dir.join("storage");
        std::fs::create_dir_all(&storage_root).unwrap();
        let cfg = base_cfg(bin, storage_root);

        assert!(std::env::var("HOME").is_ok(), "test precondition: parent process has HOME set");

        let out = run(&cfg).unwrap();
        let env_dump = String::from_utf8_lossy(&out.markdown);
        assert!(env_dump.contains("PATH=/usr/bin:/bin"), "env dump: {env_dump}");
        assert!(!env_dump.contains("HOME="), "inherited HOME leaked into child env: {env_dump}");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn fresh_storage_dir_removed() {
        let dir = scratch_dir();
        let script = "#!/bin/sh\n\
            prev=\"\"\n\
            for arg in \"$@\"; do\n\
            \x20 if [ \"$prev\" = \"--storage-dir\" ]; then\n\
            \x20   if [ -d \"$arg\" ]; then\n\
            \x20     echo \"STORAGE_DIR_EXISTS=$arg\"\n\
            \x20   else\n\
            \x20     echo \"STORAGE_DIR_MISSING=$arg\"\n\
            \x20   fi\n\
            \x20 fi\n\
            \x20 prev=\"$arg\"\n\
            done\n";
        let bin = write_stub(&dir, "obscura", script);
        let storage_root = dir.join("storage");
        std::fs::create_dir_all(&storage_root).unwrap();
        let cfg = base_cfg(bin, storage_root);

        let out = run(&cfg).unwrap();
        let output = String::from_utf8_lossy(&out.markdown);
        let line = output
            .lines()
            .find(|l| l.starts_with("STORAGE_DIR_EXISTS="))
            .expect("storage dir must exist while the child runs");
        let storage_dir = line.trim_start_matches("STORAGE_DIR_EXISTS=");
        assert!(!Path::new(storage_dir).exists(), "storage dir must be removed after run() returns");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn extract_meta_parses_well_formed_line() {
        let stderr = "some diagnostic\nOBSCURA_META {\"final_url\": \"https://example.com/\", \"title\": \"Example\", \"status\": 200}\nmore diagnostic\n";
        let (final_url, title, http_status, cleaned) = extract_meta(stderr);
        assert_eq!(final_url.as_deref(), Some("https://example.com/"));
        assert_eq!(title.as_deref(), Some("Example"));
        assert_eq!(http_status, Some(200));
        assert!(!cleaned.contains("OBSCURA_META"), "cleaned stderr still has meta line: {cleaned}");
        assert!(cleaned.contains("some diagnostic") && cleaned.contains("more diagnostic"));
    }

    #[test]
    fn extract_meta_malformed_json_is_all_none_and_stderr_unchanged() {
        let stderr = "OBSCURA_META {not valid json\nother line\n";
        let (final_url, title, http_status, cleaned) = extract_meta(stderr);
        assert_eq!(final_url, None);
        assert_eq!(title, None);
        assert_eq!(http_status, None);
        assert_eq!(cleaned, stderr, "malformed line must leave stderr untouched");
    }

    #[test]
    fn extract_meta_absent_line_is_all_none() {
        let stderr = "no meta here at all\n";
        let (final_url, title, http_status, cleaned) = extract_meta(stderr);
        assert_eq!(final_url, None);
        assert_eq!(title, None);
        assert_eq!(http_status, None);
        assert_eq!(cleaned, stderr);
    }

    #[test]
    fn extract_meta_null_status_leaves_status_none_but_keeps_other_fields() {
        let stderr = "OBSCURA_META {\"final_url\": \"https://example.com/\", \"title\": \"T\", \"status\": null}\n";
        let (final_url, title, http_status, _cleaned) = extract_meta(stderr);
        assert_eq!(final_url.as_deref(), Some("https://example.com/"));
        assert_eq!(title.as_deref(), Some("T"));
        assert_eq!(http_status, None);
    }
}
