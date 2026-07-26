# LESSONS — obscura-wrapper

Patterns worth not relearning. Review at session start and after compacts.

## Subprocess arg contracts need real execution, not just pure-function tests
`driver::build_args` had exhaustive unit tests (exact arg vector, flag presence/absence) and they all passed — but the arg *position* was wrong: `--v8-flags` is a GLOBAL obscura option and must precede the `fetch` subcommand, not follow it. A pure-function test can't catch this; only spawning real obscura did (it errored `unexpected argument '--v8-flags'`). Takeaway: for any external CLI we drive, verify flag scope (global vs subcommand) against the real binary, and keep at least one end-to-end run against the real tool in the loop — unit tests on the arg builder prove shape, not that the target accepts it. (Found + fixed during M2 fetch wiring, 2026-07-25.)

## Obscura's own SSRF block is a second, independent layer
Real obscura refuses private/loopback IPs itself ("Access to private/internal IP address … is not allowed"), on by default, only lifted by `--allow-private-network` / `OBSCURA_ALLOW_PRIVATE_NETWORK` — both of which our driver deliberately never provides (and `env_clear()` strips the env form). Consequence: real obscura cannot fetch localhost through our pipeline at all. That's correct defense-in-depth, but it means hermetic localhost integration tests must use a stub browser; real-obscura E2E must target public URLs.

## A contract must not promise a field the underlying tool doesn't expose
ARCHITECTURE.md's MCP metadata block (and `RetrievedDoc`) promised `http_status` + `final_url`, but obscura's rendered `--dump markdown` path exposes neither a status field nor (on stdout) the final URL — only the raw `--dump original` path builds a `Response{status}`. Caught by *investigating the real binary before freezing the tool schema* (user chose "investigate first"). Takeaway: when a public contract (tool I/O, config schema) depends on data from an external tool, verify the tool actually surfaces that data — read its source/CLI — before committing the field. The honest options are: get it (here, a patch), or drop it — never fabricate/approximate a field the caller will trust. (M3, 2026-07-26.)

## Env-gate upstream patches so default behavior is byte-for-byte unchanged
Patch 0001 emits the `OBSCURA_META` line only when `OBSCURA_EMIT_META` is set (our driver opts in via its otherwise-`env_clear`'d child env). Default obscura output is identical to upstream, which makes the source-tracker diff obviously safe to re-apply and keeps the divergence invisible to any other consumer. Prefer an env/flag gate over changing an external tool's default output whenever a patch adds a new emission. (M3, 2026-07-26.)

## Verifying the WebFetch→Obscura pivot (G1) needs a FORCED WebFetch attempt
In a natural-prompt headless session the model often skips WebFetch entirely and goes straight to the Obscura MCP tool (it discovers it via ToolSearch). That satisfies "WebFetch unused," but it means the PreToolUse *deny* path never fires, so a single natural run does NOT prove the guardrail. To observe the hook denial you must prompt the model to use WebFetch specifically ("Use the built-in WebFetch tool …"). Do both runs: natural (proves retrieval arrives via Obscura within guardrails) + forced (proves the hook actively denies with the pivot pointer). Also note the deny+pointer is surfaced but the model may pause to ask rather than auto-retry — that's model caution, not a plugin defect. (M4 G1, 2026-07-26; see `tests/g1/RESULTS.md`.)

## Delegation: subagents build fast, review catches the security bugs
Sonnet subagents produced working M1/M2 modules quickly, but adversarial review of their output caught real fail-open bugs every round (URL-parse trailing-dot/numeric/IPv6 holes in M1; proxy host-normalization denylist bypass + thread-leak + byte-drop in M2). Never merge on a subagent's green checkmark — read the security-critical code and re-run the suite. Running tally of real bugs caught by review: 6+.
