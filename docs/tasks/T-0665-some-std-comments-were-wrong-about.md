---
id: T-0665
title: Some of std's comments were wrong about the code
milestone: M9
status: done
kind: bug
area: stdlib
---

Rewriting `std`'s doc comments for T-0664 turned up comments that say something the code
does not do. A comment is what hover shows, so a wrong one misleads whoever reads it there.
Only comments change.

## Where the code is

| What was wrong | Where |
|---|---|
| The 32-bit `String` said it keeps 15 bytes inside, and that `STRING_INLINE` is two words "on a 64-bit target"; it is 7 there | `crates/dz_project/src/std/text/string_32.dz`: `String`, `STRING_INLINE` |
| The 32-bit `make_room` rounded "to a multiple of 8"; `STRING_ROUND` is a word, 4 there | `text/string_32.dz`: `make_room` |
| "The C++ compiler", "the compiler's C++", "the C++ side", "the type's C++ destructor": the backend has emitted C since 0.4 (D-0145) | `text/string.dz` and `string_32.dz` (`push_encoded`), `collections/list.dz` (the index panics), `collections/hash_map.dz` (`load_group`, `little_endian`), `memory/owner_arena.dz` and `scope_arena.dz` (`alloc`), `core/format.dz`, `core/ownership.dz` (`Drop`), `io/native.dz`, `time/native.dz` |
| `take_slot`, `grow_slot` and `extend` named one reason they fail of several: reserving or committing pages fails, the stack has no room | `memory/scope_pool.dz` |
| `introsort` named its range `lo..hi`; its parameters are `start`, `end`, `levels` | `collections/list.dz`: `introsort` |
| `from_euler` gave its order without saying in which axes: it is yaw, pitch, roll about the turned axes, the reverse about the world's | `math/quat.dz`: `from_euler` |
| Seven tie comments cited "spec 6.7", without `§` | `collections/hash_map_*.dz`, `slot_map_iter*.dz` |

## Done (2026-12-15)

Each was checked against the code before it was changed. `hash_map.dz`'s `load_group` keeps
its measurement (one load on clang, eight on GCC byte by byte) and says it was made when the
output was C++. Where `C++` is still right it stays: `import cpp`, C++'s `unique_ptr` and
`std::string` as comparisons, and the `json` benchmark's C++ half.
