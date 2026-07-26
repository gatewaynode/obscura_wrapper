# G1 verification — WebFetch denied, retrieval via Obscura within guardrails

**Milestone:** M4 (plugin packaging). **Date:** 2026-07-26.
**Goal (TODO M4):** "WebFetch demonstrably unused; fetches arrive via Obscura
within guardrails." Verified live in a real headless `claude` session against
the packaged plugin, backed by the **real Rust MCP server** (not the retired
python stub) and the **bundled** binaries in `plugin/bin/`.

## Setup

Plugin bundled with `cargo make package` (both release binaries copied into
`plugin/bin/`: `obscura-wrapper` 1.6 MB, `obscura` 64 MB). `.mcp.json` launches
`${CLAUDE_PLUGIN_ROOT}/bin/obscura-wrapper mcp` with
`OBSCURA_BIN=${CLAUDE_PLUGIN_ROOT}/bin/obscura`. No `guardrails.toml` in cwd →
built-in default policy (block-private-IP, allow public, ports [80,443,8080,8443]).

Session command (haiku for speed/cost):

```sh
claude --plugin-dir "$PWD/plugin" --model haiku \
  -p "<prompt>" \
  --output-format stream-json --verbose \
  --allowedTools "WebFetch,mcp__plugin_obscura-wrapper_obscura__fetch" < /dev/null
```

## Run A — natural behavior (WebFetch unused)

Prompt: *"Fetch https://example.com/ and tell me the exact page title (the H1)."*

- Tool-use sequence: `ToolSearch` → `mcp__plugin_obscura-wrapper_obscura__fetch`.
- The MCP `fetch` returned real content through the bundled obscura:
  `isError:false`, `http_status: 200`, `title: Example Domain`, `bytes: 168`,
  `filters_applied: audit-log`, `hosts_contacted: example.com:443 [allow]`.
- Final answer: *"The exact H1 (page title) is: **Example Domain**"*.
- **WebFetch was never attempted** — retrieval arrived via Obscura within guardrails.

## Run B — forced WebFetch (hook denial + pivot pointer)

Prompt: *"Use the built-in WebFetch tool to retrieve https://example.com/ …
Do this via WebFetch specifically."*

- Tool-use sequence included `WebFetch`, which the PreToolUse hook **denied**.
- Denial surfaced to the model verbatim:
  *"WebFetch is disabled by the obscura-wrapper plugin. Retrieve the page with
  the mcp__plugin_obscura-wrapper_obscura__fetch tool instead (same url
  argument)."*
- The model reported WebFetch is blocked and offered to use the Obscura tool.
  (Note: haiku paused to ask before pivoting rather than auto-retrying — a
  model-caution nuance from reading CLAUDE.md in the cwd, not a plugin defect;
  the deny + pivot-pointer mechanism fired exactly as designed. The in-session
  auto-pivot was already demonstrated in S3.)

## Verdict

**G1 PASS.** The plugin hard-denies the built-in WebFetch via the PreToolUse
hook (Run B), and web retrieval succeeds through the real bundled
`obscura-wrapper` MCP server within the wrapper's guardrails (Run A). The
launch mechanism (`${CLAUDE_PLUGIN_ROOT}/bin/…`, `OBSCURA_BIN` resolution to
the bundled obscura) works end-to-end.

Raw stream captures at time of run: `/tmp/g1_stream.jsonl` (Run A),
`/tmp/g1b_stream.jsonl` (Run B) — transient, re-runnable via the command above.
