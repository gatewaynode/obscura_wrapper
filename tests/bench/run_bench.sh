#!/bin/sh
# G2 benchmark — Obscura markdown vs. raw page HTML (boilerplate stripping).
#
# Amended G2 (PRD): efficiency is measured as the wrapper's markdown output
# against the RAW page HTML it replaces — NOT against WebFetch's internal
# summary, and with NO output token cap. The claim under test: for
# server-rendered pages, Obscura's markdown is materially smaller (in tokens)
# than the raw HTML a naive fetch would drop into context, because page chrome
# / markup / scripts are stripped.
#
# Method, per URL:
#   raw  = `curl -sL <url>`                         (server HTML, no JS)
#   md   = `obscura-wrapper fetch <url>` on stdout  (guardrailed, pure markdown)
# Bytes via `wc -c`; tokens approximated as bytes/4 (typical English/markdown
# ratio) — an ESTIMATE, labelled as such; the ratio is what matters, not the
# absolute token count.
#
# Caveat: this comparison is only meaningful for server-rendered pages, where
# raw HTML already contains the real content. For JS-rendered SPAs the raw HTML
# is a near-empty shell, so the boilerplate-stripping comparison does not apply
# (Obscura would legitimately return MORE than the shell). The URLs below are
# all server-rendered.
#
# Usage: tests/bench/run_bench.sh [path-to-obscura-binary]
set -eu

ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
WRAPPER="$ROOT/target/release/obscura-wrapper"
OBSCURA="${1:-$ROOT/src-obscura/target/release/obscura}"

[ -x "$WRAPPER" ] || { echo "missing $WRAPPER (run: cargo build --release)"; exit 1; }
[ -x "$OBSCURA" ] || { echo "missing $OBSCURA (run: cargo make build-obscura)"; exit 1; }

URLS="
https://example.com/
https://en.wikipedia.org/wiki/General_Data_Protection_Regulation
https://www.gnu.org/licenses/gpl-3.0.html
https://docs.python.org/3/library/json.html
"

tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT

printf '%-62s %10s %10s %8s %10s %10s %8s\n' \
  "URL" "raw_B" "md_B" "B_ratio" "raw_tok~" "md_tok~" "tok_cut"
printf '%s\n' "--------------------------------------------------------------------------------------------------------------------------"

for url in $URLS; do
  [ -n "$url" ] || continue
  raw="$tmp/raw"; md="$tmp/md"
  if ! curl -sL --max-time 40 "$url" -o "$raw" 2>/dev/null; then
    printf '%-62s %10s\n' "$url" "CURL_FAIL"; continue
  fi
  if ! "$WRAPPER" fetch "$url" --obscura-bin "$OBSCURA" >"$md" 2>/dev/null; then
    printf '%-62s %10s\n' "$url" "FETCH_FAIL"; continue
  fi
  rawB=$(wc -c < "$raw" | tr -d ' ')
  mdB=$(wc -c < "$md" | tr -d ' ')
  [ "$mdB" -gt 0 ] || { printf '%-62s %10s\n' "$url" "EMPTY_MD"; continue; }
  ratio=$(awk "BEGIN{printf \"%.3f\", $mdB/$rawB}")
  rawT=$((rawB/4)); mdT=$((mdB/4))
  cut=$(awk "BEGIN{printf \"%.1f%%\", (1-($mdB/$rawB))*100}")
  short=$(printf '%.60s' "$url")
  printf '%-62s %10s %10s %8s %10s %10s %8s\n' "$short" "$rawB" "$mdB" "$ratio" "$rawT" "$mdT" "$cut"
done
