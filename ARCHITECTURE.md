# ARCHITECTURE — obscura-wrapper

Derived from `PRD.md` v0.1 (all decisions resolved 2026-07-25). Facts about Obscura below were verified against `src-obscura/` at the pinned upstream commit (`e314b9b`), not assumed from docs.

## Overview

One Rust binary, `obscura-wrapper`, with subcommands. It is both the Claude Code plugin's MCP server and a standalone CLI for testing. It never lets the model talk to Obscura directly: every fetch passes wrapper policy → sandboxed `obscura` subprocess → egress proxy → output pipeline → filter chain.

```mermaid
flowchart LR
    subgraph "Claude Code session"
        M[Model] -- "WebFetch (denied)" --> H[PreToolUse hook]
        M -- "mcp__obscura__fetch" --> W
    end
    subgraph "obscura-wrapper process"
        W[MCP server<br/>mcp.rs] --> P[Policy engine<br/>policy.rs]
        P --> D[Subprocess driver<br/>driver.rs]
        X[Egress proxy<br/>proxy.rs]
        D --> O[Output pipeline<br/>pipeline.rs]
        O --> F[Filter chain<br/>filters.rs]
        F --> W
        C[Config cascade<br/>config.rs] --> P
    end
    D -- "spawn, kill-on-timeout" --> B["obscura fetch --dump markdown<br/>--proxy 127.0.0.1:ephemeral"]
    B -- "all egress" --> X
    X -- "policy-checked" --> I[Internet]
```

## Fetch Sequence

```mermaid
sequenceDiagram
    participant M as Model
    participant W as wrapper (MCP)
    participant X as egress proxy
    participant B as obscura subprocess
    M->>W: fetch {url}
    W->>W: load config (cascade, fail closed)
    W->>W: pre-checks: scheme, allow/deny lists
    W->>X: start loopback proxy (ephemeral port, per-fetch policy)
    W->>B: spawn obscura fetch URL --dump markdown --proxy ... --storage-dir tmp
    B->>X: CONNECT/GET host (proxy resolves DNS)
    X->>X: resolve → check IP ranges + host policy
    X-->>B: tunnel or refuse
    B-->>W: markdown on stdout (or killed at deadline)
    W->>W: pipeline: size cap, normalize → RetrievedDoc
    W->>W: filter chain (stub logs; future injection defense)
    W-->>M: markdown + metadata, or structured denial
```

## Components

### Plugin layer (`plugin/`)
- `.claude-plugin/plugin.json` — manifest.
- Hook: `PreToolUse` matcher on `WebFetch` → deny with reason "use `mcp__obscura__fetch`". WebSearch is untouched. This makes G1 enforcement structural, not advisory (PRD R3).
- MCP registration launching `obscura-wrapper mcp` (stdio).

### MCP server (`mcp.rs`) — the model's only fetch path
Stdio JSON-RPC, hand-rolled over `serde_json` (protocol subset is small; avoids an SDK dependency). `initialize` / `tools/list` / `tools/call`; a `FetchService` seam keeps the protocol layer unit-testable without a subprocess. One tool:

```
fetch
  input:  { url: string, timeout_s?: u32 (clamped to config max), selector?: string }
          selector is accepted but returns "unsupported in v0" (no fetch attempted).
  output: a metadata block (requested_url, final_url, title, http_status, bytes,
          elapsed_ms, truncated, filters_applied, hosts_contacted) then `---`
          then the markdown body — one text content item.
  errors: policy denial / filter block / operational failure ALL return a
          non-empty isError:true tool result (e.g. "denied [policy.<id>]: <reason>")
          — never a silent empty result. Only unknown JSON-RPC methods use the
          protocol `error` object (-32601).
```
`final_url`/`title`/`http_status` originate from obscura patch 0001 (env-gated `OBSCURA_META` stderr line); they are `Option` — absent (rendered "unknown") if obscura didn't emit them (e.g. a stub, or a non-rendered path).

### Config cascade (`config.rs`)
First found wins, no merging (per DECISION-6):
1. `./guardrails.toml` (project)
2. `$XDG_CONFIG_HOME/obscura-wrapper/guardrails.toml` (falling back to `~/.config/...`)
3. Org network location — **stub only**: config key + "not configured" path; fetching an org config is itself a network fetch and is deferred until the trust story for it is designed.

