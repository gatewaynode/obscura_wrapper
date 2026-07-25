# CONTINUITY — written 2026-07-25 (end of M0, pre-compact)

Read alongside `CLAUDE.md`, `PRD.md` (v0.1 accepted, answers inline in Resolved Decisions), `ARCHITECTURE.md` (derived, current), `tasks/TODO.md` (M0 checked off with findings inline).

## Where we are

M0 (spike/validation milestone) is **complete**. All four spikes run against a real built binary:

- Obscura builds clean from `src-obscura/` → `src-obscura/target/release/obscura` (62 MB, `obscura 0.1.0`, upstream pin `e314b9b`).
- **S1 PASS**: `--proxy` captures all Obscura egress; CONNECT targets arrive as unresolved hostnames → the per-fetch loopback proxy with resolve-then-check (ARCHITECTURE `proxy.rs`) is viable exactly as designed. Obscura never fetches images/beacons at all. Harness: `tests/spikes/s1/run_spike.sh` (re-runnable).
- **S2 DONE**: `tests/spikes/s2/RESULTS.md` has the comparison table. Obscura reliability 9/10 vs WebFetch 5/10, but full-page markdown often exceeds WebFetch's summarized output (Wikipedia 54.5k vs 1.3k tokens). Stealth-off cost measured: stackoverflow (Cloudflare challenge), figma (timeout).
- **S3 PASS**: `plugin/` contains a WORKING plugin skeleton (manifest, PreToolUse WebFetch-deny hook, python stub MCP server at `plugin/mcp_stub/server.py` that shells to the real binary). Verified in a live headless session: model pivoted from denied WebFetch to `mcp__plugin_obscura-wrapper_obscura__fetch` and returned correct content. Test command: `claude --plugin-dir "$PWD/plugin" --model haiku -p "..." --output-format stream-json --allowedTools "WebFetch,mcp__plugin_obscura-wrapper_obscura__fetch"`.
- **S4 DONE**: no JS-off switch upstream; `Page.js` is `Option<...>` (None until `page.rs:365`) so an `OBSCURA_DISABLE_JS` env gate is a ~3-line idiomatic patch. Recommended: defer `javascript=false` in v0, maybe propose patch upstream. M2 checkpoint.

## Awaiting user decision (asked at end of M0 report, unanswered at compact time)

1. **PRD G2 amendment**: token efficiency must come from a wrapper-side `max_response_tokens` budget (+truncation notice, future selector/pagination), not from Obscura output being inherently small. Needs approved rewording of G2 + a default budget value (proposed 4–10k tokens).
2. Whether to git-commit the M0 state (repo is `git init`ed, NOTHING committed yet — user chose "init only, no commit" during setup).

## Next (M1 per TODO): config.rs cascade + policy.rs pure rules + check/config subcommands, tests first-class. Delegation protocol (CLAUDE.md): prefer subagent implementation, but REVIEW everything — subagents produced 2 real bugs this session (malformed sed in run_bench.sh, format-sensitive grep JSON parsing), both caught by reading their code before/after running.

## Gotchas / facts learned

- `src-obscura/.git` was REMOVED (user decision) — it's plain vendored source now; upstream tracking only via git-ignored `source-tracker/obscura/` clone (`h4ckf0r0day/obscura`, pinned e314b9b). `.gitignore` covers `/target` + `/source-tracker/obscura/`.
- Obscura CLI facts: `--stealth` opt-in; private-network fetches blocked by default (never pass `--allow-private-network` in prod; spike harnesses use it for localhost); `--dump markdown|original|...`; global `--proxy`; `--v8-flags` for heap caps; `OBSCURA_*` env vars are the upstream tuning idiom.
- Plugin schema facts (verified via docs + live test): hooks deny via `hookSpecificOutput.permissionDecision: "deny"` + reason (reason IS shown to model); MCP tool naming `mcp__plugin_<plugin>_<server>__<tool>`; `${CLAUDE_PLUGIN_ROOT}` for portable paths; `OBSCURA_BIN` env in `plugin/.mcp.json` is repo-layout-relative (flagged in plugin/README).
- zsh eats bare `===` in commands (=word expansion) — quote it.
- User checkpoint style: AskUserQuestion at load-bearing/capability-narrowing decisions; recommendations-with-tradeoffs, not open questions. Answers so far always accepted the recommendation except: CDN subresources allowed by default (user overrode strict page-origin; PRD DECISION-2 amended).
