---
id: T-0973
title: The parser overflows its stack on very deep nesting
milestone: M22
status: done
kind: bug
area: parser
filed: 2026-12-23
---

From the audit of 2026-12-23, B16: **low**. The programs that show it and the cause, where it was found, are in [the audit](../audit-2026-12-23.md).

**Done** (2026-12-23): The parser counts how deep expressions, types and statements are nested, and past 1000 says so once
(`DZ0225`), skips what is inside and reads on. The limit is what every later phase walks on the
stack `dz` gives itself.

`crates/dz/tests/deep.rs`, `a_source_nested_far_too_deep_is_one_error` and
`what_the_parser_takes_the_rest_can_walk`.

## Where the code is

| What | Where |
|---|---|
| the limit | `crates/dz_parse/src/lib.rs`, `deeper`, `MAX_DEPTH` |