If no file exists anywhere: built-in defaults (below). If a file exists but fails to parse or validate: **deny all fetches** with a clear error — a broken policy file must not degrade to defaults.

```toml
[policy]
mode = "denylist"            # "denylist" (default) | "allowlist"
allow = []                    # used when mode = "allowlist"
deny = []                     # extra host globs, e.g. ["*.corp.example"]
block_private_networks = true # loopback, RFC1918, link-local, ULA; hard R2 floor
obey_robots = false

[limits]
max_response_bytes = 2_000_000
fetch_timeout_s = 30
js_heap_mb = 256              # via --v8-flags "--max-old-space-size"

[browser]
javascript = true             # DECISION-2
stealth = false               # DECISION-1: wrapper passes --stealth only if true
subresources = "any-allowed"  # DECISION-2 as amended: CDN assets allowed, policy-checked; "page-origin" = strict lock
user_agent = ""               # empty = obscura default

[filters]
chain = ["audit-log"]         # stub; future: ["audit-log", "injection-defense"]
```

### Policy engine (`policy.rs`)
Pure functions over (config, URL) → `Allow | Deny{rule, reason}` so every rule is unit-testable without network. Pre-checks at request time: scheme ∈ {http, https}, host against mode/lists. IP-level checks live in the proxy (below) because that is where names become addresses.

### Egress proxy (`proxy.rs`) — the enforcement point
Loopback HTTP proxy (CONNECT for https, absolute-form GET for http) on an ephemeral port, one instance per fetch carrying that fetch's policy:
- The **proxy** resolves DNS and checks every resolved IP against blocked ranges, then connects to the checked IP — this closes DNS-rebinding, which pre-flight checks in the wrapper cannot.
- Every host — main page, subresource, or JS-initiated — passes the same checks: scheme, allow/deny lists, private-IP ranges. Cross-origin subresources (CDNs) are allowed by default so pages load from caches instead of us hammering origin servers; `subresources = "page-origin"` remains as a strict mode that refuses tunnels to non-origin hosts.
- Tradeoff of the relaxed default: injected JS can egress to any public, policy-allowed host. Compensation: the proxy logs every host contacted per fetch to the audit log, so exfil-shaped traffic is visible and the future injection-defense filter gets per-fetch egress metadata as signal.
- No TLS interception: enforcement is host/IP-level via CONNECT target, which is sufficient for egress policy and keeps us out of the MITM business.
- Obscura's own private-network block (upstream SSRF fix, on by default; `--allow-private-network` is never passed) remains as a second, independent layer.

### Subprocess driver (`driver.rs`)
Spawns `obscura fetch <url> --dump markdown --quiet --timeout <s> --proxy http://127.0.0.1:<port> --storage-dir <fresh tmpdir>`:
- Own process group; hard kill of the group at `fetch_timeout_s + grace` even if obscura's own timeout fails.
- `--v8-flags "--max-old-space-size=<js_heap_mb>"` for the JS memory cap; JS time is bounded by the fetch deadline.
- `javascript = false`: deferred in v0 (S4 finding: wrapper-side extraction from `--dump original` would need an HTML-parser dep; the clean alternative is a ~3-line upstream-idiomatic `OBSCURA_DISABLE_JS` env gate in `src-obscura` — patch checkpoint at M2, candidate for an upstream PR). v0 config rejects `javascript = false` with a clear "unsupported" error rather than silently ignoring it.
- Fresh `--storage-dir` per fetch: no cookie/storage persistence across requests unless a future config opts in.
- Minimal env (no inherited proxy/credential vars), stdout captured with a byte cap, stderr to the audit log.

