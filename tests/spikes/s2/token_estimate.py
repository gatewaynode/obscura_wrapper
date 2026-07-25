#!/usr/bin/env python3
"""
Token estimation utility.

Reads text from file argument or stdin, prints JSON with token estimates.
No external dependencies - uses only Python stdlib.
"""

import sys
import json


def count_words(text):
    """Count words by splitting on whitespace and punctuation boundaries."""
    # Split on whitespace and count non-empty tokens
    words = text.split()
    return len(words)


def estimate_tokens(text):
    """
    Estimate token counts using multiple methods.

    - tokens_est_chars4: chars / 4 (simple approximation: ~4 chars per token)
    - tokens_est_blend: 0.75 * words + 0.25 * (chars / 4)
      (blend of word-based and char-based estimation)
    """
    bytes_count = len(text.encode('utf-8'))
    chars_count = len(text)
    words_count = count_words(text)

    # Estimation 1: chars / 4
    tokens_est_chars4 = round(chars_count / 4)

    # Estimation 2: blend (75% word-based, 25% char-based)
    tokens_est_blend = round(0.75 * words_count + 0.25 * (chars_count / 4))

    return {
        "bytes": bytes_count,
        "chars": chars_count,
        "words": words_count,
        "tokens_est_chars4": tokens_est_chars4,
        "tokens_est_blend": tokens_est_blend,
    }


def main():
    # Read text from file argument or stdin
    if len(sys.argv) > 1:
        filepath = sys.argv[1]
        try:
            with open(filepath, 'r', encoding='utf-8') as f:
                text = f.read()
        except FileNotFoundError:
            print(f"Error: File not found: {filepath}", file=sys.stderr)
            sys.exit(1)
        except Exception as e:
            print(f"Error reading file: {e}", file=sys.stderr)
            sys.exit(1)
    else:
        # Read from stdin
        text = sys.stdin.read()

    result = estimate_tokens(text)
    print(json.dumps(result))


if __name__ == '__main__':
    main()
