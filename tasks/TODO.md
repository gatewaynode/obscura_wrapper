# TODO — obscura-wrapper

Plan derived from PRD v0.1 + ARCHITECTURE.md (2026-07-25). Order matters: spikes first (they validate assumptions the architecture builds on), then bottom-up modules, each with tests before moving on.

## M0 — Spikes (assumption validation)

- [x] Build obscura from `src-obscura/` (release binary 62 MB, `obscura 0.1.0`; smoke fetch → clean markdown)
- [x] S1: **PASS** — all egress obscura makes goes through `--proxy` (page, CSS, scripts, JS fetch()); CONNECT targets arrive as literal unresolved hostnames (resolve-then-check SSRF defense is viable). Nuance: obscura never fetches images or `Image()` beacons at all — image-based exfil is inert upstream. Harness: `tests/spikes/s1/run_spike.sh`.
- [x] S2: **DONE, verdict nuanced** — full analysis in `tests/spikes/s2/RESULTS.md`. Obscura beats WebFetch on reliability (9/10 vs 5/10) and fidelity, but full-page markdown is often LARGER than WebFetch's internal summarization (Wikipedia 54.5k vs 1.3k tokens). G2 requires a wrapper-side `max_response_tokens` budget + truncation notice (+ future selector/pagination). **PRD G2 wording needs a user-approved amendment** — see M0 review.
- [x] S3: **PASS** — headless session test: model tried WebFetch → hook denied with pivot reason → model loaded `mcp__plugin_obscura-wrapper_obscura__fetch` by name and returned correct content via Obscura. G1 mechanism proven. Working skeleton in `plugin/` (MCP server is a marked python stub until M3).
- [x] S4: JS-off path check — findings: `--dump original` verified working (raw body, bypasses browser/JS entirely) but wrapper-side HTML→markdown extraction would require an HTML-parser dependency, against our minimal-deps rule. No JS-off switch exists upstream, BUT `Page.js` is already `Option<ObscuraJsRuntime>` (None until attached, `page.rs:169/235/365`), and obscura idiomatically uses `OBSCURA_*` env vars for tuning — so a JS-off env gate would be a ~3-line upstream-idiomatic patch, potentially upstreamable as a PR. **Decision needed at M2 (patch checkpoint): tiny patch vs. defer `javascript=false` support in v0.** Recommendation: defer for v0 (JS-on is our default anyway), propose the patch upstream in parallel.

## M1 — Policy core

- [ ] `config.rs`: cascade (project → XDG → org stub), validation, fail-closed on parse error; unit tests
- [ ] `policy.rs`: scheme/list/mode rules as pure functions; table-driven tests incl. fail-closed cases
- [ ] `check` + `config` subcommands (dry-run evaluation, effective-config dump)

## M2 — Enforcement path

- [ ] `proxy.rs`: loopback CONNECT/GET proxy; resolve-then-check IP ranges; page-origin lock; rebinding test
- [ ] `driver.rs`: subprocess spawn with hardened flags, process-group kill on deadline, fresh storage dir, minimal env
- [ ] `fetch` subcommand wired end-to-end (CLI mode, no MCP yet); integration test vs local server with allowlist config

## M3 — Pipeline + MCP

- [ ] `pipeline.rs` + `filters.rs`: RetrievedDoc, size caps, ContentFilter trait, audit-log stub; G4 test (stub sees 100% of content)
- [ ] `mcp.rs`: stdio JSON-RPC server exposing `fetch`; structured denials
- [ ] Dependency checkpoint with user before adding serde/serde_json/toml (pinned, N-1)

## M4 — Plugin packaging

- [ ] `plugin/` manifest, hook, MCP registration; install into a real session
- [ ] G1 verification: WebFetch demonstrably unused; fetches arrive via Obscura within guardrails
- [ ] G2 benchmark recorded in `tests/bench/`

## M5 — Upstream sync

- [ ] `source-tracker/sync.sh`: fast-forward tracker clone, report delta vs `src-obscura/`
- [ ] `source-tracker/patches/` + `apply.sh` scaffolding (no patches yet)

## Review

(fill in as milestones complete)
