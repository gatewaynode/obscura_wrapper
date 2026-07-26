# TODO — obscura-wrapper

Plan derived from PRD v0.1 + ARCHITECTURE.md (2026-07-25). Order matters: spikes first (they validate assumptions the architecture builds on), then bottom-up modules, each with tests before moving on.

## M0 — Spikes (assumption validation)

- [x] Build obscura from `src-obscura/` (release binary 62 MB, `obscura 0.1.0`; smoke fetch → clean markdown)
- [x] S1: **PASS** — all egress obscura makes goes through `--proxy` (page, CSS, scripts, JS fetch()); CONNECT targets arrive as literal unresolved hostnames (resolve-then-check SSRF defense is viable). Nuance: obscura never fetches images or `Image()` beacons at all — image-based exfil is inert upstream. Harness: `tests/spikes/s1/run_spike.sh`.
- [x] S2: **DONE, verdict nuanced** — full analysis in `tests/spikes/s2/RESULTS.md`. Obscura beats WebFetch on reliability (9/10 vs 5/10) and fidelity, but full-page markdown is often LARGER than WebFetch's internal summarization (Wikipedia 54.5k vs 1.3k tokens). G2 requires a wrapper-side `max_response_tokens` budget + truncation notice (+ future selector/pagination). **PRD G2 wording needs a user-approved amendment** — see M0 review.
- [x] S3: **PASS** — headless session test: model tried WebFetch → hook denied with pivot reason → model loaded `mcp__plugin_obscura-wrapper_obscura__fetch` by name and returned correct content via Obscura. G1 mechanism proven. Working skeleton in `plugin/` (MCP server is a marked python stub until M3).
- [x] S4: JS-off path check — findings: `--dump original` verified working (raw body, bypasses browser/JS entirely) but wrapper-side HTML→markdown extraction would require an HTML-parser dependency, against our minimal-deps rule. No JS-off switch exists upstream, BUT `Page.js` is already `Option<ObscuraJsRuntime>` (None until attached, `page.rs:169/235/365`), and obscura idiomatically uses `OBSCURA_*` env vars for tuning — so a JS-off env gate would be a ~3-line upstream-idiomatic patch, potentially upstreamable as a PR. **Decision needed at M2 (patch checkpoint): tiny patch vs. defer `javascript=false` support in v0.** Recommendation: defer for v0 (JS-on is our default anyway), propose the patch upstream in parallel.

## M1 — Policy core

- [x] `config.rs`: cascade (project → XDG → org stub), validation, fail-closed on parse error; unit tests
- [x] `policy.rs`: scheme/list/mode rules as pure functions; table-driven tests incl. fail-closed cases
- [x] `check` + `config` subcommands (dry-run evaluation, effective-config dump)
- [x] Adversarial review round: 3 fail-open holes found and fixed with regression tests (trailing-dot denylist bypass, WHATWG numeric-host parser differential `127.1`/`0x7f.0.0.1`/dword, invalid bracketed IPv6 falling through to Allow). 62 tests green; CLI probed with 14 attack vectors, all deny with correct rule ids. Deps added (user-approved 2026-07-25): serde =1.0.228, serde_json =1.0.150, toml =1.1.2, clap =4.6.1.

## M2 — Enforcement path

- [x] `proxy/` (mod.rs + request.rs): loopback CONNECT/absolute-form proxy; resolve-then-check every resolved IP (rebinding defense, tested); page-origin lock; per-fetch audit log; policy.rs refactored to share `ip_block_reason`/`host_list_verdict`. Adversarial review found + fixed: host-normalization denylist bypass (trailing-dot/numeric — now shares `urlparse::normalize_host`), upstream-hang thread leak (idle timeout + `Connection: close`), BufReader CONNECT byte-drop, permit leak on panic. 82 tests green.
- [x] **Port allowlist** (user-approved 2026-07-25: configurable, default `[80, 443, 8080, 8443]`). `PolicyConfig.allowed_ports`; validate rejects port 0; empty list = deny-all (fail closed, legal). `policy::port_allowed` shared by `evaluate` (after private-ip, before host-list) and proxy `evaluate_host` (after page-origin lock, before DNS resolve → bad port never triggers a lookup). Rule id `policy.port`. 99 unit + 2 integration green; live CLI checks: `example.com:443` → 168 bytes exit 0, `example.com:8081` → `denied [policy.port]` exit 1, no content, obscura never spawned. Reviewed clean (doc-comment drift on `evaluate_host` order fixed).
- [x] `driver.rs`: hardened subprocess — pure `build_args` (proves `--allow-private-network` never emitted), `env_clear()` guardrail (strips ambient `OBSCURA_ALLOW_PRIVATE_NETWORK`), own process group, watchdog deadline kill, stdout byte-cap, fresh per-fetch storage dir removed on every path. 8 tests (real stub subprocesses). Reviewed clean.
- [x] `fetch` subcommand + `fetch.rs` orchestration wired end-to-end (I coded the seam). **Verified with REAL obscura against https://example.com/**: allowlist → proxy CONNECT example.com:443 (audit-logged) → 168 bytes clean markdown, exit 0. Fixed a real integration bug the unit tests couldn't catch: `--v8-flags` is a GLOBAL obscura option, must precede `fetch` (see LESSONS). Hermetic integration test `tests/fetch_integration.rs` (curl-stub browser through the real proxy): allow path returns content, default policy denies loopback (exit 1, no content). 90 unit + 2 integration green.
- Note: real obscura CANNOT fetch localhost through our driver by design (its own SSRF block + our env_clear/no-flag) — confirmed defense-in-depth; localhost success is only reachable via the stub, public URLs via real obscura.

