# PRD — obscura-wrapper

Status: **v0.1 — accepted 2026-07-25.** All `[DECISION-n]` items were resolved by the user; answers are recorded inline below. ARCHITECTURE.md derives from this document.

## Summary

A hard wrapper around the Obscura headless browser (Rust, `h4ckf0r0day/obscura`), packaged as a Claude Code plugin that replaces the built-in WebFetch tool as the primary means of retrieving web pages. The wrapper enforces configurable-but-hard guardrails suitable for professional environments and emits token-efficient markdown through a single output choke point designed to host a future prompt-injection defense filter.

## Consumers

- **Primary**: Claude Code sessions (this user's, and eventually other professionals) whose agents fetch web content during normal work.
- **Secondary**: the future injection-defense filter, which consumes the wrapper's markdown output stream.
- **Not a consumer**: general-purpose scraping pipelines or bulk crawlers. This is a per-request retrieval tool for agent context.

## Motivations

1. WebFetch output is token-heavy and opaque; Obscura's rendering (real V8 JS, CDP, 30 MB footprint) can return cleaner markdown at lower token cost.
2. Agent web retrieval currently has no enforcement layer — nothing structurally prevents fetching from inappropriate targets or letting hostile page content flow unexamined into model context.
3. A wrapper we control means guardrails are *hard* (enforced in code, fail closed) rather than prompt-level suggestions.

## Goals

- **G1 — Override**: When the plugin is installed, web page retrieval routes through Obscura; plain WebFetch is not used for page fetches.
- **G2 — Token efficiency**: Measurably fewer tokens than WebFetch for equivalent pages (benchmark as part of verification).
  - Amended 2026-07-25 (post-S2): WebFetch returns lossy internal summaries, not equivalent pages, so token-for-token comparison against it is not the target and **no wrapper-side output token cap is imposed** — content-dense pages (legal text, reference docs) are legitimately heavy and delivered in full. Efficiency means cost tracks actual page content: Obscura's markdown conversion strips markup and boilerplate, yielding savings on chrome-heavy pages (e.g. vendor product pages). Benchmark is markdown tokens vs. the raw page HTML. `limits.max_response_bytes` remains a resource-abuse safety cap, not a content-shaping budget.
- **G3 — Hard guardrails**: A configurable policy layer (URL/domain scope, size/time limits, network egress rules) that fails closed and cannot be bypassed by the model or by page content.
- **G4 — Filter choke point**: All retrieved content passes through one markdown output path with a defined filter interface, so an injection-defense filter can be inserted without re-architecture.
- **G5 — Upstream trackability**: Our Obscura copy (`src-obscura/`) stays mechanically syncable with the public repo via `source-tracker/` scripts; patches are minimal and re-applicable.

## Non-Goals

- Browser automation workflows (form filling, multi-step navigation, Puppeteer/Playwright compat) — Obscura supports them; the wrapper does not expose them initially.
- Bulk scraping, crawling, or archival.
- Defeating bot detection as a feature. [DECISION-1]
- Writing the injection-defense filter itself (future project; we only build its mount point).

## Constraints

- Rust, matching Obscura's toolchain; wrapper is its own crate (`obscura-wrapper`).
- Wrapping over patching: modify `src-obscura/` only when the wrapper cannot achieve the behavior externally; each patch is a user checkpoint.
- Minimal third-party dependencies (see CLAUDE.md security rules: pinned, N-1, ≥30 days old).
- Must work as a Claude Code plugin with no manual per-session setup once installed.
- Guardrail configuration must be host-controlled (files/env on the user's machine), never model-controlled at runtime.

## Risks

- **R1 — Injection surface**: retrieved markdown is attacker-controlled input to the model. Mitigation: single choke point (G4), conservative output filtering from day one even before the real filter exists.
- **R2 — SSRF / egress abuse**: an agent (or injected instruction) could fetch internal/private endpoints. Mitigation: guardrail layer blocks private IP ranges, link-local, and non-http(s) schemes by default.
- **R3 — Override bypass**: if the WebFetch override is advisory (prompt-level), the model can fall back to WebFetch. Mitigation: enforce via plugin mechanism (hooks/permissions), not instructions. [DECISION-3]
- **R4 — Upstream drift**: Obscura moves fast (active PRs); patches could rot. Mitigation: G5 sync scripts + minimal patch policy.
- **R5 — Stealth/anti-detect reputation**: Obscura ships anti-detection features; professional use of those against sites that object carries policy/legal risk. [DECISION-1]
- **R6 — JS execution risk**: running V8 against hostile pages inside the user's environment. Mitigation options: sandboxing, JS-off default. [DECISION-2]

## Resolved Decisions

- **[DECISION-1] Stealth posture** — Obscura's anti-detect/stealth features: disabled hard, disabled by default but configurable, or left as upstream default? Capability-narrowing and reputational; my lean is *off by default, config-gated*.
  - Answer: Yes, off by default, config gated.
- **[DECISION-2] JS execution default** — Run page JavaScript (full fidelity, larger attack surface) or fetch/render without JS by default with opt-in? My lean is *JS on (it's Obscura's core value) but inside the guardrail budget: time/memory caps, no network from JS beyond page origin*. Needs your call — this is the biggest risk/capability tradeoff in the project.
  - Answer: Agreed, JS on, time/memory caps, no network beyond page origin.
  - Amended 2026-07-25: cross-origin subresource retrieval (CDNs) is allowed by default, still subject to full egress policy (schemes, lists, private-IP blocking) — we should not be the client that always hammers the origin server. Strict page-origin lock remains available in config.
- **[DECISION-3] Override mechanism** — How the plugin makes Obscura the fetch path: (a) PreToolUse hook that denies WebFetch and redirects to our tool, (b) permission rule denying WebFetch + our tool provided via MCP/plugin, (c) tool replacement if plugin API allows. Determines hardness of G1; needs a spike on plugin capabilities before deciding.
  - Answer: I think the PreToolUse hook is the right place for this.
- **[DECISION-4] Integration mode** — Wrapper links Obscura crates as library dependencies (fast, in-process, but tighter coupling to upstream internals) vs. drives the `obscura-cli`/MCP server as a subprocess (looser coupling, process isolation helps R6). My lean is *subprocess for isolation*, but this shapes the architecture doc.
  - Answer: Drive the Obscura CLI and see how tight we can get the subprocess isolation.
- **[DECISION-5] Guardrail scope model** — Default policy: allowlist (only listed domains fetchable — maximally safe, high friction) vs. denylist over open web (private ranges + blocked categories). My lean is *open web minus hard denials (R2 set), with allowlist mode available in config for stricter shops*.
  - Answer: Support both allow and deny lists (configurable), start with a deny list by default.
- **[DECISION-6] Config format & location** — e.g. `guardrails.toml` in project root vs. user-level with project overlay; precedence rules when both exist.
  - Answer: Config file presedence cascade, local project directory is highest, check the XDG path for local global config only if the project level doesn't exist, add a stub to check a network location for an org wide config if the previous two don't exist.

## Success Criteria

- Plugin installed → agent fetches a page → content arrives via Obscura, within guardrails, as markdown; WebFetch is demonstrably not used (G1 test).
- Guardrail test suite proves each rule blocks its target case and fails closed on evaluation error.
- Token benchmark on a fixed page set shows Obscura markdown well below raw page HTML, with full content fidelity (G2 as amended); WebFetch numbers recorded for context only.
- A stub filter can be mounted at the choke point and observably sees 100% of retrieved content (G4 test).
