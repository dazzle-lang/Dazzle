# The agent eval over time

Written by `python3 tools/agent_eval.py render` from `history.jsonl`; do not edit it by
hand. [`README.md`](README.md) says what is run and measured. Rows are compared only
within one table, one model's. One run of a request is one sample of something that
varies a lot, so read several.

## claude-opus-5-5

| Date | `dz` | Request | Finished | Built | Tests | Behaves | Turns | Minutes | Errors met | C errors, crashes | `dz` commands | Note |
|---|---|---|---|---|---|---|---:|---:|---|---|---|---|
| 2026-12-07 | dz 0.3.0 | paddle | yes | yes | yes | — | 28 | 4 |  |  | api ×3, doc ×2, examples ×2, new ×2, build, check, fmt, test | Linux desktop, local session; told mid-run "use the master, not 0.3", so it built dz from master 215a363 |
