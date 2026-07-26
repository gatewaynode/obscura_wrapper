# Data flow: the primary fetch use case (MCP `fetch` tool)

How a model's request to fetch a web page travels from the MCP stdio server,
through the guardrails, into the Obscura subprocess, and back out as a filtered
tool result. This is the product's central path — everything else (the CLI
`fetch` subcommand, `check`, `config`) is a variation on or a subset of it.

**Entry point:** `cmd_mcp` (`src/main.rs:224-240`) → `mcp::serve` (`src/mcp.rs:274-302`).
**Terminal output:** one JSON-RPC line on stdout carrying a tool result with
`isError` set (`src/mcp.rs:230-239, 296-297`).

```mermaid
flowchart TD
    A["serve: read JSON-RPC line from stdin<br/>src/mcp.rs:274-302"] --> B{"handle_message<br/>has id? method?<br/>src/mcp.rs:245-264"}
    B -->|"no id / notification"| A
    B -->|"initialize / tools/list"| R1["make_result<br/>src/mcp.rs:170-187"] --> OUT
    B -->|"unknown method"| R2["JSON-RPC error -32601<br/>src/mcp.rs:262"] --> OUT
    B -->|"tools/call"| C{"handle_tools_call<br/>arg validation<br/>src/mcp.rs:205-228"}

    C -->|"name != fetch"| E1["tool error, isError:true"]
    C -->|"selector present"| E2["'unsupported in v0'"]
    C -->|"url missing"| E3["'missing required argument: url'"]
    C -->|"bad timeout_s"| E4["'timeout_s must be a positive integer'"]
    E1 --> OUT
    E2 --> OUT
    E3 --> OUT
    E4 --> OUT

    C -->|"valid args"| S["WrapperFetchService::fetch<br/>src/mcp.rs:61-101"]
    S --> CFG["load config FRESH<br/>load() / load_explicit()<br/>src/mcp.rs:63-66"]
    CFG --> RF["run_fetch<br/>src/fetch.rs:57-137"]

    RF --> P{"policy::evaluate (pre-flight)<br/>scheme, literal private-IP,<br/>port, host-list<br/>src/policy.rs:23-59"}
    P -->|"Deny"| D1["FetchOutcome::Denied"] --> OUT
    P -->|"Allow"| BIN{"obscura_bin.is_file()?<br/>src/fetch.rs:87-89"}
    BIN -->|"no"| D2["FetchOutcome::Error"] --> OUT
    BIN -->|"yes"| PX["EgressProxy::start (per-fetch)<br/>carries policy + page_host<br/>src/proxy/mod.rs:68-91"]

    PX --> DR["driver::run: spawn obscura<br/>env_clear; no --allow-private-network;<br/>--proxy; byte-cap; deadline kill<br/>src/driver.rs:92-179"]
    DR -.->|"every host obscura reaches:<br/>page, redirect, subresource"| EV{"proxy evaluate_host (connect-time)<br/>host-list → page-origin → port →<br/>RESOLVE → per-IP private check<br/>src/proxy/mod.rs:210-247"}
    EV -->|"Deny 403 / 502"| REC["record + close (fail closed)<br/>src/proxy/mod.rs:300-304"]
    EV -->|"Allow"| CN["connect to vetted addrs<br/>(no re-resolve)<br/>src/proxy/mod.rs:252-261"]

    DR --> ASM["assemble RetrievedDoc<br/>markdown = UNTRUSTED<br/>src/pipeline.rs:49-68"]
    ASM --> CH{"run_chain: filter choke point (G4)<br/>Block/panic ⇒ fail closed<br/>src/filters.rs:34-52"}
    CH -->|"unknown filter name"| D3["FetchOutcome::Error<br/>'filter chain misconfigured'"] --> OUT
    CH -->|"Blocked"| D4["FetchOutcome::Blocked"] --> OUT
    CH -->|"Delivered"| MD["render_metadata + markdown<br/>src/mcp.rs:96,106-132"]
    MD --> D5["FetchOutcome::Delivered"]

    D5 --> OUT["text_result → JSON-RPC line to stdout<br/>metadata + '---' + markdown, isError:false<br/>src/mcp.rs:230-239, 296-297"]
```

## Walkthrough

### 1. Read and dispatch the JSON-RPC message

