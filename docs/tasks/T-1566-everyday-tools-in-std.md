---
id: T-1566
title: Base64 and SHA-256 in `std`
milestone: M12
status: done
kind: feature
area: stdlib
filed: 2026-12-29
---

Agreed 2026-12-29, after what T-0891 and T-1559 leave: a date and a calendar, base64, SHA-256 and its like, and the options a program is started with. Each may land alone; split this task when the first does.

**Split 2027-01-01.** Base64 and SHA-256 are this task's, and done (r559, `tests/run/base64_and_sha256`). Dates and a calendar are T-1626, still open. **Command-line options read into a struct are dropped, the owner's call (2026-12-31)**:
`Process::args()` is enough.

`base64::encode` and `base64::decode` are a module of `std`, since they belong to no type (D-0283), and `sha256` is a function of `std` itself, as it was asked for. `decode` is strict, so a text has one spelling: the alphabet some links use, `-` and `_`, and
line ends within the text, as a mail's has, are errors. A hash of a file too big to hold, in pieces, is not built: nobody asked.

Checked against Python's `hashlib` and `base64` for every length from 0 to 299. A program that names neither is built without them (T-1614).

## Where the code is

| What | Where |
|---|---|
| `base64` | `crates/dz_project/src/std/modules/base64/` |
| `sha256` | `crates/dz_project/src/std/hash/sha256.dz` |
| What a program is built without | `STD_PARTS` in `crates/dz_project/src/lib.rs` |
