#!/bin/bash
set -u

# Benchmark harness for Obscura markdown output token efficiency
# Usage: ./run_bench.sh
# Environment:
#   OBSCURA_BIN - path to obscura binary (default: ../../../src-obscura/target/release/obscura)

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
URLS_FILE="$SCRIPT_DIR/urls.txt"
RESULTS_DIR="$SCRIPT_DIR/results"
RESULTS_CSV="$RESULTS_DIR/results.csv"
PYTHON3="${PYTHON3:-python3}"

# Resolve obscura binary path
if [ -z "${OBSCURA_BIN:-}" ]; then
    OBSCURA_BIN="$SCRIPT_DIR/../../../src-obscura/target/release/obscura"
fi

# Ensure results directory exists
mkdir -p "$RESULTS_DIR"

# Initialize CSV with header if it doesn't exist
if [ ! -f "$RESULTS_CSV" ]; then
    echo "url,http_ok,seconds,bytes,tokens_est_chars4,tokens_est_blend" > "$RESULTS_CSV"
fi

# Track results for summary
declare -a urls_processed
declare -a successes
declare -a failures

echo "Starting benchmark run..."
echo "Obscura binary: $OBSCURA_BIN"
echo "URLs file: $URLS_FILE"
echo "Results directory: $RESULTS_DIR"
echo ""

# Process each URL
while IFS= read -r line; do
    # Skip empty lines and comments
    [[ -z "$line" ]] && continue
    [[ "$line" =~ ^# ]] && continue

    url="$line"
    urls_processed+=("$url")

    # Derive slug from URL: strip scheme, sanitize everything non-filename-safe
    slug=$(printf '%s' "$url" | sed -E 's|^https?://||; s|[^A-Za-z0-9._-]|_|g; s|_+|_|g; s|_+$||' | cut -c1-80)
    output_file="$RESULTS_DIR/${slug}.md"

    echo "Fetching: $url"

    # Run obscura and capture output, time the execution
    start_time=$(date +%s)
    output=$("$OBSCURA_BIN" fetch "$url" --dump markdown --timeout 30 --quiet 2>/dev/null)
    exit_code=$?
    end_time=$(date +%s)

    elapsed=$((end_time - start_time))

    # Determine HTTP status
    if [ $exit_code -eq 0 ]; then
        http_ok="yes"
        successes+=("$url")
    else
        http_ok="no"
        failures+=("$url")
        echo "  FAILED (exit code: $exit_code)" >&2
    fi

    # Write output to markdown file
    echo "$output" > "$output_file"

    # Run token estimator on the output
    token_data=$("$PYTHON3" "$SCRIPT_DIR/token_estimate.py" "$output_file")

    # Extract values from JSON (parse properly; formatting-sensitive greps broke here once)
    read -r bytes tokens_est_chars4 tokens_est_blend <<< "$(printf '%s' "$token_data" | "$PYTHON3" -c 'import sys,json; d=json.load(sys.stdin); print(d["bytes"], d["tokens_est_chars4"], d["tokens_est_blend"])')"

    # Append to CSV
    echo "$url,$http_ok,$elapsed,$bytes,$tokens_est_chars4,$tokens_est_blend" >> "$RESULTS_CSV"

    echo "  OK: $elapsed sec, $bytes bytes, $tokens_est_chars4 tokens (chars/4), $tokens_est_blend tokens (blend)"

done < "$URLS_FILE"

# Print summary table
echo ""
echo "=========================================="
echo "BENCHMARK SUMMARY"
echo "=========================================="
echo ""

success_count=${#successes[@]}
fail_count=${#failures[@]}
total_count=${#urls_processed[@]}

echo "Processed: $total_count URLs"
echo "Successful: $success_count"
echo "Failed: $fail_count"
echo ""

if [ $fail_count -gt 0 ]; then
    echo "Failed URLs:"
    for url in "${failures[@]}"; do
        echo "  - $url"
    done
    echo ""
fi

echo "Results (from $RESULTS_CSV):"
column -t -s, "$RESULTS_CSV"

echo ""
echo "Markdown outputs saved to: $RESULTS_DIR/*.md"
