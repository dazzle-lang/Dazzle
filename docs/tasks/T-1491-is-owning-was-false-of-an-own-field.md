---
id: T-1491
title: "`FieldInfo::is_owning` was false of a field declared `x: own ^T`"
milestone: M11
status: done
kind: bug
area: codegen
filed: 2026-12-28
---

Found 2026-12-28 by the audit, calling what no test calls (T-0882).

An `own` field may be written `own handle: ^u64` or `handle: own ^u64`, and the second is what the specification and `std` write.
`typeof<File>().fields()[0].is_owning()` was true of the first alone: reflection read the word from the declaration, where the
parser keeps the two in different places. A serializer that skips what a struct owns, which is what §13.1 has it for, wrote it.

**Done:** it is asked of the field's type, which is the same for both, in a union's payload too.

## Where the code is

| What | Where |
|---|---|
| a field's row | `describe_named` in `crates/dz_c/src/reflect.rs` |
| the two spellings | `is_own` in `crates/dz_parse/src/item.rs`, `TypeKind::OwnPtr`, joined in `crates/dz_check/src/signatures.rs` |
| the test | `tests/run/std_seldom_called` |
