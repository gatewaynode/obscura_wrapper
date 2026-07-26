# Patch 0001 — env-gated page metadata emission

**Status:** applied to `src-obscura/` · **Authorized:** user checkpoint 2026-07-25 (M3 metadata decision)
**Load-bearing:** YES — touches navigation/networking + the CLI output path.
**Upstream pin:** `e314b9b`

## Why

The wrapper's `fetch` MCP tool reports `final_url`, `title`, and `http_status` in
its metadata block. Obscura's rendered `--dump markdown` path exposes the final
URL and title on the `Page` object but **not** the main-document HTTP status
(there is no status field on `Page`; only the raw `--dump original` path builds an
`obscura_net::Response` with a status). Rather than parse obscura's human-readable
`Page loaded:` stderr line (brittle) or fabricate a status, this patch captures the
final main-document status and emits all three as one machine-readable line —
**only when `OBSCURA_EMIT_META` is set**, so default obscura output is unchanged.

## Design

- Default CLI behavior is byte-for-byte identical (gate is an env var, off by default).
- stdout stays the pure dump payload; the metadata line goes to **stderr**.
- `status` follows the redirect chain (captured from the settled `response`, whose
  `redirected_from` holds the chain and whose `url`/`status` are the final ones).
- The wrapper opts in by adding `OBSCURA_EMIT_META=1` to the driver's (otherwise
  `env_clear()`'d) subprocess environment.

## Hunks

### 1. `crates/obscura-browser/src/page.rs` — add `status` field to `Page`
After `pub title: String,`:
```rust
    /// HTTP status of the final main-document response (after any redirect
    /// chain), or `None` before the first navigation / for about:blank and
    /// preload-only navigations. Set in `navigate_single`.
    pub status: Option<u16>,
```

### 2. `crates/obscura-browser/src/page.rs` — init in `Page::new`
After `title: String::new(),`:
```rust
            status: None,
```

### 3. `crates/obscura-browser/src/page.rs` — capture in `navigate_single`
Immediately after the `record_network_event_with_body(...)` call, before the
`if !response.redirected_from.is_empty()` block:
```rust
        // Final main-document status (the http client follows redirects, so
        // `response` here is the settled response — see `redirected_from`).
        self.status = Some(response.status);
```

### 4. `crates/obscura-cli/src/main.rs` — emit line in `run_fetch`
Immediately before `let rendered = match dump {`:
```rust
    if std::env::var_os("OBSCURA_EMIT_META").is_some() {
        let meta = serde_json::json!({
            "final_url": page.url_string(),
            "title": page.title,
            "status": page.status,
        });
        eprintln!("OBSCURA_META {}", meta);
    }
```

## Wire format

One stderr line: `OBSCURA_META {json}` where json = `{"final_url": string,
"title": string, "status": number|null}`. `status` is `null` for about:/data:
or if navigation never produced a main response.

## Verification (2026-07-25)

- Env unset → `grep -c OBSCURA_META` on stderr = 0 (default unchanged).
- `OBSCURA_EMIT_META=1 … example.com` → `{"final_url":"https://example.com/","title":"Example Domain","status":200}`, stdout still `# Example Domain`.
- `OBSCURA_EMIT_META=1 … http://github.com/` → `final_url:"https://github.com/"` (redirect followed), status 200.

## M5 follow-up

`source-tracker/sync.sh` + `apply.sh` (M5) will formalize this as a `git apply`-able
diff against the freshly-synced pristine tree and re-apply it on upstream bumps.
Until then, this record + the in-tree edits are the source of truth.
