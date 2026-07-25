# Obscura Token Efficiency Benchmark

This harness measures the token efficiency of Obscura's headless browser markdown output against a set of diverse, real-world URLs. Results can be compared against Claude Code's built-in WebFetch to understand token efficiency tradeoffs.

## Components

- `urls.txt` - 10 diverse, stable, publicly fetchable URLs (one per line, with category comments)
- `token_estimate.py` - Python utility to estimate token counts from markdown text
- `run_bench.sh` - Main benchmark driver script
- `results/` - Directory for benchmark results (CSV and individual markdown files)

## Usage

### Running the Benchmark

```bash
./run_bench.sh
```

To specify a custom Obscura binary path:

```bash
OBSCURA_BIN=/path/to/obscura ./run_bench.sh
```

The script will:
1. Process each URL in `urls.txt` sequentially
2. Fetch the URL using Obscura's `--dump markdown --quiet` options (30-second timeout)
3. Measure execution time in seconds
4. Estimate token counts using two methods:
   - `tokens_est_chars4`: Simple estimate based on character count (chars/4)
   - `tokens_est_blend`: Blended estimate (75% word-based + 25% char-based)
5. Save markdown outputs to `results/<slug>.md`
6. Append results to `results/results.csv`
7. Print a summary table

### Token Estimation

The `token_estimate.py` script estimates tokens without external dependencies:

```bash
python3 token_estimate.py <input_file>
# or
cat file.txt | python3 token_estimate.py
```

Output format:
```json
{
  "bytes": 12345,
  "chars": 12000,
  "words": 2500,
  "tokens_est_chars4": 3000,
  "tokens_est_blend": 2700
}
```

## CSV Results Format

`results/results.csv` contains:
- `url` - The fetched URL
- `http_ok` - Whether the fetch succeeded (yes/no)
- `seconds` - Execution time in seconds
- `bytes` - Byte count of markdown output
- `tokens_est_chars4` - Token estimate (chars/4 method)
- `tokens_est_blend` - Token estimate (blended method)

## WebFetch Comparison

To compare against Claude Code's built-in WebFetch, manually run the same URLs in a Claude Code session and record results into `results/webfetch_baseline.csv` using the same CSV format. This allows side-by-side comparison of:
- Fetch success rates and speed
- Token efficiency (markdown size vs. Claude WebFetch extraction)
- Token estimate consistency

## URL Selection

The benchmark includes 10 diverse URLs representing:
1. Wikipedia article (general knowledge)
2. MDN Web Docs (technical documentation)
3. BBC News (news/journalism)
4. GitHub README (open-source project)
5. Rust Standard Library docs (API documentation)
6. Engineering blog post (technical writing)
7. Stack Overflow question (Q&A site)
8. Product landing page (marketing)
9. Government information (institutional)
10. Academic abstract (arXiv)

All URLs are stable, public, and should remain accessible for long-term benchmarking.
