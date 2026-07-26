# CONTINUITY — updated 2026-07-26 (M4 complete)

**STATUS: tree GREEN — 127 unit + 4 integration tests pass, clean build. M0/M1/M2/M3/M4 done. Next entry point: M5 (upstream sync scaffolding — `source-tracker/sync.sh` + `apply.sh` to formalize patch 0001).**

## M4 done (2026-07-26) — plugin packaging + G1 + G2
- **`.mcp.json` swap (interface checkpoint, approved)**: launches `${CLAUDE_PLUGIN_ROOT}/bin/obscura-wrapper mcp`, `OBSCURA_BIN=${CLAUDE_PLUGIN_ROOT}/bin/obscura` — both bundled. Server "obscura"/tool "fetch" unchanged (`mcp__plugin_obscura-wrapper_obscura__fetch` preserved). Config resolved by cascade from session cwd (no `--config` passed) → default policy blocks private IPs, allows public.
- **Self-contained packaging via cargo-make** (NEW user-approved dependency, pinned `=0.37.24` — build-time dev tool only, not a crate dep). `Makefile.toml`: `cargo make package` builds wrapper + vendored obscura (release) and copies both into git-ignored `plugin/bin/` (obscura ~64 MB). User chose bundle-obscura-too for copy-anywhere install; I pushed back on cargo-make-for-one-cp but user confirmed. `.gitignore` += `/plugin/bin/`.
- **Python stub retired**: `plugin/mcp_stub/` removed; `plugin.json` `0.0.1-spike`→`0.1.0`; `plugin/README.md` rewritten (real server, guardrails, packaging).
- **G1 PASS** (`tests/g1/RESULTS.md`): live `claude --plugin-dir` sessions w/ real bundled binary — WebFetch hard-denied by PreToolUse hook (forced run), retrieval succeeds via Obscura within guardrails (natural run). Command idiom: `claude --plugin-dir "$PWD/plugin" --model haiku -p "…" --output-format stream-json --verbose --allowedTools "WebFetch,mcp__plugin_obscura-wrapper_obscura__fetch" < /dev/null`.
- **G2 PASS** (`tests/bench/RESULTS.md` + `run_bench.sh`, amended def): markdown vs raw HTML, token cut 21–76% by boilerplate density; legal text floor 21%, content preserved. No output cap.
- **M5 handoff**: patch 0001 is the one real src-obscura divergence to formalize. `source-tracker/` needs `sync.sh` (ff the git-ignored tracker clone, diff vs `src-obscura/`) + `apply.sh` (re-apply patches). Patch already documented in `source-tracker/patches/0001-page-metadata-emit.md`.

## M3 done (2026-07-26) — pipeline + filters (G4 choke point) + MCP server + upstream patch 0001
- **FIRST upstream divergence**: `source-tracker/patches/0001-page-metadata-emit.md` — env-gated (`OBSCURA_EMIT_META`) `OBSCURA_META {final_url,title,status}` stderr line; default obscura behavior unchanged. obscura release binary rebuilt with it. M5's sync.sh/apply.sh will formalize the diff.
- `pipeline.rs`/`filters.rs`: RetrievedDoc + `ContentFilter` trait + fail-closed `run_chain` (Block wins; **panic⇒Block** via catch_unwind; unknown filter⇒Err). audit-log filter. G4 test proves the choke point sees 100% of content. Both CLI `fetch` and MCP route through this single path.
- `mcp.rs`: stdio JSON-RPC, tool `fetch {url,timeout_s?,selector?}` (selector unsupported v0). Never-silent denials (isError:true non-empty for deny/block/error). `FetchService` seam = protocol layer unit-tested without a subprocess.
- `driver.rs`: injects OBSCURA_EMIT_META=1, defensive `extract_meta`. `run_fetch` gained `timeout_override_s`.
- Verified live w/ real obscura through MCP: example.com → status 200, 168 bytes, isError:false; example.com:8081 → `denied [policy.port]`, isError:true.
- **M4 handoff note**: `plugin/.mcp.json` STILL launches the python stub (`plugin/mcp_stub/server.py`). M4 swaps it to launch `obscura-wrapper mcp --obscura-bin … ` (or via OBSCURA_BIN env), then does the live-session G1 verification (WebFetch denied → model pivots to the tool). Tool name/naming already proven in S3 (`mcp__plugin_obscura-wrapper_obscura__fetch`); server name stays "obscura", tool "fetch" — unchanged contract.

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

## Next: M5 (upstream sync scaffolding). `source-tracker/sync.sh` (fast-forward the git-ignored tracker clone `source-tracker/obscura/` @ `h4ckf0r0day/obscura` pin `e314b9b`, report delta vs `src-obscura/`) + `source-tracker/patches/apply.sh` to re-apply patch 0001 (`0001-page-metadata-emit.md`) as a git-appliable diff. This is the first divergence to formalize. Delegation protocol holds: subagent-build, adversarial-review (running tally 6+ real bugs caught). Deferred still: `javascript=false` / `OBSCURA_DISABLE_JS` upstream patch (v0 correctly rejects javascript=false at config validation). Minor tidy when convenient: `mcp.rs` ~515 lines (mostly its own test module) — split tests into a submodule.

## M4 checkpoint (resolved 2026-07-26)
The `.mcp.json` launch-command swap (plugin-interface change) was presented with before/after + tradeoffs and approved. User chose Option B (bundle both binaries into `plugin/bin/` for copy-anywhere install) and cargo-make for packaging (I recommended a tracked shell script under the minimal-deps doctrine; user overruled with the tradeoff in view — cargo-make pinned `=0.37.24`). See "M4 done" above.

## Gotchas / facts learned

- `src-obscura/.git` was REMOVED (user decision) — it's plain vendored source now; upstream tracking only via git-ignored `source-tracker/obscura/` clone (`h4ckf0r0day/obscura`, pinned e314b9b). `.gitignore` covers `/target` + `/source-tracker/obscura/`.
- Obscura CLI facts: `--stealth` opt-in; private-network fetches blocked by default (never pass `--allow-private-network` in prod; spike harnesses use it for localhost); `--dump markdown|original|...`; global `--proxy`; `--v8-flags` for heap caps; `OBSCURA_*` env vars are the upstream tuning idiom.
- Plugin schema facts (verified via docs + live test): hooks deny via `hookSpecificOutput.permissionDecision: "deny"` + reason (reason IS shown to model); MCP tool naming `mcp__plugin_<plugin>_<server>__<tool>`; `${CLAUDE_PLUGIN_ROOT}` for portable paths; `OBSCURA_BIN` env in `plugin/.mcp.json` is repo-layout-relative (flagged in plugin/README).
- zsh eats bare `===` in commands (=word expansion) — quote it.
- User checkpoint style: AskUserQuestion at load-bearing/capability-narrowing decisions; recommendations-with-tradeoffs, not open questions. Answers so far always accepted the recommendation except: CDN subresources allowed by default (user overrode strict page-origin; PRD DECISION-2 amended).
