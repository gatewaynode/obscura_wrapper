# PATCH.NOTES — modifications to the vendored Obscura source

This project vendors a copy of **Obscura** (https://github.com/h4ckf0r0day/obscura)
under `src-obscura/`. Obscura is licensed under the **Apache License, Version
2.0**. This file is the notice required by Apache-2.0 **§4(b)** — that modified
files carry a prominent statement of the changes — and records every
divergence of `src-obscura/` from pristine upstream so the vendored tree stays
in compliance and auditable.

- **Upstream:** `https://github.com/h4ckf0r0day/obscura`
- **License:** Apache-2.0 (retained verbatim at `src-obscura/LICENSE`; also at
  the repo-root `LICENSE`). Upstream ships no `NOTICE` file, so there is none to
  propagate.
- **Pinned commit:** `e314b9b0f32fd5a9167cc7504f9961a5b61ea9cf` (`e314b9b`)
- **Divergence policy:** we prefer wrapping over patching; every patch is
  minimal, env/flag-gated so default behavior is unchanged, and mechanically
  re-appliable via `source-tracker/patches/apply.sh`. The pristine tree is
  tracked in the git-ignored clone `source-tracker/obscura/`; `source-tracker/sync.sh`
  reports any drift beyond the patches listed below.

At the pinned commit, the **only** difference between pristine upstream and
`src-obscura/` is the single patch below (verified by full-tree diff).

---

## Patch 0001 — env-gated page metadata emission

**Authored:** 2026-07-25 · **Status:** applied to `src-obscura/`
**Authoritative artifacts:**
- `source-tracker/patches/0001-page-metadata-emit.patch` — git-appliable unified diff
- `source-tracker/patches/0001-page-metadata-emit.md` — full rationale, hunks, wire format, verification

### What changed

Two files were modified:

| File | Change |
|---|---|
| `crates/obscura-browser/src/page.rs` | Added a `status: Option<u16>` field to `Page` (final main-document HTTP status, after redirects); initialized to `None` in `Page::new`; set in `navigate_single` from the settled response. |
| `crates/obscura-cli/src/main.rs` | In `run_fetch`, when the `OBSCURA_EMIT_META` environment variable is set, emit one machine-readable line to **stderr**: `OBSCURA_META {"final_url":…,"title":…,"status":…}`. |

### Why

The wrapper's `fetch` tool reports `final_url`, `title`, and `http_status` in
its metadata block. Obscura's rendered `--dump markdown` path exposes the final
URL and title on the `Page` object but **not** the main-document HTTP status
(only the raw `--dump original` path builds a response with a status). Rather
than scrape Obscura's human-readable stderr (brittle) or fabricate a status,
this patch captures the real settled status and emits all three fields as one
structured line, consumed by the wrapper's driver.

### Compliance-relevant properties

- **Default behavior is byte-for-byte identical to upstream.** The emission is
  gated behind the `OBSCURA_EMIT_META` env var, which is off by default. Only
  our driver opts in (it injects `OBSCURA_EMIT_META=1` into the otherwise
  `env_clear()`'d subprocess). Any other consumer of this obscura build sees
  unmodified output.
- **stdout is untouched** — it remains the pure dump payload; the new line goes
  only to stderr under the gate.
- No files were removed; no license headers were altered; `src-obscura/LICENSE`
  is retained unchanged.

---

## Maintaining this file

When a new patch is added under `source-tracker/patches/` (a checkpoint
decision — see `CLAUDE.md`), add a corresponding `## Patch NNNN — …` section
here describing the changed files and rationale, so this notice stays a
complete record of modifications to the Apache-2.0 source.