## M3 — Pipeline + MCP  ✅ COMPLETE (2026-07-26)

- [x] **Metadata investigation + upstream patch** (user-approved checkpoint): obscura's rendered `--dump markdown` path exposed no HTTP status. Patch 0001 (`source-tracker/patches/0001-page-metadata-emit.md`) adds `Page.status`, captures it in `navigate_single` (post-redirect), and emits an env-gated `OBSCURA_META {final_url,title,status}` stderr line (`OBSCURA_EMIT_META`, off by default → upstream behavior unchanged). Verified: default emits nothing; gated emits real status/final_url incl. redirect follow (http→https github.com).
- [x] `pipeline.rs` + `filters.rs`: `RetrievedDoc` (final_url/title/http_status/hosts_contacted/obscura_stderr/…), `ContentFilter` trait, `FilterResult{Pass,Modified,Block}`, `FilterOutcome{Delivered,Blocked}`. `run_chain` is the G4 choke point — Block wins, **panicking filter ⇒ Block (fail closed via catch_unwind)**, unknown filter name ⇒ fail-closed Err. `audit-log` filter ships. Tests prove: choke point sees 100% of content, block short-circuits, panic⇒block, unknown-filter fails closed. CLI `fetch` now routes through the choke point too (single path).
- [x] `driver.rs`: injects `OBSCURA_EMIT_META=1` into the `env_clear`'d child; defensive `extract_meta` parser (fail-safe to None, strips the meta line from surfaced stderr). `fetch::run_fetch` gained a `timeout_override_s` (clamped to config max).
- [x] `mcp.rs`: stdio JSON-RPC (initialize/tools/list/tools/call), tool `fetch {url, timeout_s?, selector?}` (selector→"unsupported in v0"). **Structured, never-silent denials**: policy deny / filter block / op error all return non-empty `isError:true` text. `FetchService` seam makes the protocol layer unit-testable without a subprocess. Delivered result = metadata block + `---` + markdown.
- [x] Verified: 127 unit + 2 fetch-integration + 2 mcp-integration tests, clean build (0 warnings). Real-obscura MCP E2E: example.com → isError:false, status 200, 168 bytes. Live never-silent denial through real MCP: `example.com:8081` → `denied [policy.port]: …`, isError:true.
- [x] Dependency checkpoint: satisfied — M3 added NO new deps (serde/serde_json/toml/clap already approved in M1).
- Note: plugin `.mcp.json` still launches the python stub; swapping it to `obscura-wrapper mcp` + live-session G1 verification is M4 (plugin packaging).

## M4 — Plugin packaging  ✅ COMPLETE (2026-07-26)

- [x] **`.mcp.json` swap + self-contained packaging** (interface checkpoint, user-approved). `.mcp.json` now launches `${CLAUDE_PLUGIN_ROOT}/bin/obscura-wrapper mcp` with `OBSCURA_BIN=${CLAUDE_PLUGIN_ROOT}/bin/obscura` (both bundled; server/tool names unchanged → `mcp__plugin_obscura-wrapper_obscura__fetch` preserved). Python stub retired (`plugin/mcp_stub/` removed). `plugin.json` bumped `0.0.1-spike`→`0.1.0`; README rewritten (drops spike framing). Packaging via **cargo-make** (user-approved dependency, pinned `=0.37.24`, `Makefile.toml` `cargo make package` builds both release binaries and copies into git-ignored `plugin/bin/`). Verified: `cargo make package` bundles both; a real MCP stdio session through the **bundled** binaries fetched example.com → `isError:false`, status 200, title "Example Domain", audit-log filter fired.
- [x] **G1 verification** — `tests/g1/RESULTS.md`. Live headless `claude` sessions against the packaged plugin (real Rust server): Run A (natural) → model used the Obscura MCP tool, real content, WebFetch unused; Run B (forced WebFetch) → PreToolUse hook denied it with the exact pivot pointer. Both mechanisms proven live with the bundled binary.
- [x] **G2 benchmark** — `tests/bench/RESULTS.md` + `run_bench.sh`. Obscura markdown vs. raw server HTML across 4 server-rendered pages: token cut 21%–76%, tracking boilerplate density. Legal text (GPL-3.0) is the honest floor at 21% — content preserved in full, per amended G2. PASS.

## M5 — Upstream sync

- [ ] `source-tracker/sync.sh`: fast-forward tracker clone, report delta vs `src-obscura/`
- [ ] `source-tracker/patches/` + `apply.sh` scaffolding (no patches yet)

## Review

(fill in as milestones complete)
