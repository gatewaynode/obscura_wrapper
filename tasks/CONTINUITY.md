# CONTINUITY — updated 2026-07-25 (M2 fully closed)

**STATUS: tree GREEN — 99 unit + 2 integration tests pass, clean build. M0/M1/M2 fully done (port allowlist landed + verified live). Next entry point: M3 (pipeline + MCP).**

Read alongside `CLAUDE.md`, `PRD.md` (v0.1 accepted, answers inline in Resolved Decisions), `ARCHITECTURE.md` (derived, current), `tasks/TODO.md` (M0 checked off with findings inline).

## Where we are

M0 (spike/validation milestone) is **complete**. All four spikes run against a real built binary:

- Obscura builds clean from `src-obscura/` → `src-obscura/target/release/obscura` (62 MB, `obscura 0.1.0`, upstream pin `e314b9b`).
- **S1 PASS**: `--proxy` captures all Obscura egress; CONNECT targets arrive as unresolved hostnames → the per-fetch loopback proxy with resolve-then-check (ARCHITECTURE `proxy.rs`) is viable exactly as designed. Obscura never fetches images/beacons at all. Harness: `tests/spikes/s1/run_spike.sh` (re-runnable).
- **S2 DONE**: `tests/spikes/s2/RESULTS.md` has the comparison table. Obscura reliability 9/10 vs WebFetch 5/10, but full-page markdown often exceeds WebFetch's summarized output (Wikipedia 54.5k vs 1.3k tokens). Stealth-off cost measured: stackoverflow (Cloudflare challenge), figma (timeout).
- **S3 PASS**: `plugin/` contains a WORKING plugin skeleton (manifest, PreToolUse WebFetch-deny hook, python stub MCP server at `plugin/mcp_stub/server.py` that shells to the real binary). Verified in a live headless session: model pivoted from denied WebFetch to `mcp__plugin_obscura-wrapper_obscura__fetch` and returned correct content. Test command: `claude --plugin-dir "$PWD/plugin" --model haiku -p "..." --output-format stream-json --allowedTools "WebFetch,mcp__plugin_obscura-wrapper_obscura__fetch"`.
- **S4 DONE**: no JS-off switch upstream; `Page.js` is `Option<...>` (None until `page.rs:365`) so an `OBSCURA_DISABLE_JS` env gate is a ~3-line idiomatic patch. Recommended: defer `javascript=false` in v0, maybe propose patch upstream. M2 checkpoint.

## Resolved (2026-07-25, post-compact)

1. **PRD G2 amendment**: user REJECTED the proposed `max_response_tokens` cap — content-dense pages (legal text) are legitimately heavy and must arrive in full. G2 amended instead: efficiency = markdown vs. raw page HTML (boilerplate stripping), no output token cap, `max_response_bytes` stays a resource-abuse cap only. PRD updated (Goals + Success Criteria).
2. Git: user commits/pushes themselves — do not run git for them.
3. M1 complete: config.rs/policy.rs/urlparse.rs/main.rs, 62 tests green, deps approved+pinned (serde =1.0.228, serde_json =1.0.150, toml =1.1.2, clap =4.6.1). Adversarial review caught 3 fail-open URL-layer holes (trailing-dot bypass, WHATWG numeric-host differential, invalid bracketed IPv6); fixed with regression tests.

4. **M2 COMPLETE (enforcement path)** — all three modules built, reviewed, and verified end-to-end:
   - `src/proxy/` (mod.rs + request.rs): loopback egress proxy, resolve-then-check every resolved IP (rebinding defense), page-origin lock, per-fetch audit log. Review fixed a denylist-bypass (host normalization now shared via `urlparse::normalize_host`) + 3 robustness bugs.
   - `src/driver.rs`: hardened obscura subprocess. `env_clear()` is the guardrail (strips `OBSCURA_ALLOW_PRIVATE_NETWORK`). `build_args` proves `--allow-private-network` never emitted. Watchdog deadline kill, stdout byte-cap, fresh storage dir.
   - `src/fetch.rs` + `main.rs fetch`: the seam (I coded it). **Verified with real obscura on https://example.com/ → 168 bytes clean markdown, exit 0.** Hermetic `tests/fetch_integration.rs` (curl-stub) covers allow + deny. **90 unit + 2 integration tests green.**
   - Gotcha fixed: `--v8-flags` is a GLOBAL obscura arg (before `fetch`), not a subcommand arg — unit tests passed but real exec failed. See LESSONS.md.

## Port allowlist — DONE (2026-07-25)
Landed in one pass, subagent-built + adversarially reviewed. `PolicyConfig.allowed_ports: Vec<u16>` default `[80, 443, 8080, 8443]`; validate rejects port 0; empty list = deny-all (fail-closed, legal). `policy::port_allowed` shared by `evaluate` (after private-ip block, before host-list; effective port = `parsed.port.unwrap_or(443|80 by scheme)`, rule `policy.port`) and proxy `evaluate_host` (after page-origin lock, **before DNS resolve** so a disallowed port never triggers a lookup). Six proxy tests that CONNECT/GET to ephemeral origin ports now push `origin_addr.port()` into `allowed_ports`; deny-integration test still asserts `policy.private-ip` (private-ip check precedes the port check). Verified: 99 unit + 2 integration green; live CLI `example.com:443` → 168 bytes exit 0, `example.com:8081` → `denied [policy.port]` exit 1 (obscura never spawned). **M2 fully closed.**

## Next: M3 (pipeline + MCP). `pipeline.rs` + `filters.rs` (RetrievedDoc, ContentFilter trait choke point, audit-log filter, G4 test that stub sees 100% of content); `mcp.rs` (stdio JSON-RPC exposing `fetch`, replacing the python stub). NOTE: serde/serde_json/toml already added+approved in M1, but M3's dependency checkpoint (per TODO) is already satisfied — no new deps needed for M3 unless MCP proves it. Delegation protocol holds: subagent-build, adversarial-review (6+ real bugs caught so far). javascript=false / OBSCURA_DISABLE_JS patch is still a deferred M2/M3-era checkpoint (currently v0 rejects javascript=false at config validation, which is correct).

## Gotchas / facts learned

- `src-obscura/.git` was REMOVED (user decision) — it's plain vendored source now; upstream tracking only via git-ignored `source-tracker/obscura/` clone (`h4ckf0r0day/obscura`, pinned e314b9b). `.gitignore` covers `/target` + `/source-tracker/obscura/`.
- Obscura CLI facts: `--stealth` opt-in; private-network fetches blocked by default (never pass `--allow-private-network` in prod; spike harnesses use it for localhost); `--dump markdown|original|...`; global `--proxy`; `--v8-flags` for heap caps; `OBSCURA_*` env vars are the upstream tuning idiom.
- Plugin schema facts (verified via docs + live test): hooks deny via `hookSpecificOutput.permissionDecision: "deny"` + reason (reason IS shown to model); MCP tool naming `mcp__plugin_<plugin>_<server>__<tool>`; `${CLAUDE_PLUGIN_ROOT}` for portable paths; `OBSCURA_BIN` env in `plugin/.mcp.json` is repo-layout-relative (flagged in plugin/README).
- zsh eats bare `===` in commands (=word expansion) — quote it.
- User checkpoint style: AskUserQuestion at load-bearing/capability-narrowing decisions; recommendations-with-tradeoffs, not open questions. Answers so far always accepted the recommendation except: CDN subresources allowed by default (user overrode strict page-origin; PRD DECISION-2 amended).
