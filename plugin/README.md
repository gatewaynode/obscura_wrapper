# obscura-wrapper (Claude Code plugin)

Hard-guardrailed web retrieval via the Obscura headless browser; overrides the built-in `WebFetch`.

## What it does

1. `hooks/hooks.json` registers a `PreToolUse` hook matching the `WebFetch`
   tool exactly.
2. `scripts/deny-webfetch.sh` runs on every `WebFetch` call attempt and
   unconditionally denies it, pointing the model at
   `mcp__plugin_obscura-wrapper_obscura__fetch` instead.
3. `.mcp.json` launches the bundled `obscura-wrapper` binary as an MCP stdio
   server named `obscura`, exposing one tool: `fetch`.
4. That server enforces the wrapper's guardrails (config resolved via a
   cascade: `./guardrails.toml` -> XDG -> org stub; if no usable config is
   found, it fails closed and denies all fetches), routes the request
   through the egress proxy and a hardened `obscura` subprocess, and runs
   the retrieved markdown through the filter choke point before returning
   it to the model. Denials, blocked content, and errors all come back as
   non-empty `isError: true` tool results — never silently.

## Building / packaging

The plugin is made self-contained by bundling both release binaries
(`obscura-wrapper` and the vendored `obscura`) into `plugin/bin/`, which
`.mcp.json` references via `${CLAUDE_PLUGIN_ROOT}/bin/`. This is done with
[cargo-make](https://github.com/sagiegurari/cargo-make).

Install the pinned build tool once:

```sh
cargo install cargo-make --version =0.37.24 --locked
```

Build and bundle:

```sh
cargo make package
```

This builds `obscura-wrapper` (release) at the repo root, builds `obscura`
(release) from `src-obscura/`, and copies both into `plugin/bin/`.

`plugin/bin/` is a git-ignored build artifact, not checked-in source. It
must be produced by `cargo make package` before the plugin will run, and
regenerated any time either binary changes.

## Installing / testing locally

For a **persistent** install (global or per-project), use the installer at the
repo root — it builds, registers a local marketplace, and installs via the
`claude plugin` CLI without hand-editing any settings file:

```sh
./install.sh --global     # or --project, or no flag to be prompted
```

For a quick **session-scoped** load during development, skip the install and
point Claude Code straight at this directory:

```sh
claude --plugin-dir /Users/john/code/obscura-wrapper/plugin
```

Then, in the session, ask Claude to fetch a URL, e.g.:

> Fetch https://example.com and summarize it.

Expected behavior:

- The built-in `WebFetch` tool call is denied, with a message pointing at
  `mcp__plugin_obscura-wrapper_obscura__fetch` as the replacement.
- Claude retries with that MCP `fetch` tool, which returns the page as
  markdown via Obscura, subject to the configured guardrails.

## Notes / caveats

- Guardrails config is resolved from the session's working directory via
  the cascade described above; with no config found anywhere in the
  cascade, the wrapper fails closed (deny-all). Put a `guardrails.toml` in
  the project root to configure allow/deny lists, ports, and other limits.
- The bundled `plugin/bin/obscura` is roughly 62 MB, so the packaged plugin
  directory is large. That's the cost of a copy-anywhere install with no
  external build step at use time.
- Not yet done: shipping prebuilt binaries as release assets instead of
  requiring a local `cargo make package` before first use.
- **Manifest convention:** `.claude-plugin/plugin.json` must **not** reference
  `hooks/hooks.json` or `.mcp.json` (via `"hooks"` / `"mcpServers"`). Claude
  Code auto-loads both from their standard locations; declaring them as well
  makes a persistent/marketplace install fail to load (`Duplicate hooks file
  detected`), silently disabling the guardrail. `--plugin-dir` tolerates the
  duplicate, so always confirm a real install shows `Status: ✔ enabled` in
  `claude plugin list`.
