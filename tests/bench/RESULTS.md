# G2 benchmark — Obscura markdown vs. raw page HTML

**Milestone:** M4. **Date:** 2026-07-26. Harness: `tests/bench/run_bench.sh`
(re-runnable). Binaries: release `obscura-wrapper` + bundled `plugin/bin/obscura`.

## What G2 measures (amended)

The PRD's G2 was amended (user decision, 2026-07-25): **no output token cap**,
and efficiency is markdown vs. the **raw page HTML** it replaces — boilerplate
stripping — not markdown vs. WebFetch's internal summary. Content-dense pages
(legal text) are expected and required to arrive in full; the win comes from
dropping markup/chrome/scripts, not from truncating content.

## Method

Per URL: `raw = curl -sL <url>` (server HTML, no JS) vs.
`md = obscura-wrapper fetch <url>` stdout (guardrailed, pure markdown). Bytes
via `wc -c`; tokens approximated as **bytes/4** (typical English/markdown ratio)
— an estimate; the ratio is the signal, not the absolute count.

**Scope caveat:** valid only for **server-rendered** pages, where raw HTML
already holds the real content. For JS-rendered SPAs the raw HTML is a near-empty
shell and this boilerplate-stripping comparison does not apply. All URLs below
are server-rendered.

## Results

| URL | raw B | md B | md/raw | ~raw tok | ~md tok | token cut |
|---|--:|--:|--:|--:|--:|--:|
| https://example.com/ | 559 | 168 | 0.301 | 139 | 42 | 69.9% |
| en.wikipedia.org/wiki/General_Data_Protection_Regulation | 784,405 | 185,133 | 0.236 | 196,101 | 46,283 | 76.4% |
| www.gnu.org/licenses/gpl-3.0.html | 50,972 | 40,149 | 0.788 | 12,743 | 10,037 | 21.2% |
| docs.python.org/3/library/json.html | 112,865 | 34,888 | 0.309 | 28,216 | 8,722 | 69.1% |

## Verdict

**G2 PASS (amended definition).** Obscura's markdown is smaller than the raw
HTML on every page tested, with the reduction tracking boilerplate density:

- Chrome/nav-heavy pages (Wikipedia) shed **~76%** of tokens.
- Structured docs (Python stdlib) shed **~69%**.
- A near-pure-content **legal text** (GPL-3.0, mostly a preformatted body) sheds
  only **~21%** — the honest floor. This is the important case: the content is
  preserved essentially in full, confirming the amended G2 principle that
  content-dense/legal pages arrive complete while still stripping the surrounding
  markup. The wrapper never truncates content to hit a budget.

Reproduce: `tests/bench/run_bench.sh [obscura-binary]`.
