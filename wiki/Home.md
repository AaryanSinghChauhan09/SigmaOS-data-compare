# SigmaOS-data-compare

SigmaOS data-compare component

**Status:** beta · stability `beta` · rust · GPL-3.0-or-later

## Component Contract

- **Provides:** `component`
- **Depends on:** none declared
- **Test evidence:** `Compiles and passes AAA unit tests`
- **Next milestone:** Hardware and runtime integration

## Overview

Structured data comparison for SigmaOS — semantic CSV and JSON diff
(row-level and path-level), complementing `SigmaOS-data-diff`'s
line-oriented unified diff.

## Usage

```sh
sigmaos-data-compare a.csv b.csv            # positional row compare
sigmaos-data-compare -k id a.csv b.csv      # match rows by key column
sigmaos-data-compare a.json b.json          # structural JSON diff
sigmaos-data-compare --json a b             # JSON report
sigmaos-data-compare --brief a b            # identical / N difference(s)
```

Exit status: 0 identical, 1 differences, 2 error.

## Semantics

- **CSV**: RFC 4180 parsing (quoted fields, `""` escapes, embedded
  commas/newlines). With `-k COL` rows match by key value — added,
  removed, and per-column changed cells are reported; without `-k`,
  rows compare positionally by index.
- **JSON**: full recursive compare — objects by key (order-insensitive
  matching, duplicate keys preserved), arrays by index; diffs carry
  JSONPath-style addresses (`$.b.c`, `$.d`, `$.arr[2]`).
- Format auto-detected from extension (`.csv`/`.tsv`/`.json`) or
  content sniff (`{`/`[` → JSON).

## Differences / limits

- CSV numbers compare as strings (no type coercion) — `1.0` vs `1.00`
  differ; use `--key` + preprocessing for numeric tolerance.
- JSON numbers keep raw text — `1` vs `1.0` differ.
- No YAML/XML/Parquet; no three-way merge; no in-place patching.

## License

GPL-3.0-or-later.

## See Also

- [Repository](https://github.com/AaryanSinghChauhan09/SigmaOS-data-compare)
- [README](../README.md) · [AGENTS](../AGENTS.md) · [COMPONENT.toml](../COMPONENT.toml)
- [SigmaOS Fleet Registry](https://github.com/AaryanSinghChauhan09/SigmaOS)
- [SigmaOS Documentation](https://github.com/AaryanSinghChauhan09/SigmaOS/wiki)
