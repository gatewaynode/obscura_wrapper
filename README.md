# obscura-wrapper

A hard-guardrailed wrapper around [Obscura](https://github.com/h4ckf0r0day/obscura)
(a Rust headless browser for AI agents), delivered as a **Claude Code plugin**
that overrides the built-in `WebFetch` tool so Obscura becomes the agent's
primary path to the web.

Three reasons it exists:

1. **Token efficiency** — Obscura returns clean markdown instead of raw HTML;
   boilerplate stripping cuts 21–76% of tokens on server-rendered pages (legal
   text is the honest floor, preserved in full — see `tests/bench/RESULTS.md`).
2. **Hard guardrails** — allow/deny lists, private-network blocking, and a port
   allowlist are enforced *in code*, fail-closed, not by convention.
3. **A single filter choke point** — every byte of retrieved markdown passes
   through one place, so a future prompt-injection defense can inspect all
   retrieved content before it reaches model context.

> **Status:** v0, functionally complete. All content retrieved from the web is
> treated as hostile input; guardrails deny rather than allow whenever they
> cannot be evaluated.

## How it works

```
model asks to fetch a URL
        │
        ├─ built-in WebFetch  ── PreToolUse hook ──▶ DENIED (points model at the tool below)
        │
        └─ mcp__plugin_obscura-wrapper_obscura__fetch
                   │
                   ▼
             guardrail policy (config cascade, fail-closed)
                   │  allow?
                   ▼
             loopback egress proxy  (resolve-then-check every IP; page-origin lock; audit log)
                   │
                   ▼
             hardened obscura subprocess  (env_clear; no --allow-private-network; watchdog)
                   │
                   ▼
             filter choke point  (audit-log filter ships; block wins; panic ⇒ block)
                   │
                   ▼
             markdown + metadata back to the model
```

Denials, blocked content, and errors always come back as a non-empty
`isError: true` result — never a silent empty response.

## Installation (as a Claude Code plugin)

**Prerequisites:** a Rust toolchain (`cargo`), the pinned build tool, and the
Claude Code CLI (`claude`):

```sh
cargo install cargo-make --version =0.37.24 --locked
```

### Persistent install (recommended)

Run the installer from the repo root. It builds both binaries, registers a
local plugin marketplace, and installs the plugin through the official
`claude plugin` CLI — **no settings files are edited by hand**:

```sh
./install.sh              # prompts: global (all sessions) or project (this repo)
./install.sh --global     # or non-interactively — user scope, all sessions
./install.sh --project    # project scope, committed to the current repo
```

Windows (PowerShell — **untested**, see the script header):

```powershell
.\install.ps1 -Global
```

The installer is idempotent and fail-closed: it refuses to guess a scope in
non-interactive contexts, and after installing it verifies the plugin reports
`Status: ✔ enabled` (not merely present) before declaring success — because a
plugin that fails to load still appears in the list, and its guardrail would be
silently inactive.

### Manual / dev (session-scoped)

Build and load without a persistent install:

```sh
cargo make package                    # bundles both release binaries into plugin/bin/
claude --plugin-dir "$PWD/plugin"     # loads the plugin for this session only
```

This builds `obscura-wrapper` (release) and the vendored `obscura` (release,
from `src-obscura/`, ~62 MB), copying both into `plugin/bin/` — a git-ignored
build artifact; regenerate it whenever either binary changes.

Then just ask Claude to fetch a page ("Fetch https://example.com and summarize
it"). The built-in `WebFetch` is denied and Claude retries via the Obscura
`fetch` tool automatically.

See `plugin/README.md` for plugin internals.

## Standalone CLI

The same binary is usable directly, which is handy for testing policy and
inspecting config:

| Command | What it does |
|---|---|
| `obscura-wrapper check <url> [--config PATH]` | Dry-run policy evaluation for a URL. Does **not** fetch. Prints the verdict + rule id. |
| `obscura-wrapper config [--config PATH]` | Print the effective config and where it was loaded from. |
| `obscura-wrapper fetch <url> [--config PATH] [--obscura-bin PATH]` | Fetch through Obscura under the active guardrails. Markdown to stdout; metadata + any denial reason to stderr. |
| `obscura-wrapper mcp [--config PATH] [--obscura-bin PATH]` | Run the MCP stdio server (this is what the plugin launches). |

`--obscura-bin` defaults to the `OBSCURA_BIN` environment variable. `--config`
bypasses the cascade and loads exactly that file (a missing or invalid file is
treated as deny-all, same fail-closed rule as the cascade).

## Configuration

Guardrails are configured in a `guardrails.toml` file resolved by a
**first-found-wins cascade** (no merging across levels):

1. `./guardrails.toml` (the session's working directory)
2. `$XDG_CONFIG_HOME/obscura-wrapper/guardrails.toml` (falls back to
   `~/.config/obscura-wrapper/guardrails.toml`)
3. *(reserved: org network config — not implemented)*
4. **Built-in defaults** if nothing above is found.

**Fail-closed contract:** a config file that is *found* but fails to parse or
validate (bad TOML, unknown key, out-of-range value) becomes a **deny-all** —
it is never silently skipped to a laxer level. Only the *absence* of any config
falls through to the built-in defaults below.

### Full schema (with defaults)

```toml
[policy]
mode = "denylist"                 # "denylist" | "allowlist"
allow = []                        # host patterns (see below)
deny = []                         # host patterns
block_private_networks = true     # block RFC1918 / loopback / link-local
obey_robots = false
allowed_ports = [80, 443, 8080, 8443]   # empty list = deny all (legal, fail-closed)

[limits]
max_response_bytes = 2000000      # resource-abuse cap (not a content budget)
fetch_timeout_s = 30              # must be 1..=300
js_heap_mb = 256

[browser]
javascript = true                 # v0 requires true; javascript = false is rejected
stealth = false
subresources = "any-allowed"      # "any-allowed" | "page-origin"
user_agent = ""                   # empty = obscura default

[filters]
chain = ["audit-log"]             # ordered filter chain; the choke point
```

**Host pattern syntax** (for `allow`/`deny`): a plain hostname
(`example.com`) or a single leading-wildcard label (`*.trusted.example`).
Only characters `a–z 0–9 . -` are allowed; any other use of `*`, whitespace,
or an empty entry makes the config invalid (⇒ deny-all).

**Mode semantics:** in `denylist` mode everything is allowed except hosts
matching `deny`; in `allowlist` mode everything is denied except hosts matching
`allow`. In both modes, private-network and port checks apply first.

## Security model

- **Hostile input by default** — all retrieved content is untrusted; validated
  on input, filtered on output.
- **Fail closed** — if a guardrail cannot be evaluated (broken config,
  unresolvable check, panicking filter), the fetch is denied.
- **Defense in depth** — the wrapper's own SSRF/port checks sit in front of
  Obscura's independent private-network block; the driver `env_clear()`s the
  subprocess (stripping `OBSCURA_ALLOW_PRIVATE_NETWORK`) and never passes
  `--allow-private-network`.
- **Single output choke point** — all markdown flows through the filter chain,
  the mount point for the future injection-defense filter.

## Repository layout

| Path | Role |
|---|---|
| `src/` | Wrapper source (the `obscura-wrapper` crate) |
| `src-obscura/` | Vendored copy of Obscura we build against |
| `source-tracker/` | Upstream-sync tooling (`sync.sh`, `patches/apply.sh`) — see `source-tracker/README.md` |
| `plugin/` | The Claude Code plugin (hooks, `.mcp.json`, bundled `bin/`) |
| `tests/` | Integration/spike/benchmark harnesses |
| `tasks/` | Working docs (`TODO.md`, `LESSONS.md`, `CONTINUITY.md`) |

Design docs: **`PRD.md`** (what/why/constraints) and **`ARCHITECTURE.md`**
(how). Upstream tracking and the one vendored patch are documented under
`source-tracker/`.

## License

Licensed under the [Apache License, Version 2.0](LICENSE), matching the
upstream [Obscura](https://github.com/h4ckf0r0day/obscura) project this wrapper
builds on.
