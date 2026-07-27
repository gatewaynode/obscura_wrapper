# Data flow: WebFetch → obscura-wrapper pivot (plugin layer)

How a model's attempt to use Claude Code's built-in `WebFetch` tool is denied by
the plugin and redirected to the guardrailed Obscura `fetch` tool. This is the
**plugin wiring** — hooks, the deny script, and the MCP server registration —
that sits *upstream* of the actual retrieval. Once the model calls the Obscura
tool, control passes to the MCP server; that path is documented separately in
[`mcp-fetch-data-flow.md`](./mcp-fetch-data-flow.md).

**Entry point:** the model emits a `WebFetch` tool call.
**Terminal output:** the model, having been denied, re-issues the request as
`mcp__plugin_obscura-wrapper_obscura__fetch` — which launches the MCP server.

```mermaid
flowchart TD
    A["model emits a WebFetch tool call"] --> B{"Claude Code fires PreToolUse hooks<br/>auto-loaded from standard location<br/>plugin/hooks/hooks.json (by convention)"}
    B --> C{"matcher == 'WebFetch'?<br/>plugin/hooks/hooks.json"}
    C -->|"no (e.g. WebSearch,<br/>other tools)"| N["hook not invoked;<br/>tool proceeds normally"]
    C -->|"yes"| D["run deny-webfetch.sh<br/>plugin/scripts/deny-webfetch.sh:1-20"]
    D --> D1["drain stdin → /dev/null<br/>:7"]
    D1 --> D2["emit static JSON:<br/>permissionDecision = deny<br/>+ reason naming the MCP tool<br/>:9-17"]
    D2 --> D3["exit 0<br/>:19"]
    D3 --> E{"Claude Code applies the<br/>PreToolUse decision"}
    E -->|"deny"| F["WebFetch blocked;<br/>reason surfaced to the model"]
    F --> G["model reads reason →<br/>calls mcp__plugin_obscura-wrapper_obscura__fetch<br/>(same url argument)"]
    G --> H["MCP server launched via<br/>plugin/.mcp.json<br/>${CLAUDE_PLUGIN_ROOT}/bin/obscura-wrapper mcp<br/>OBSCURA_BIN=${CLAUDE_PLUGIN_ROOT}/bin/obscura"]
    H --> I["→ see mcp-fetch-data-flow.md<br/>(policy → proxy → obscura → filters)"]
```

## Walkthrough

### 1. The plugin registers a hook and an MCP server

**A.** `plugin/.claude-plugin/plugin.json` declares only identity/metadata
(`name`, `displayName`, `version`, `description`, `author`) — it deliberately
does **not** reference the hooks or MCP wiring. Claude Code auto-discovers both
from their **standard locations**: `plugin/hooks/hooks.json` (the PreToolUse
deny) and `plugin/.mcp.json` (the fetch server). Referencing them explicitly in
the manifest (`"hooks": …`, `"mcpServers": …`) is a bug: on a real marketplace
install it double-loads and the plugin fails to load entirely (`Duplicate hooks
file detected`), taking the guardrail down with it. The two files existing at
their conventional paths is what makes the pivot work — see Key invariants.

**B.** `plugin/hooks/hooks.json` registers a single `PreToolUse` hook whose
`matcher` is the exact string `"WebFetch"`, running the command
`"${CLAUDE_PLUGIN_ROOT}"/scripts/deny-webfetch.sh`
(`plugin/hooks/hooks.json:1-16`). `${CLAUDE_PLUGIN_ROOT}` is expanded by Claude
Code to the installed plugin directory.

### 2. Every WebFetch call is denied — unconditionally

**A.** When the model emits a `WebFetch` tool call, Claude Code runs the
matched `PreToolUse` hook *before* executing the tool. The hook script drains
its stdin (Claude Code always sends a JSON payload describing the call) to
`/dev/null` and does **not** parse it (`plugin/scripts/deny-webfetch.sh:7`).

**B.** It then emits a static JSON object with
`hookSpecificOutput.permissionDecision = "deny"` and a
`permissionDecisionReason` that names the replacement tool verbatim:
`mcp__plugin_obscura-wrapper_obscura__fetch` (`…/deny-webfetch.sh:9-17`). The
script always `exit 0`s (`…/deny-webfetch.sh:19`).

**C.** Because the URL is never inspected, **the deny is unconditional** — every
`WebFetch`, for any URL, is refused. Policy evaluation (allow/deny lists,
private-IP, ports) happens only later on the Obscura path, never here.

### 3. The model pivots to the Obscura tool

**A.** Claude Code applies the `deny` decision, blocks the `WebFetch`, and
surfaces the `permissionDecisionReason` text to the model. The reason string is
the *only* bridge from the denial to the replacement.

**B.** The model reads the reason and re-issues the request as
`mcp__plugin_obscura-wrapper_obscura__fetch` with the same `url` argument.
(Observed caveat from G1 testing: a model may occasionally pause to ask rather
than auto-retry — that's model caution, not a wiring defect. See
`tests/g1/RESULTS.md`.)

### 4. The MCP server launches and takes over