**A.** `serve` reads newline-delimited JSON-RPC from stdin, one message per
line, writing one response line to stdout and diagnostics only to stderr
(`src/mcp.rs:274-302`). A malformed line is logged and **skipped, not fatal**
(`src/mcp.rs:287-293`) — a buggy or hostile client must not be able to kill the
server the model depends on for every fetch.

**B.** `handle_message` is pure (no I/O) and dispatches by method
(`src/mcp.rs:245-264`). A message with no `id` is a notification and gets no
response (`src/mcp.rs:254`); `notifications/initialized` is swallowed
(`src/mcp.rs:248-250`); an unknown method with an `id` returns a JSON-RPC
`error` object, code `-32601` (`src/mcp.rs:262`). Only `initialize`,
`tools/list`, and `tools/call` produce results.

### 2. Validate tool-call arguments *before* touching the network

`handle_tools_call` (`src/mcp.rs:205-240`) rejects, as a tool-level error
(`isError:true`, non-empty text) and **without invoking the fetch service at
all**:

**A.** a tool name other than `fetch` (`src/mcp.rs:209-211`).
**B.** a non-null `selector` — unsupported in v0 (`src/mcp.rs:217-219`).
**C.** a missing `url` (`src/mcp.rs:221-223`).
**D.** a `timeout_s` that is present but not a positive integer — negative,
zero, float, string, object all error rather than silently falling back to the
default (`parse_timeout_s`, `src/mcp.rs:195-203, 225-228`).

### 3. Load config fresh, then pre-flight the policy

**A.** `WrapperFetchService::fetch` loads config **on every call** — the
explicit `--config` path if the server was started with one, otherwise the
cascade via `config::load()` (`src/mcp.rs:63-66`). Nothing is cached.

**B.** `run_fetch` runs `policy::evaluate` first (`src/fetch.rs:60`,
`src/policy.rs:23-59`): a broken config denies immediately
(`policy.config-broken`), then scheme (`http`/`https` only), then literal
private-IP ranges (IPv4, IPv6, and IPv4-mapped `::ffff:` forms —
`src/policy.rs:109-134`), then the port allowlist, then the host allow/deny
lists. This is a **cheap early-out**, not the real enforcement (step 5).

**C.** With `Allow`, `run_fetch` re-derives the concrete `Config` and the page
host from the URL, each with its own fail-closed arm (`src/fetch.rs:67-85`), and
verifies the obscura binary exists (`src/fetch.rs:87-89`).

### 4. Start the per-fetch egress proxy and drive Obscura

**A.** A fresh `EgressProxy` is started for this one fetch, bound to
`127.0.0.1:<ephemeral>`, carrying a snapshot of this fetch's policy, the
subresource mode, and the page host (`src/fetch.rs:93-98`,
`src/proxy/mod.rs:68-91`).

**B.** The effective timeout is `timeout_override.clamp(1, config ceiling)` — an
override can only ever **shrink** the timeout, never extend it past the
configured maximum (`src/fetch.rs:104-106`).

**C.** `driver::run` spawns `obscura fetch … --dump markdown --proxy
http://<proxy> …` under hard limits the subprocess is not trusted to honor
(`src/driver.rs:92-179`): a fresh per-fetch storage dir removed on every exit
path (`src/driver.rs:92-97`), `env_clear()` (`src/driver.rs:109`), a byte-capped
stdout (`src/driver.rs:185-204`), and a deadline kill at `timeout_s + grace`
that fires even if obscura's own `--timeout` fails (`src/driver.rs:140-158`).
`build_args` never emits `--allow-private-network` (`src/driver.rs:52-79`).

### 5. Connect-time enforcement — the real guardrail

Every outbound connection Obscura makes — the page, any redirect, and every
subresource (CSS, JS, `fetch()`) — arrives at this proxy as a CONNECT (https)
or absolute-form (http) request, and passes through `evaluate_host`
(`src/proxy/mod.rs:210-247`) in this fixed, fail-closed order:

