# LESSONS — obscura-wrapper

Patterns worth not relearning. Review at session start and after compacts.

## Subprocess arg contracts need real execution, not just pure-function tests
`driver::build_args` had exhaustive unit tests (exact arg vector, flag presence/absence) and they all passed — but the arg *position* was wrong: `--v8-flags` is a GLOBAL obscura option and must precede the `fetch` subcommand, not follow it. A pure-function test can't catch this; only spawning real obscura did (it errored `unexpected argument '--v8-flags'`). Takeaway: for any external CLI we drive, verify flag scope (global vs subcommand) against the real binary, and keep at least one end-to-end run against the real tool in the loop — unit tests on the arg builder prove shape, not that the target accepts it. (Found + fixed during M2 fetch wiring, 2026-07-25.)

## Obscura's own SSRF block is a second, independent layer
Real obscura refuses private/loopback IPs itself ("Access to private/internal IP address … is not allowed"), on by default, only lifted by `--allow-private-network` / `OBSCURA_ALLOW_PRIVATE_NETWORK` — both of which our driver deliberately never provides (and `env_clear()` strips the env form). Consequence: real obscura cannot fetch localhost through our pipeline at all. That's correct defense-in-depth, but it means hermetic localhost integration tests must use a stub browser; real-obscura E2E must target public URLs.

## Delegation: subagents build fast, review catches the security bugs
Sonnet subagents produced working M1/M2 modules quickly, but adversarial review of their output caught real fail-open bugs every round (URL-parse trailing-dot/numeric/IPv6 holes in M1; proxy host-normalization denylist bypass + thread-leak + byte-drop in M2). Never merge on a subagent's green checkmark — read the security-critical code and re-run the suite. Running tally of real bugs caught by review: 6+.
