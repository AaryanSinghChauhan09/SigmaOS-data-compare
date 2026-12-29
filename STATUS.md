# STATUS — SigmaOS-SigmaOS-data-compare

- Status: Beta
- Implementation: complete
- Tests: `cargo test` — 18 green (11 unit + 7 CLI); clippy `-D warnings` + fmt clean
- Verification: live CSV keyed diff (removed/changed/added rows
  correct), JSON path diffs (`$.b.c`, `$.d`), `--json` report parses

## Known limits

- String-exact cell/number comparison (no numeric tolerance).
- CSV loaded fully in memory; no streaming for huge files.
- JSON object key order-insensitive; duplicate keys both compared.