**A.** host allow/deny/mode via the shared `policy::host_list_verdict`
(`src/proxy/mod.rs:211-214`).
**B.** page-origin lock — only when `subresources = page-origin`; rejects any
host that isn't the page host (`src/proxy/mod.rs:216-221`).
**C.** port allowlist via the shared `policy::port_allowed`
(`src/proxy/mod.rs:223-225`).
**D.** DNS resolution (`src/proxy/mod.rs:227-231`).
**E.** a per-IP private-range check over **every** resolved address
(`src/proxy/mod.rs:233-244`). `connect_vetted` then connects to those exact
addresses and must **not** re-resolve (`src/proxy/mod.rs:249-261`). Every
attempt — allowed or denied — is appended to the audit log
(`src/proxy/mod.rs:271-278`).

### 6. Assemble, filter, and return

**A.** Back in the service, the config is re-derived a third time (defensively
fail-closed even though `run_fetch` only returns `Ok` for a non-broken config)
before pipelining (`src/mcp.rs:79-88`).

**B.** `pipeline::process` builds a `RetrievedDoc` — whose `markdown` field is
explicitly **untrusted content** — and runs it through the configured filter
chain (`src/pipeline.rs:49-77`). `run_chain` is the single output choke point
(PRD G4): every delivered byte passes through it; a `Block` short-circuits and a
**panicking filter becomes a Block** via `catch_unwind` (`src/filters.rs:34-52`).
An unknown filter name is a build-time `Err`, surfaced as `FetchOutcome::Error`
— never a silent skip (`src/mcp.rs:92-93`, `src/filters.rs:57-66`).

**C.** On `Delivered`, `render_metadata` builds the compact metadata block
(`src/mcp.rs:106-132`) and `handle_tools_call` joins it to the markdown with a
`\n\n---\n\n` separator, `isError:false` (`src/mcp.rs:231-233`). Every other
outcome maps to `isError:true` with a human-readable reason (`src/mcp.rs:236-238`).

## MCP tool-result contract

Every `tools/call` outcome is a JSON-RPC **result** (not a protocol error)
carrying `isError` — the model sees it in its normal tool-response flow. There
is no outcome that yields an empty result.

| Outcome | `isError` | Text shape | Source |
|---|---|---|---|
| Delivered | `false` | `<metadata>\n\n---\n\n<markdown>` | `src/mcp.rs:231-233` |
| Denied (policy / broken config) | `true` | `denied [<rule>]: <reason>` | `src/mcp.rs:236` |
| Blocked (filter) | `true` | `blocked by filter [<by>]: <reason>` | `src/mcp.rs:237` |
| Error (bin missing, proxy/driver, bad chain) | `true` | `fetch failed: <message>` | `src/mcp.rs:238` |
| Bad args (name/selector/url/timeout_s) | `true` | specific message | `src/mcp.rs:209-228` |
| Unknown JSON-RPC method | — | JSON-RPC `error`, code `-32601` | `src/mcp.rs:262` |

## Variations

| Variant | Where it diverges | What changes |
|---|---|---|
| CLI `fetch` subcommand | `cmd_fetch` (`src/main.rs`) instead of the MCP entry | Same `run_fetch` → `pipeline` path; output is markdown to **stdout** + metadata to stderr + exit code (`0` ok, `2` on timeout / non-zero obscura / op failure — `src/main.rs:215-221`). Same guardrails, different envelope. |
| `check` subcommand | `policy::evaluate` only | Dry-run verdict + rule id; no proxy, no subprocess, no fetch. Step 3B in isolation. |
| Allowlist mode | `host_list_verdict` (`src/policy.rs:158-183`) | Default-deny; only `allow` hosts pass. Deny still beats allow when both match. |
| `subresources = page-origin` | `evaluate_host` step 5B | Every non-page host is refused at connect time. Default is `any-allowed` (CDNs reachable, still IP/port/denylist-checked). |
| `block_private_networks = false` | `src/policy.rs:47-51`, `src/proxy/mod.rs:233` | Both the pre-flight literal-IP check and the connect-time per-IP check are skipped. Obscura's own SSRF block still applies unless separately lifted (which the driver never does). |
| Byte cap hit | `drain_stdout` (`src/driver.rs:185-204`) | `truncated = true`, obscura killed early; result still **Delivered** (capped markdown), not an error. |
| Deadline hit | supervisor loop (`src/driver.rs:143-158`) | `timed_out = true`, obscura SIGKILLed; via the CLI this forces exit `2`. Distinct from `truncated`. |
| Broken / unparseable config | `LoadedConfig::Broken` | Deny-all at `policy.config-broken`; the **next** fetch after a bad edit fails closed because config reloads every call. |