### Output pipeline (`pipeline.rs`, `filters.rs`) — the choke point (G4)
```rust
// metadata fields are Option: absent if obscura didn't emit an OBSCURA_META
// line (patch 0001). markdown is decoded lossily from the byte-capped stdout.
struct RetrievedDoc {
    requested_url: String, final_url: Option<String>, title: Option<String>,
    http_status: Option<u16>, markdown: String, truncated: bool, timed_out: bool,
    elapsed_ms: u128, exit_code: Option<i32>, hosts_contacted: Vec<HostContact>,
    obscura_stderr: String, fetched_at: SystemTime,
}
trait ContentFilter: Send + Sync {
    fn name(&self) -> &'static str;
    fn apply(&self, doc: &RetrievedDoc) -> FilterResult;
}
enum FilterResult { Pass, Modified(String), Block { reason: String } }
enum FilterOutcome { Delivered { doc, filters_applied }, Blocked { by, reason, filters_applied } }
```
Filters run in configured order; `Block` wins; a filter that **panics ⇒ `Block`** (fail closed, via `catch_unwind`); an unknown filter name in the config chain ⇒ fail-closed error (the fetch is refused, never delivered unfiltered). Ships with `audit-log` (logs url/size/duration/hosts). Both the CLI `fetch` subcommand and the MCP server route through this single `pipeline::process` path. The future injection-defense filter implements this trait — no re-architecture (G4 test: a recording filter observably sees 100% of content).

## Security Tactics → PRD Risks

| Risk | Mechanism |
|---|---|
| R1 injection surface | Single choke point; filter trait; audit log from day one |
| R2 SSRF | Proxy-side resolve-then-check (rebinding-proof) + upstream block as 2nd layer + scheme allowlist |
| R3 override bypass | PreToolUse deny hook (structural); MCP tool is the only path |
| R6 JS risk | Separate process (kill-safe), V8 heap cap, deadline kill, policy-checked egress with per-fetch host audit (optional origin lock), fresh storage dir, minimal env |
| Fail-closed | Broken config ⇒ deny; DNS/policy error ⇒ deny; filter error ⇒ block; proxy refusal ⇒ fetch fails |

## File Layout

```
src/
  main.rs      # clap: fetch | mcp | check <url> (dry-run policy) | config (show effective)
  config.rs    # cascade + schema + validation
  policy.rs    # pure rule evaluation
  proxy.rs     # loopback egress proxy
  driver.rs    # obscura subprocess lifecycle
  pipeline.rs  # RetrievedDoc assembly, caps, normalization
  filters.rs   # ContentFilter trait, audit-log stub
  mcp.rs       # stdio JSON-RPC server
plugin/
  .claude-plugin/plugin.json
  hooks/hooks.json             # PreToolUse WebFetch deny
  mcp/config.json              # launches obscura-wrapper mcp
source-tracker/
  obscura/                     # pristine clone (git-ignored)
  sync.sh                      # fast-forward tracker clone; report upstream delta vs src-obscura
  patches/ + apply.sh          # our patches as re-applicable diffs (none yet; each is a checkpoint)
tests/                         # integration: local test server, allowlist-mode config
```

Files stay ≤ ~500 lines; split before they grow past it.

## Dependencies (each addition is a checkpoint)

Proposed initial set, pinned, N-1: `serde` + `serde_json` (config/MCP/metadata), `toml` (hand-rolling a TOML parser is a correctness risk, not elegance). Deliberately **not** taking: tokio (std threads + blocking IO suffice for one proxy + one subprocess per fetch), an MCP SDK, an HTTP client (the wrapper itself never fetches; only Obscura does). Escalate only if the std-only proxy proves untenable.

## Testing Strategy

- `policy.rs`/`config.rs`: exhaustive unit tests, table-driven; every rule has a blocked-case test and a fail-closed test.
- Proxy: unit tests against a loopback listener — private-IP refusal, origin lock, rebinding simulation (hostname whose resolution changes).
- Integration: local HTTP server + allowlist-mode test config (localhost is blocked by default policy — tests must opt in explicitly, proving the default blocks it).
- G2 benchmark: fixed page set, token counts wrapper-vs-WebFetch, tracked in `tests/bench/`.

## Spikes (verify before building on the assumption)

- **S1**: `--proxy` covers *all* obscura egress (subresources, JS-initiated fetch/XHR, redirects) and the hostname reaches the proxy unresolved. If any traffic bypasses the proxy, fallback tactic: network-namespace/sandbox-profile confinement, or an src-obscura patch (checkpoint).
- **S2**: `--dump markdown` quality and token counts on real pages (validates G2 before we invest further).
- **S3**: hook-deny UX — does the model reliably pivot to `mcp__obscura__fetch` from the deny reason alone?
- **S4**: `javascript = false` path — `--dump original` + wrapper-side extraction vs. patching a JS-off flag upstream.
