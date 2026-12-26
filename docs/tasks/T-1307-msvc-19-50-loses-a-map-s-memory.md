---
id: T-1307
title: A release build with MSVC 19.50 reads a null pointer in a map just made
milestone: M22
status: done
kind: bug
area: codegen
filed: 2026-12-26
---

The smallest program known, found by `tools/fuzz_mix.py` (seed 94000). `dz run --cc cl --release` dies of an access violation, each time; with gcc, with clang under ASan, and with
`cl` in a debug build it prints what it should:

```dz
struct Loud {
    pub id:   i32 = 777
    pub text: String
}

impl Drop for Loud {
    fn drop(&mut self) {}
}

fn made(n: i32) -> Loud {
    return Loud{ id: n, text: format!("the text of number {}, long enough for the heap", n) }
}

fn counts() -> HashMap<i32, i32> {
    let mut m: HashMap<i32, i32> = HashMap()
    return m
}

fn louds() -> HashMap<i32, Loud> {
    let mut m = HashMap<i32, Loud>()
    return m
}

fn one_if(b: bool) -> i32 {
    return if b { 1 } else { 0 }
}

fn go(_p: Loud) {
    let mut m = louds()
    m = HashMap()
    m.insert(3, made(2))
    print!("{},{} ", one_if([1, (counts().get(&0) or 2)] != [1, 1]), 1)
}

fn main() {
    go(made(1))
    println!("end")
}
```

## What is known

- It is the compiler's, as far as can be told: the C is what every other compiler runs right, and has nothing in it that says the map is not changed. In `HashMap::place`,
  `(*self).m_ctrl[slot]` after `grow_to(self, …)` is `cmp byte ptr [r11], 0FFh`, `r11` the slot alone: the `m_ctrl` of the map just made, null, is taken past the call that sets it.
- **Only toolset 14.50** (`cl` 19.50.35717), and only with `/O2 /GL` and `__forceinline` (`/DDZ_OPTIMIZE`), as a release build passes. The same C built by 14.44 (19.44.35219) and 14.38
  (19.38.33133) with the same flags is right.
- **What avoids it here**: any one of an older toolset, `/O1`, no `/GL`, or `/d2SSAOptimizer-`, which Microsoft does not document. `/Oi-` does too, and
  **is no cure**: `tests/bench_programs/words`, right without it, dies of an access violation with it.

Measured (2026-12-26, `bench_ab --cc cl`, the same `dz` on both sides, median of 9 runs, 5 for the second column):

| program | no `/GL` | `/d2SSAOptimizer-` |
|---|---|---|
| words | 1.62x | 1.09x |
| json | 1.38x | 1.08x |
| raytrace | 3.09x | 1.20x |
| nbody | 1.05x | 1.15x |
| ecs | 2.16x | 0.81x |
| astar, expr, frame, generics | 1.17x to 1.26x | not measured |

From Git Bash a flag that starts with `/` is rewritten to a path and never reaches `cl`: set it from a `.cmd`, or with `MSYS_NO_PATHCONV=1`.

## What was done

An optimised build with toolset 14.50 or 14.51 passes `/d2SSAOptimizer-` (the owner's call, 2026-12-26: a program that is right before one that is fast). Leaving `/GL` out costs up to three times.
CI has 14.52, which is not known to be wrong and gets no flag: the test builds the program above with whatever toolset is there, so it fails where one needs it.

Not reported to Microsoft: that is the owner's to do. The C is what `dz c` writes for the program above.

## Where the code is

| What | Where |
|---|---|
| the cure | `msvc_cure` in `crates/dz/src/toolchain.rs`; `a_map_just_made_is_read_right_by_cl_in_a_release_build` in `crates/dz/tests/run/emitted.rs` |
| the flags | `Optimize`, `lto` in `crates/dz/src/toolchain.rs`; `/DDZ_OPTIMIZE` in `crates/dz/src/cbuild.rs` |
| the C | `HashMap::place`, `free_slot`, `grow_to` in `crates/dz_project/src/std/collections/hash_map.dz`; `DZ_INLINE` in `dz_rt.h` |