## Key invariants

- **Two enforcement points, by design; the proxy is the real one.**
  `policy::evaluate` (step 3B) is a cheap pre-flight that sees only *literal* IPs
  — it never resolves DNS. `evaluate_host` (step 5) resolves every hostname and
  checks **every** resolved address. A hostname that passes pre-flight is still
  fully re-checked at connect time. This is the **DNS-rebinding defense**, and it
  only holds because `connect_vetted` connects to the already-resolved addresses
  and must never re-resolve (`src/proxy/mod.rs:249-261`). Reordering resolve and
  check, or re-resolving before connect, silently reopens the rebinding window.

- **The proxy gates 100% of Obscura's egress, not just the page.** Page,
  redirects, and every subresource (CSS/JS/`fetch()`) transit the same
  `evaluate_host`. There is no direct-connect path around it — the driver passes
  `--proxy` and `env_clear()`s everything else.

- **Config is read fresh on every fetch (`src/mcp.rs:52-66`).** No caching. Two
  consequences: editing `guardrails.toml` takes effect on the very next fetch
  with no restart, and a config that *becomes* broken fails the next fetch
  closed. **Hidden coupling:** the cascade's first candidate is
  `./guardrails.toml` relative to the *server process's* working directory
  (`src/config.rs:277`) — which `guardrails.toml` wins depends on where Claude
  Code launched the MCP server, not on the page being fetched.

- **`env_clear()` is a guardrail, not hygiene (`src/driver.rs:109`).** It exists
  specifically to strip an ambient `OBSCURA_ALLOW_PRIVATE_NETWORK`, which would
  otherwise disable Obscura's *own* SSRF block from the caller's shell. Combined
  with `build_args` never emitting `--allow-private-network`
  (`src/driver.rs:52`, asserted at `src/driver.rs:307`), this keeps two
  independent SSRF layers intact: ours (the proxy) and Obscura's.

- **The filter chain is the single output choke point (G4).** Every delivered
  byte passes through `run_chain` (`src/filters.rs:34-52`); `Block` wins, a
  panicking filter becomes `Block`, and an unknown filter name fails the whole
  fetch closed. This is the exact mount point the future prompt-injection defense
  plugs into — no re-architecture needed, it implements the same `ContentFilter`
  trait.

- **No outcome is ever a silent empty result.** Every non-`Delivered`
  `FetchOutcome` carries a reason and maps to `isError:true` with non-empty text
  (`src/mcp.rs:230-239`). The model can *see* and act on a denial/block; it never
  receives an empty response it might mistake for a blank page. This is a
  contract the plugin's WebFetch-pivot behavior depends on.

- **`timeout_s` can only shrink the deadline (`src/fetch.rs:104-106`).** A caller
  cannot request a longer timeout than the configured ceiling. The driver's
  deadline kill is a second, independent bound that fires even if Obscura's own
  `--timeout` doesn't (`src/driver.rs:140-158`).

- **`truncated` and `timed_out` are distinct signals.** The byte cap sets
  `truncated` and kills early but still Delivers; only the wall-clock deadline
  sets `timed_out` (`src/driver.rs:151-153, 197-199`). Don't conflate them —
  truncation is a size outcome, timeout is a liveness outcome.

- **Per-fetch isolation is enforced on every exit path.** The storage dir is
  created fresh and removed whether the fetch succeeds, errors, or is killed
  (`src/driver.rs:92-97`); the proxy is per-fetch and its audit log is
  snapshotted *before* `shutdown()` joins the accept thread (`src/fetch.rs:122-123`).
  Reading `contacted()` after shutdown would race the teardown.

- **`http_status`/`final_url`/`title` depend on a vendored patch staying
  applied.** They ride on Obscura's stderr via the env-gated `OBSCURA_META` line
  (patch 0001; `src/driver.rs:109-114, 226-242`), parsed fail-safe (any malformed
  line ⇒ all `None`, never a guessed value). If patch 0001 is ever dropped from
  `src-obscura/` (see `PATCH.NOTES.md`), `http_status` silently degrades to
  "unknown" — the fetch still works, but the metadata block loses those fields.
```