**A.** The Obscura tool is served by the MCP server declared in
`plugin/.mcp.json`: server key `obscura`, launched as
`${CLAUDE_PLUGIN_ROOT}/bin/obscura-wrapper` with args `["mcp"]` and
`OBSCURA_BIN=${CLAUDE_PLUGIN_ROOT}/bin/obscura` in its environment
(`plugin/.mcp.json:1-9`). Both binaries are bundled (self-contained,
plugin-relative paths).

**B.** From the first `tools/call` onward, the flow is the MCP fetch path —
config load → policy → egress proxy → obscura subprocess → filter choke point →
tool result. See [`mcp-fetch-data-flow.md`](./mcp-fetch-data-flow.md).

## Hook decision contract

The hook is a `PreToolUse` command hook. Claude Code reads its **stdout** as the
decision; the script's job is to always produce this exact shape.

| Field | Value | Source |
|---|---|---|
| `hookSpecificOutput.hookEventName` | `"PreToolUse"` | `deny-webfetch.sh:12` |
| `hookSpecificOutput.permissionDecision` | `"deny"` (static) | `deny-webfetch.sh:13` |
| `hookSpecificOutput.permissionDecisionReason` | text naming `mcp__plugin_obscura-wrapper_obscura__fetch` | `deny-webfetch.sh:14` |
| exit code | `0` | `deny-webfetch.sh:19` |

## Variations

| Variant | Where it diverges | What changes |
|---|---|---|
| `WebSearch` or any non-`WebFetch` tool | matcher check (step 1B) | Not matched → hook never runs → the tool proceeds normally. The plugin overrides page **fetch**, not web **search**. |
| An allow-listed URL | step 2C | Still denied at `WebFetch`. The guardrails don't *permit* WebFetch for "safe" URLs — retrieval must go through the Obscura choke point regardless. |
| Plugin installed but `plugin/bin/` not built | step 4A | The deny still fires, but the MCP `command` points at a missing binary → the pivot tool fails to launch. `cargo make package` must have run first. |
| Server/tool/plugin renamed | step 2B ↔ step 4A | The reason string is hardcoded; if any of the three name components drift, the model is pointed at a tool that doesn't exist (see invariants). |
| Model doesn't auto-retry | step 3B | Model may ask the user instead of calling the Obscura tool — behavior, not a defect. |

## Key invariants

- **The deny is static and URL-blind by design.** `deny-webfetch.sh` drains
  stdin without parsing and emits a constant decision (`:7-17`). There is no
  "allow this WebFetch because the URL looks safe" path — *all* policy lives on
  the Obscura side, because only that path has the egress proxy and the filter
  choke point. WebFetch has neither, so it is never permitted.

- **The reason string is the entire bridge, and it hardcodes a name assembled
  from three other files.** The MCP tool id `mcp__plugin_obscura-wrapper_obscura__fetch`
  is `mcp__plugin_<plugin-name>_<server-key>__<tool-name>`, composed from
  `plugin.json`'s `name` (`obscura-wrapper`), `.mcp.json`'s server key
  (`obscura`), and the tool name registered in `src/mcp.rs` (`fetch`). Nothing
  enforces that the hardcoded string in `deny-webfetch.sh:14` stays in sync with
  those three. Rename any of them and the model is redirected to a nonexistent
  tool — a silent, compile-clean break. **Drift risk to watch on any rename.**

- **Wiring is by convention, not manifest declaration — and must NOT be
  declared.** Both halves of the pivot are auto-loaded from standard file
  locations: `plugin/hooks/hooks.json` (the deny) and `plugin/.mcp.json` (the
  destination). If the hook file is missing, WebFetch proceeds unguarded; if the
  MCP file is missing, the deny points nowhere — neither half is useful alone.
  Counter-intuitively, *also* naming them in `plugin.json` (`"hooks"` /
  `"mcpServers"`) is not redundant-but-harmless — it is a **hard break**: on a
  marketplace/persistent install Claude Code rejects the duplicate
  (`Duplicate hooks file detected: … the standard hooks/hooks.json is loaded
  automatically`) and the whole plugin fails to load, silently disabling the
  guardrail. `--plugin-dir` (dev) tolerates the duplicate, so this bug is
  invisible until a real install — verify installs with `claude plugin list`
  showing `Status: ✔ enabled`, never just presence. (Confirmed 2026-07-26 via a
  live project-scope install.)

- **`${CLAUDE_PLUGIN_ROOT}` is the only thing making the install relocatable.**
  It is expanded in the hook `command` *and* in `.mcp.json`'s `command`/`env`
  (`hooks.json:11`, `.mcp.json:4,6`). Both binaries are launched by
  plugin-relative path, so the packaged plugin is copy-anywhere — but it depends
  on `plugin/bin/` having been produced by `cargo make package`; that directory
  is a git-ignored build artifact, not checked in.

- **The script is deliberately minimal to shrink its failure surface.** It uses
  no `jq`, no input parsing, no branching — just drain, echo, exit 0. The plugin
  layer's fail-closed guarantee (WebFetch always denied) holds only while the
  hook reliably runs and emits well-formed deny JSON; a hook that failed to run
  at all would fall back to Claude Code's own default permission handling, which
  is outside this plugin's control. Keeping the script trivial is what minimizes
  that risk. Draining stdin (`:7`) also avoids a broken-pipe failure when Claude
  Code writes the payload.
```
