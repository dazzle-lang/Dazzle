---
id: T-0529
title: A lent struct goes to the heap whole, though the lending call may grow only one of its lists
milestone: M19
status: done
kind: bug
area: threads
---

**Found on 2026-12-10**, looking into T-0521; the user asked for it to be fixed later. Needs
no input: the spec already says what is right.

Spec §22.12: "A caller puts what it gives there on the heap **where the function may grow
it, which its `kills` clause says**." Placement puts everything the lent local holds on the
heap instead. `dz placements` on this program:

```dz
struct World {
    pub units: List<Unit>
    pub names: List<String>
}

fn add_names(names: &mut List<String>) kills names@items {
    names.push(String::from("new"))
}

fn age(units: &mut List<Unit>) {
    for &mut u in units {
        u.hp -= 1
    }
}

fn frame(w: &mut World) kills w.names@items lends w {
    parallel {
        add_names(&mut w.names)
        age(&mut w.units)
    }
}

fn main() {
    let mut w = World{ units: List<Unit>(), names: List<String>() }   // both lists: heap
    frame(&mut w)
}
```

Both of `w`'s lists are "heap: lent to another thread". Only `names` may grow on another
thread; `units` is written in place and should stay in `main`'s region. The same world
lent where nothing grows stays in the region, correctly: a `parallel for` changing values
in `main`'s own body, or a call of `fn tick(w: &mut World) lends w` that kills nothing.

**What to change.** The ties walk records what is lent as whole locals
(`BodyAnalysis::lent: Vec<(LocalId, Span)>`, filled by `lend_to_thread`), and placement
sends every allocation site under a lent local to the heap (`escape_of_all`, the
"lent to another thread" arm). Record instead, for each lending call, the places its `kills`
clause binds in the caller, as the call's kills are bound (`signature.effects`), and for a
`parallel` block or `parallel for` in the body itself, what each call or pass may grow
(its own `kills`, as the §22.8 checks read it). Then a site goes to the heap only when the
place it is stored into is under one of those: `w.names`'s list, not `w.units`'s. What
`lends` keeps apart from other arguments (DZ0434) stays the whole parameter, as now.

A stored function type that says `kills w lends w` still sends all of `w`: that is what the
type says, and T-0521 is the question of whether it should say less.

**Tests.** `tests/run` or a placement test (`crates/dz_flow/tests/placement.rs`) with the
program above: `units` in the region, `names` on the heap; the program's output unchanged
under `tsan` (CI's rows), since a list grown on another thread must still never be in a
region.

**Done on 2026-12-14.** The ties walk records, beside the whole locals, the place under each
that another thread may grow (`BodyAnalysis::lent_places`): a lending call's kills of the lent
root, below the argument's own fields, and for a `parallel` call what each argument reaches
where its callee's `kills` names that parameter. Placement follows a site into its `let`
through the struct literals that hold it and sends it on only when a lent place meets its
path, and a `parallel` call in the body takes the same answer. The task's program now puts
`units` in `main`'s region and `names` in the shared region (heap, before D-0161), for a
lending call and for a `parallel` block in `main` alike: the placement test
`only_the_part_a_lending_call_grows_is_lent` and `tests/run/lent_part`. That program is clean
under ThreadSanitizer with clang and gcc, regions on and off.

The `parallel` rule changed seven sites of the corpus, each a body-level call that writes
through a `&mut` or a view but has no `kills`, so by §6.7 grows nothing. They are in
`examples/ecs`, `ecs_side_by_side`, `pack_query`, `shared_reads`, `parallel_rc` and
`workers` (two). They left the shared region for `main`'s (the
`what_the_corpus_sends_out_of_a_region_is_pinned` snapshot loses those seven lines, and gains
none). Left as before: an assignment into a field (`w.units = List()`) lends the whole local,
and so does a body the walk did not follow to its end.

Not measured on Windows.

Measured with `tools/bench_ab.py --instructions` on Linux: no bench program changes. Each
one's generated code is the same, so instructions are equal on every row, and the time and
peak differences are noise. `expr`'s faults (3258 → 3512) are its own spread, which
`bench_pins` shows as 2463 to 3684 over nine runs of one build. `bench_pins` passes. None of
the bench programs lends a struct that a call grows only in part, so the gain is in the
corpus sites above, not in this table.

Before: HEAD (ae1d38f60). After: the working tree. clang, --release, median of 7 runs a side, alternating; load 1.11 at the end.

