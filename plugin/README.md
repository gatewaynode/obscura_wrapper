# obscura-wrapper (Claude Code plugin)

**Status: SPIKE.** This is the S3 spike for the obscura-wrapper project. It
proves out the mechanism -- deny the built-in `WebFetch` tool and pivot the
model to an MCP `fetch` tool backed by the Obscura headless browser -- before
the real Rust MCP server exists.

The MCP server (`mcp_stub/server.py`) is a **temporary python3-stdlib stub**.
It implements just enough of MCP-over-stdio to register one tool and shell
out to the `obscura` binary. It will be replaced by a Rust binary in M3. Do
not ship this stub.

## What it does

1. `hooks/hooks.json` registers a `PreToolUse` hook matching the `WebFetch`
   tool exactly.
2. `scripts/deny-webfetch.sh` runs on every `WebFetch` call attempt and
   unconditionally denies it, pointing the model at the MCP tool instead.
3. `.mcp.json` registers an MCP server named `obscura` (stdio transport,
   `python3 mcp_stub/server.py`) exposing one tool: `fetch(url)`.
4. `mcp_stub/server.py` validates the URL is `http`/`https`, then runs:
   `$OBSCURA_BIN fetch <url> --dump markdown --timeout 30 --quiet`
   and returns the captured stdout as the tool result (markdown).

## Testing locally

From the repo root:

```sh
claude --plugin-dir /Users/john/code/obscura-wrapper/plugin
```

Then, in the session, ask Claude to fetch a URL, e.g.:

> Fetch https://example.com and summarize it.

Expected behavior:

- The built-in `WebFetch` tool call is denied, with a message pointing at
  `mcp__plugin_obscura-wrapper_obscura__fetch` as the replacement.
- Claude retries with the MCP `fetch` tool, which returns the page content
  as markdown (e.g. containing "Example Domain" for the example above).

## Caveats

- **`OBSCURA_BIN` path is relative and repo-layout-specific.** In
  `.mcp.json` it is set to
  `${CLAUDE_PLUGIN_ROOT}/../src-obscura/target/release/obscura`, i.e. it
  assumes this plugin directory (`plugin/`) is a sibling of `src-obscura/`
  inside the `obscura-wrapper` checkout, and that the release binary has
  already been built (`cargo build --release` in `src-obscura/`). This will
  break if the plugin is copied/installed elsewhere without adjusting the
  path (or, longer term, without packaging the binary with the plugin).
- The stub has no guardrails beyond whatever `obscura` itself enforces by
  default -- no allow/deny lists, no content filtering, no rate limiting.
  That hardening is out of scope for this spike.
- Errors from the `obscura` binary (nonzero exit, timeout, non-http(s) URL)
  are surfaced to the model as an `isError` tool result rather than crashing
  the server.
