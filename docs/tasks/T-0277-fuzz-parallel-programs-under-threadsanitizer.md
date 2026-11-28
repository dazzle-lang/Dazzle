---
id: T-0277
title: Fuzz parallel programs under ThreadSanitizer
milestone: M19
status: done
kind: feature
area: testing
---

`tools/fuzz_ties.py` (T-0134) writes programs no one wrote by hand and runs those the checker
accepts under AddressSanitizer: one that is accepted and reaches freed memory is a hole in the
ties check. CI runs a fixed seed (`ties_fuzzer_finds_no_hole_under_sanitizers` in
`crates/dz/tests/run.rs`).

The same for threads: generate programs with `parallel` blocks and `parallel for` loops over
locals, fields, elements, parameters and `Rc`s, writing and reading them in every combination,
and run every one the checker accepts under ThreadSanitizer (`-fsanitize=thread`). An accepted
program with a report is a hole in §22's checks. A fixed seed in CI, beside T-0248's job, and
more seeds by hand.

**Done 2026-11-28: `tools/fuzz_parallel.py`.** Each case writes a list on other threads while
reading a place that may be the same memory:

- written: a local, a field, an element of a `List` or an array (by constant and by index), a
  tuple's part, the value in an `Rc` or a `Box`; looped over directly, through a `&mut` held
  in a local, or as a slice;
- by a `parallel for` whose passes write their element, or a `parallel { … }` block one of
  whose calls writes the whole list, in place or in a function that `lends` it;
- beside a read of the same place, a sibling, the struct, array or tuple it is in, a slice of
  it or of another, a view struct viewing it, a `&` held in a local, another `Rc`, the `Box`.

Each batch is checked until no case in it is refused, since some of §22's checks are the type
checker's (DZ0433 for a loop's subject) and one refusal there stops the ownership checks for
the whole module. Accepted cases are built under ThreadSanitizer and run; `--refused` builds
the refused ones too, to count which race. CI's `tsan` job runs seed 1, 120 cases, on clang++
and g++ (`parallel_fuzzer_finds_no_race_under_thread_sanitizer`).

**What it found**, in its first runs, each fixed the same day with a program in
`tests/errors`:

1. `parallel for &mut x in ls[i][0..N]` reading `ls`: a slice of a `List` is a call of
   `cut_mut`, which `dz_check`'s `field_path` did not see through (`sliced_receiver`);
   `parallel_for_over_a_slice_reads_its_list.dz`.
2. A slice of the written list held in a local, `let sl = xs[0..N]`, read in the loop: the
   passes write `xs[*]` and the slice views `xs.m_data`'s storage, and neither covered the
   other. A read is compared with the container whose elements are written.
3. A tuple's part through a reference, `let r = &mut t.0` looped over while the body reads
   `t.0`: a tuple's part reads its tuple without the `Local` arm, so the read was never seen
   (`pass_read`).

The last two are in `parallel_for_reads_its_container_by_another_name.dz`, with T-0276's.

**Not generated yet**: `spawn` and `Mutex`, atomics, a `parallel for` over a query keyed by
type (§22.8, not built), a write through a view struct, and nested parallel constructs beyond a
loop or block inside a block's call; every place is a `List<i32>` or made of them.

## Where the code is

| Piece | Location |
|---|---|
| The fuzzer | `tools/fuzz_parallel.py`: `WRITTEN`, `READ`, `SUBJECTS`, `WRITERS`, `gen_case` |
| Its CI test | `parallel_fuzzer_finds_no_race_under_thread_sanitizer` in `crates/dz/tests/run.rs`; the `tsan` job in `.github/workflows/ci.yml` |
| The single-threaded fuzzer it follows | `tools/fuzz_ties.py`; `ties_fuzzer_finds_no_hole_under_sanitizers` |
| The checks it found holes in | `field_path`, `sliced_receiver` in `crates/dz_check/src/check/parallel_for.rs`; `pass_read`, `pass_alias_reads` in `crates/dz_flow/src/ties/body.rs` |
