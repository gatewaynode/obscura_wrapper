# obscura-wrapper

Project start date: 2026-07-25

## What This Is

A hard wrapper around [Obscura](https://github.com/h4ckf0r0day/obscura) (a Rust headless browser for AI agents), delivered as a **Claude Code plugin** that overrides normal WebFetch tool calls so Obscura becomes the primary tool for retrieving web pages. Motivations:

1. **Token efficiency** — Obscura's markdown output should beat raw WebFetch.
2. **Hard guardrails** — the wrapper constrains the browser for professional use (configurable, but constraints are enforced in the wrapper, not by convention).
3. **Defense hook** — the retrieval pipeline must expose a filter point so a future prompt-injection defense can run on retrieved markdown before it reaches model context.

Vision docs: `PRD.md` (what/why/constraints/risks) and `ARCHITECTURE.md` (how, derived from the PRD). Keep them current; flag drift when implementation diverges rather than silently expanding scope.

## Repo Layout

| Path | Role | Rules |
|---|---|---|
| `src/` | Wrapper source (Rust, `obscura-wrapper` crate) | Our code; primary work area |
| `src-obscura/` | Internal copy of Obscura we build against | Modify **only when wrapping can't achieve it**; every patch is a checkpoint decision |
| `source-tracker/obscura/` | Pristine clone of the public repo | Git-ignored. Never edit by hand — it exists only to diff/sync against upstream |
| `source-tracker/` (scripts) | Patching/sync scripts keeping `src-obscura/` current with upstream | Scripts are tracked in this repo |
| `tasks/` | `TODO.md`, `LESSONS.md`, `BUGS.md`, `CONTINUITY.md` | Lightweight; see below |

Upstream divergence policy: prefer wrapping over patching, and keep any patches minimal and mechanically re-applicable by the `source-tracker/` scripts. If a patch touches Obscura's networking, JS execution, or output path, treat it as load-bearing (checkpoint).

## Working Style

Move fast and use your judgment. Plan mode and heavy ceremony are **not** the default — implement, verify, report. The exceptions below matter more than speed:

**Checkpoint with the user (stop and ask) before:**
- **Capability-narrowing decisions** — what the guardrails block or allow by default, what the plugin refuses to fetch, anything that removes ability the user currently has.
- **Security posture choices** — trust boundaries, what counts as hostile input, fail-open vs fail-closed behavior, filter bypass paths.
- **Patching `src-obscura/`** — any divergence from upstream.
- **Plugin interface contracts** — tool names, hook behavior, how WebFetch override is accomplished, config file formats. These are hard to change once users depend on them.
- **New dependencies** (see Security below).
- Deleting or rewriting the vision documents.

Everything else — implementation details, refactors, test structure, bug fixes — proceed autonomously and summarize after. When a checkpoint is needed, present a recommendation with tradeoffs, not an open-ended question.

**Objectivity:** prioritize facts and critical analysis over validation. Challenge your own design before presenting it. If something goes sideways mid-task, stop and re-plan rather than pushing through.

## Verification

- Never call a task done without demonstrating it works: run it, run tests, show output.
- Tests must demonstrate real behavior — no mock-only tests, no always-true assertions. Guardrail tests should prove the guardrail actually blocks the thing.
- Every bug fix includes a regression test.
- After corrections from the user, capture the pattern in `tasks/LESSONS.md`; review it at session start and after compacts.
- Run `sentrux` (architecture sensor) after completing significant tasks; use `tilth` for code reading/search instead of grep/cat.

## Security

This project *is* a security control — hold it to that standard.

- **Hostile input by default**: all retrieved web content is untrusted. Validate rigorously on input, filter carefully on output. The markdown output path must remain a single choke point so the future injection-defense filter sees everything.
- **Guardrails fail closed**: if a guardrail can't be evaluated, the fetch is denied, not allowed.
- **Dependencies**: avoid when possible (UNIX self-supporting philosophy — prefer our own small helpers). When needed: pin exact versions with hashes where possible, stay at N-1, never use packages younger than 30 days (check against system date). Adding a dependency is a checkpoint.
- **Defensive programming**: for each feature ask what an attacker-controlled web page could do with it, and design the compensation in.

## Code Standards

- Small and modular: files ≤ ~500 lines, thoughtful composition.
- Simplicity first: minimal-impact changes, root-cause fixes only, no temporary hacks, clean up after yourself.
- Match the style of surrounding code; write for the next reader.

## Task & Context Management

- `tasks/TODO.md` — current plan with checkable items; keep it honest as you go.
- `tasks/BUGS.md` — known issues not being worked right now.
- `tasks/CONTINUITY.md` — rewrite with handoff notes when context is getting long, before compacting.
- Optimal context: < 120k (256K models) / < 240k (1M models). When over, recommend continuity notes + compact.

## Delegation Protocol

Prefer to outsource work to subagents in lesser models whenever possible.  Only code yourself when the subagents fail to execute their given tasks.  Prefer to be the adversarial review for subagent work.