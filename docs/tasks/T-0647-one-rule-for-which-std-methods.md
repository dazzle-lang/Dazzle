---
id: T-0647
title: One rule for which std methods panic and which give none
milestone: none
status: done
kind: design
area: stdlib
---

A design for the user. A review of the docs on r/Compilers (2026-12-12) said "the panicing
version of a method being shorter than the non-panic is kinda dumb". On 2026-12-14 the user
asked to look into it, with consistency as the requirement.

## The rule `std` mostly follows

**Brackets panic; a named method gives `none`.** `xs[i]` and `xs[a..b]` panic, and `get`,
`get_mut`, `slice`, `slice_mut`, `first`, `last`, `front`, `back`, `pop`, `peek` and
`HashMap::get` give an optional (§5.3).

## Where it does not hold (as of 2026-12-14)

| Method | Contract | Beside |
|---|---|---|
| text: `s.byte(i)`, `s.char(n)`, `s.cut_bytes(a, b)`, `s.cut_chars(a, b)` | panic | `get_byte`, `get_char`, `slice_bytes`, `slice_chars` give `none` (§5.3). Text has no brackets, so its panicking forms got the short names |
| `List::remove(i)`, `List::swap_remove(i)`, `String::remove(at)`, `String::insert(at, c)` | panic | `HashMap::remove(key) -> V?`, `SlotMap::remove(k) -> T?` |
| `HashSet::remove(v)`, `BitSet::remove(n)` | `bool` | a third meaning of `remove` |
| `SlotMap::key_at(i) -> Key<T>` | panics | `HashMap::key_at(slot) -> (&K)?` |

## A first proposal, withdrawn

Remove every panicking named form and have callers write `or unreachable`. The user pointed
out (2026-12-14) that byte-heavy code would then carry `or unreachable` on every line, and
the counts agree: `cut_bytes` is used 22 times in the corpus's `.dz` files, against 6 for
`slice_bytes`, because positions from `find` and `split` are known to be valid. That is also
why D-0100, the user's decision of 2026-11-14, kept both forms: "`xs[a..b]` is for a range
the program computed and knows is valid". Removing the twins would revise D-0100, which only
the user can do.

## Decided (2026-12-14, the user's call)

"Ok so we keep what we have and add the loc to those functions." **D-0100's two forms stay**,
and the location is T-0648, done. The naming below is now §5.3's rule, and `remove` is
T-0649.

**The naming as a rule**, so it reads as one rather than as chance. A position the program computed panics; a lookup that may miss, or input, gives
`none`:

| | panics | `none` instead |
|---|---|---|
| one element | `xs[i]`, its trait `Index::index` | `get` |
| a range | `xs[a..b]`, its trait `Slice::cut` | `slice` |
| text has no brackets, so the names stand in for them | `byte`, `char`, `cut_bytes`, `cut_chars` | `get_byte`, `get_char`, `slice_bytes`, `slice_chars` |

So `cut` already means "the panicking range" everywhere, as the trait behind `xs[a..b]`, and
`get`/`slice` mean "maybe". Text's short names are the brackets it does not have, as Rust's
`&s[a..b]` is shorter than `s.get(a..b)`. The answer to the review is this table in §5.3,
not new names.

## `remove`: decided and built (2026-12-14, T-0649)

The user took the `_at` rule below ("Yes, take _at"); T-0649 built it, r280. A set's
`remove` keeps `-> bool` (question 1; the user's call, 2026-12-14: "Keep bool").

The user found `remove`'s three contracts inconsistent: `List::remove(i)` panics,
`HashMap::remove(key)` gives `V?`, a set's `remove(v)` gives `bool`. The same holds for
`insert`: `List::insert(i, v)` takes a position, `HashMap::insert(key, v)` a key.

**`_at` names a position; a name without it takes a key or a value.** A position that does
not exist panics, as brackets do; a key that is not there gives `none`. Every positional
method then says so in its name:

| Before | Now | |
|---|---|---|
| `List::remove(i) -> T` | `remove_at(i) -> T` | panics, as now |
| `List::swap_remove(i) -> T` | `swap_remove_at(i) -> T` | panics |
| `List::insert(i, v)` | `insert_at(i, v)` | panics |
| `Extend::insert_slice(i, xs)` | `insert_slice_at(i, xs)` | panics |
| `String::insert(at, c)`, `String::remove(at) -> char` | `insert_at`, `remove_at` | panic |
| `HashMap::key_at`, `value_at`, `value_at_mut`, `SlotMap::key_at` | unchanged | already `_at` |
| `HashMap::remove(key) -> V?`, `SlotMap::remove(k) -> T?` | unchanged | `none` when missing |
| `HashSet::remove(&v) -> bool`, `BitSet::remove(n) -> bool` | unchanged | "was it there": a set holds nothing the caller lacks |

`remove_range(from, to)` and `swap(i, j)` keep their names: there is no keyed method of the
same name for them to be confused with. A `List` then has no `remove` at all, so `xs.remove(i)`
is an error whose fix is `remove_at`, and `dz fix` renames every call: the checker knows the
receiver's type, so the fix is certain.

## The questions, answered (2026-12-14)

1. **A set's `remove`**: keeps `-> bool`, "was it there" (the user: "Keep bool"). A set holds
   nothing the caller does not already have, as Rust, C++ and Python have it.
2. **`insert_at` too**: yes, with the `remove`s ("Yes, take _at"), T-0649.
3. **The naming table in §5.3**: written (the user: "Yes, write it"), as *Which form panics,
   by name*, after *Text*. It is the answer to the review: `get`/`slice` always give `none`,
   `cut` is always the range that panics, and text's short names stand in for the brackets it
   does not have.
4. **`s.as_bytes()`**: not needed. §5.3 already has it as `s as &[]u8`, safe, so byte-heavy
   code uses brackets on that; §5.3's new paragraph says so.

## What was done (2026-12-14)

§5.3 states the rule, with the table above. No program's meaning changed, so there is no §21
row: the forms and their names are D-0100's (r129). The rest of the work landed as its own
tasks: T-0648, the caller's line for a bad position (r279), and T-0649, `_at` (r280).

## Where the code is

| Where | What |
|---|---|
| `crates/dz_project/src/std/collections/list.dz` (`remove` ~151, `swap_remove` ~278) | panic on a bad index |
| `crates/dz_project/src/std/collections/hash_map.dz` (`remove` ~107, `key_at` ~205), `slot_map.dz` (`remove` ~90, `key_at` ~145), `hash_set.dz` (~43), `bit_set.dz` (~56) | the other contracts |
| `crates/dz_project/src/std/text/string.dz`, `string_32.dz` (`insert`, `remove`) | text's |
| `crates/dz_project/src/std/text/text.dz` (`cut_bytes` ~80, `cut_chars` ~112, `cut_bytes_failed` ~329; `byte`, `char` and the `get_`/`slice_` twins beside them) | text's panicking forms |
| `docs/spec/05-types.md` §5.3 *Slices* and *Text*, `14-memory-and-allocators.md` §14.4 | the rule as written |
| `../dazzle-lang.github.io/src/content/docs/` | tour pages that use them |
