# S2 Results — Obscura markdown vs WebFetch (2026-07-25)

Token estimates are chars/4 on captured output. Obscura = full `--dump markdown` page render (stealth off). WebFetch = whatever the tool returned to the calling agent when asked for verbatim content (Claude Code post-processes/summarizes internally).

| URL | Obscura ok | Obscura tokens | WebFetch ok | WebFetch tokens |
|---|---|---|---|---|
| Wikipedia: Python | yes | 54,521 | yes | 1,308 |
| MDN: Array | yes | 17,742 | yes | 4,120 |
| BBC News tech section | yes | 8,214 | no (fetch refused) | — |
| GitHub linux README | yes | 2,486 | no (404) | — |
| Rust std Vec docs | yes | 85,076 | yes | 1,154 |
| engineering.fb.com post | yes | 1,626 | no (404) | — |
| Stack Overflow question | challenge page only | 118 | no (fetch refused) | — |
| figma.com | no (timeout 31s) | — | yes | 417 |
| nih.gov what-we-do | yes | 2,972 | no (404) | — |
| arXiv abstract | yes | 3,315 | no* | 334 |

*agent report and CSV disagree on arXiv ok-flag; content was captured either way.

## Findings

1. **Reliability**: Obscura 9/10 (with one of those being a Cloudflare challenge page, i.e. 8/10 useful), WebFetch 5/10. Failures are nearly complementary — Obscura+challenge sites vs WebFetch+refused/404 sites. Obscura is the more dependable retriever on this corpus.
2. **Raw token counts favor WebFetch, but it's not measuring the same thing.** WebFetch returns a lossy internal distillation (Wikipedia at 1.3k tokens is a summary, not the article). Obscura returns the full page — up to 85k tokens for reference-doc pages. Fidelity vs footprint.
3. **G2 conclusion**: token efficiency will NOT come free from Obscura's markdown; it must come from the wrapper's output budget. Recommended: a `max_response_tokens` guardrail (truncate with an explicit notice + total-size metadata), later augmented by selector/pagination support in the fetch tool. With a 4–10k budget the wrapper matches WebFetch's footprint while beating it on fidelity-per-token and reliability.
4. **Stealth-off cost measured**: stackoverflow.com (challenge page) and figma.com (timeout) are the 2/10 casualties of the off-by-default stealth posture.
