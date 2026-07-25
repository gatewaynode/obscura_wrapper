# Spike S1 — Obscura `--proxy` full-egress + hostname-unresolved check

## Question this spike answers

1. Does Obscura's `--proxy` flag route **all** of the headless browser's
   network egress through the given HTTP proxy — not just the initial
   document request, but every subresource: cross-origin stylesheet,
   cross-origin images, `fetch()` calls, `Image()` beacons, and
   dynamically-inserted `<script src>` tags?
2. When Obscura proxies an HTTPS request, does the proxy receive the
   **literal hostname** in the `CONNECT` target (e.g. `example.com:443`),
   or does Obscura resolve DNS itself first and hand the proxy a
   pre-resolved IP? (The latter would leak DNS queries outside the proxy
   and defeat part of the point of proxying.)

## Files

- `logging_proxy.py` — minimal stdlib HTTP forward proxy on
  `127.0.0.1:8888` (port overridable via `argv[1]`). Handles `CONNECT`
  (blind-tunnels bytes for HTTPS) and absolute-form `GET`/`POST` (plain
  HTTP). Logs every request it sees, one JSON line per request, to
  stdout and to `proxy_log.jsonl`, recording the **target exactly as
  received on the request line** — this is the ground truth for
  "did this request go through the proxy, and was the hostname resolved
  before it got here."
- `origin_servers.py` — three stdlib HTTP servers on `127.0.0.1`:
  `:8001` (page origin, serves `/page.html` + `/local.png`), `:8002`
  (simulated CDN, serves `/style.css`, `/asset.png`, `/lib.js`), `:8003`
  (third-party API, serves `/api/data` and `/beacon.gif`). `page.html`
  references all of the above via a same-origin image, a cross-origin
  stylesheet, a cross-origin image, an inline `fetch()`, an `Image()`
  beacon, and a JS-inserted `<script src>` — covering the main resource
  types a real page triggers. Every server logs every request it
  receives to `origins_log.jsonl`, tagged with its port. This file is
  the **ground truth of what the browser actually fetched**, independent
  of the proxy.
- `run_spike.sh` — orchestrates everything: starts both Python
  processes in the background, waits for all four ports to come up,
  runs Obscura twice (once against the local page fleet through the
  proxy, once against `https://example.com` through the proxy), stops
  the background servers, then diffs `origins_log.jsonl` against
  `proxy_log.jsonl` and prints a verdict table plus a pass/fail line for
  the CONNECT-hostname check. Exits non-zero on any detected bypass or
  on CONNECT-hostname failure.

## How to run

```bash
cd tests/spikes/s1
./run_spike.sh
```

By default the script looks for the Obscura binary at
`../../../src-obscura/target/release/obscura` relative to this
directory (i.e. `<repo-root>/src-obscura/target/release/obscura`).
Override with:

```bash
OBSCURA_BIN=/path/to/obscura ./run_spike.sh
```

If the binary doesn't exist yet (e.g. still building), the script
prints a clear error and exits 1 rather than silently failing later.

## What "pass" means

- **Verdict table**: every one of the 7 expected targets (page.html,
  local.png, style.css, asset.png, lib.js, api/data, beacon.gif) that
  shows up in `origins_log.jsonl` (i.e. the browser actually fetched it)
  must also show up in `proxy_log.jsonl` (i.e. the proxy actually saw
  it). Any target present in `origins_log.jsonl` but absent from
  `proxy_log.jsonl` is printed loudly as a **PROXY BYPASS** — evidence
  that some part of the browser's network stack skipped the configured
  proxy.
- **CONNECT hostname check**: after fetching `https://example.com`
  through the proxy, `proxy_log.jsonl` must contain a `CONNECT` entry
  whose `target` is exactly `example.com:443`. If instead the proxy saw
  an IP-literal target, that means Obscura resolved DNS itself before
  ever talking to the proxy — a leak outside the proxy boundary, and a
  fail for this check.

The script exits 0 only if there are zero bypasses AND the CONNECT
hostname check passes.

## Manual/independent verification

`proxy_log.jsonl` and `origins_log.jsonl` are left on disk after the run
(they are truncated and rewritten at the start of each `run_spike.sh`
invocation, and also at the start of each individual
`logging_proxy.py` / `origin_servers.py` run). You can inspect them
directly:

```bash
cat proxy_log.jsonl
cat origins_log.jsonl
```

Each line is a standalone JSON object, so `jq` (if available) or
`python3 -c "import json,sys; ..."` works fine, but nothing in this
spike depends on `jq` — the harness itself only requires Python 3
stdlib and Bash.

## Caveat: `--allow-private-network` is spike-only

`run_spike.sh` passes `--allow-private-network` on the **first** Obscura
invocation (the local page-fleet fetch) because the origin servers are
plain HTTP on `127.0.0.1`, and without this flag a production-safe
Obscura build should refuse to reach private/loopback network space —
that refusal is a deliberate SSRF guard, not a bug. This flag exists
purely so this spike can point Obscura at local origin servers instead
of standing up public ones.

**`--allow-private-network` must never be passed in production
invocations of Obscura.** It is used here, and only here, to make the
local-origin-fleet portion of the spike possible. The second check
(`https://example.com`) deliberately omits the flag, since that target
is a real public host and the flag isn't needed or wanted for it.