| program | ms before | ms after |  | MiB before | MiB after | faults before | faults after | Minstr before | Minstr after |  | changed |
|---|---|---|---|---|---|---|---|---|---|---|---|
| astar | 301.5 | 302.3 | 1.003x | 9.7 | 9.6 | 4391 | 4392 | 3320.9 | 3320.9 | 1.0000x |  |
| double_buffer | 724.5 | 722.7 | 0.998x | 10.6 | 10.7 | 3903 | 3903 | 11057.8 | 11057.8 | 1.0000x |  |
| double_buffer run | 721.7 | 720.6 | 0.999x | 7.4 | 7.5 | 2371 | 2373 | 11056.4 | 11056.4 | 1.0000x |  |
| ecs | 120.9 | 121.2 | 1.002x | 1.9 | 1.9 | 135 | 134 | 3091.5 | 3091.5 | 1.0000x |  |
| ecs_frames | 223.4 | 225.4 | 1.009x | 11.0 | 10.9 | 2536 | 2537 | 4368.8 | 4368.8 | 1.0000x |  |
| ecs_frames fresh alone | 230.0 | 229.0 | 0.996x | 10.2 | 10.2 | 2291 | 2291 | 4317.8 | 4317.8 | 1.0000x |  |
| ecs_frames kept lent | 217.4 | 218.5 | 1.005x | 9.6 | 9.6 | 2162 | 2164 | 4237.1 | 4237.1 | 1.0000x |  |
| ecs_frames kept alone | 224.8 | 224.5 | 0.999x | 9.1 | 9.0 | 1997 | 1996 | 4234.9 | 4234.9 | 1.0000x |  |
| ecs_frames fresh buffered | 224.0 | 222.1 | 0.992x | 10.6 | 10.6 | 2363 | 2362 | 4187.5 | 4187.5 | 1.0000x |  |
| ecs_frames kept buffered | 222.4 | 223.0 | 1.002x | 10.4 | 10.5 | 2345 | 2346 | 4178.2 | 4178.2 | 1.0000x |  |
| expr | 92.8 | 92.0 | 0.991x | 86.6 | 87.2 | 3258 | 3512 | 1033.7 | 1033.7 | 1.0000x |  |
| frame | 185.0 | 184.0 | 0.994x | 2.7 | 2.8 | 398 | 396 | 2815.3 | 2815.3 | 1.0000x |  |
| frame_systems | 3129.3 | 3128.3 | 1.000x | 21.2 | 21.2 | 6780 | 6779 | 39621.8 | 39621.8 | 1.0000x |  |
| frame_temps | 224.5 | 224.4 | 1.000x | 5.6 | 5.5 | 1920 | 1920 | 5116.2 | 5116.2 | 1.0000x |  |
| generics | 476.4 | 476.4 | 1.000x | 15.6 | 15.7 | 2159 | 2159 | 3842.2 | 3842.2 | 1.0000x |  |
| json | 125.8 | 125.3 | 0.996x | 151.1 | 151.1 | 5597 | 5597 | 1700.9 | 1700.9 | 1.0000x |  |
| load_once | 71.7 | 71.3 | 0.994x | 125.7 | 125.6 | 4613 | 4614 | 808.4 | 808.4 | 1.0000x |  |
| nbody | 255.6 | 257.6 | 1.008x | 2.1 | 2.2 | 249 | 260 | 27852.5 | 27852.5 | 1.0000x |  |
| parse_then_build | 172.2 | 171.8 | 0.998x | 172.0 | 171.9 | 35957 | 35959 | 2871.7 | 2871.7 | 1.0000x |  |
| raytrace | 468.7 | 466.7 | 0.996x | 3.3 | 3.3 | 479 | 480 | 5505.6 | 5505.6 | 1.0000x |  |
| short_threads | 382.8 | 376.1 | 0.982x | 2.0 | 1.9 | 110 | 109 | 329.9 | 329.9 | 0.9999x |  |
| words | 114.5 | 114.7 | 1.001x | 27.8 | 27.7 | 2268 | 2267 | 1624.0 | 1624.0 | 1.0000x |  |

## Where the code is

| What | Where |
|---|---|
| What another thread may grow, by place | `lend_place`, `BodyAnalysis::lent_places`, `record_lends`, `record_parallel`'s `may_kill`, the `parallel for` arm, `crates/dz_flow/src/ties/body.rs` |
| What is lent, as whole locals (DZ0434, `lends`) | `lend_to_thread`, `BodyAnalysis::lent`, the same file |
| Placement reading it | `cx.lent` and `lent_complete` in `place_body`; `escape_of_all` (`site_under`, `following`), `fields_within`, `not_grown_by`, `fields_of_local`, `crates/dz_flow/src/placement.rs` |
| Tests | `only_the_part_a_lending_call_grows_is_lent`, `crates/dz_flow/tests/placement.rs`; `tests/run/lent_part` |
| The rule | spec §22.12, §6.7 (no clause kills nothing), D-0119, D-0161 |
