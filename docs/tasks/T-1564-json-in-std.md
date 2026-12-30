---
id: T-1564
title: JSON in `std`: read into a struct, written from one, and a value of any shape
milestone: M12
status: done
kind: feature
area: stdlib
filed: 2026-12-29
---

Agreed 2026-12-29, first of the `std` plan after T-1563. In a module inside `std`, `json` (D-0283): `json::read<Config>(text)` gives the struct, or an error that says where in the text; `json::write(&config)` writes one; a `json::Value` holds what is not known in advance.

What it is: D-0284 and spec §14.4, r546. It is ordinary Dazzle: the trait `Serialize`, whose default bodies go over the fields with `#for`, a `DataWriter` and a `DataReader`, and `json::Value`.

100,000 records of 105 bytes, 10.5 MB, in a release build on Windows: written in 31 ms, read into structs in 47 ms and into a `json::Value` in 86 ms (one run).

It found T-1594, a generic value built in memory that its function gives back.

## Where the code is

| What | Where |
|---|---|
| the trait, and `std`'s own types | `crates/dz_project/src/std/data/serialize.dz`, `impls.dz` |
| writing | `crates/dz_project/src/std/data/data_writer.dz`; `field_key` reads a tag |
| reading, and where a mistake is | `crates/dz_project/src/std/data/data_reader.dz`; `path_to` finds the place, only once there is a mistake |
| `json::read`, `write`, `write_lines`, `Value` | `crates/dz_project/src/std/modules/json/` |
| tests | `tests/run/json`, `tests/errors/serialize_a_field_that_does_not.dz` |

## Left

- **A fixed array has no `impl`**, `[3]i32`: an `impl` cannot be generic over a length. A struct with one writes its own two methods, or keeps a `List`.
- An enum writes its two methods, though each has the same.
- `Box`, `Rc`, tuples, `char`, `Deque` and `Mat4` have none.
- The object, the list and the error's place are JSON's own inside `DataWriter` and `DataReader`: T-1565 is where another format divides them.
