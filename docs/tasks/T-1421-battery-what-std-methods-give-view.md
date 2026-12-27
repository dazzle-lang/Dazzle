---
id: T-1421
title: A battery of what std's methods give a view of, read after it ended
milestone: M22
status: done
kind: feature
area: flow
filed: 2026-12-27
---

T-1433 was a hole in the check over simple instructions that every corpus had missed: `xs.filter(f)` over a list of views lost what the elements refer to. The programs of the corpora are of the containers more than of
what their methods give, and few hold a view in a container. `tools/fuzz_std_views.py` writes those: it reads the methods of `std` from its sources, so one added later is asked too, and takes every one whose result holds a view.

- **What the container holds**: `i32`, `String`, a struct with a `String`, `&i32`, `&str`, a view struct, a list of each, and an optional and a tuple of the last three. The containers are `List`, `Deque`, `HashMap` (by its
  values and by its keys), `HashSet`, `SlotMap`, `BinaryHeap`, a slice, `String`, `str` and `Path`.
- **What is kept**: the result, what is taken out of it, or the view that the element is, copied out.
- **What ends**: the container (cleared, grown, given away, replaced, out of scope), or the memory that the elements view.

Each is a `bad` program, ended and then read, and a `good` one, read and then ended. A third kind, `fine`, ends the container and reads what was never of it, such as a `&i32` that was an element. What a check accepts of
the bad is run under AddressSanitizer, and is a hole only if that finds freed memory read.

## What it says

129 methods, 32185 programs, some two minutes with four jobs. Of the 15716 bad ones, accepted and reading freed memory:

| `dz` | by `dz check` | by the new check alone |
|---|---|---|
| before T-1433 | 164 | 74, all through `filter`: T-1433 |
| with T-1434 | 0 | 0 |

The 164 were the older check's alone: what `indexed()` gives of elements that are or hold views, read after the container ended, and a view copied out of a list of lists that `iter`, `iter_mut` or `indexed` walks.

None of the 13082 good programs is refused with T-1434. **Of the 3387 fine ones, 1005 are**, and 236 of those were accepted before both checks decided. Run under AddressSanitizer, none of the 236 reads anything freed:

```dz
fn main() {
    let s = String("a text long enough to live on the heap")
    let mut xs = HashMap<i64, &str>()
    xs.insert(1, s.as_str())
    let r = xs.remove(&1) or unreachable
    xs.clear()
    println!("{}", r)   // DZ0413, and the text is `s`'s
}
```

A result may view the container's own memory where that holds a value of the type viewed, as far as the new check knows: with an `i32` key a `&i32`, and a map's control bytes are `u8`, as a `&str`'s are. With an `i64` key
a `&i32` is accepted. It is `remove` and `replace` of a map, taking a `(&i32, i32)` out of a `List`, `Deque` or `SlotMap`, and `indexed` over a `HashSet<&str>`.

## What it does not ask

- Two methods in a row, but for what an iterator, an optional or a slice needs to be read.
- What a wrong program prints: only freed memory read tells.
- An iterator of a `Deque` or a map kept while the container is cleared or grown: it looks its element up in the container again, so nothing freed is read. The new check accepts those 288 programs and `dz check` refuses them.
  They are told apart, as "not a test".

## Where the code is

| What | Where |
|---|---|
| the battery | `tools/fuzz_std_views.py`: `Sources` reads `std`, `holders` are the containers, `kept` what is kept, `functions` the programs of one call |
| how to run it | `docs/testing.md`, "Fuzzing the ties check" |
| a place somewhere under another, by its type | `crates/dz_flow/src/steps/ties/place.rs`: `Places::child` |
