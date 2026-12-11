---
id: T-0563
title: The region check stops at an arm's value where the proposer follows it out
milestone: M22
status: done
kind: bug
area: placement
---

**Found on 2026-12-11**, after the roguelike's fourth feature (T-0138) landed:
`the_region_check_refuses_nothing_the_proposer_places_in_the_corpus` failed on `master`.
`read_armoury` (`examples/roguelike/game/src/bestiary.dz`) makes a gear's name on every pass
of its loop as an arm's value, `let item = switch k { case Weapon { Item{ name:
String(rest), … } } … }`, and pushes the item into `out.gear`, which keeps everything and
is returned. The proposer follows the arm's value out to the `switch` and its `let`
(`valued_by`, T-0334) and placed each name where the caller keeps the armoury; the region
check's two loop rules, `kept_each_pass` (T-0145) and `grown_each_pass` (T-0146), climbed
only through `holds_part`, stopped at the `Item{…}`, found no `let` or call there and
refused all three, which then kept the heap. Safe, but the two disagreed, which the test
forbids. It came with `master`'s pinned list one line out (`roguelike_sim`), red too.

**Done 2026-12-11.** `placement::value_parents` gives every expression's parent with one
more edge, from a block's value to the `switch`, `if`, `if let`, `or` or plain block it is
the value of, and `placement::held_top` climbs both; the two loop rules climb with them, so
the check sees what the proposer saw. An arm's value given straight to `push`, which the
proposer keeps on the heap (T-0334's test), is still its call: the check only accepts more.
`bench_ab --instructions` over the suite (2026-12-11, Linux, clang; the working tree also
held the next commit, a switch's temporary dropped): instructions the same to four places
on every program, time and peak within noise, no row worse. The suite has no program that builds an arm's value on every
pass; the roguelike reads its gear once, as a game begins. Not measured on Windows.

| program | ms before | ms after | MiB before | MiB after | Minstr before | Minstr after |
|---|---|---|---|---|---|---|
| astar | 304.1 | 303.5 | 9.6 | 9.5 | 3323.9 | 3323.9 |
| ecs | 124.7 | 125.4 | 2.0 | 2.0 | 3091.4 | 3091.4 |
| ecs_frames | 224.5 | 221.7 | 11.0 | 10.9 | 4385.2 | 4385.2 |
| expr | 92.8 | 94.7 | 87.3 | 86.6 | 1043.4 | 1043.4 |
| frame | 186.6 | 187.1 | 2.8 | 2.8 | 2884.8 | 2884.8 |
| frame_systems | 3139.9 | 3132.4 | 21.1 | 21.2 | 39807.9 | 39807.9 |
| frame_temps | 225.2 | 224.9 | 5.6 | 5.6 | 5134.2 | 5134.2 |
| generics | 475.8 | 475.8 | 15.7 | 15.6 | 3840.3 | 3840.3 |
| json | 128.5 | 128.2 | 151.1 | 151.1 | 1717.1 | 1717.1 |
| load_once | 69.3 | 69.4 | 125.6 | 125.7 | 808.4 | 808.4 |
| nbody | 255.4 | 255.5 | 2.2 | 2.2 | 27852.5 | 27852.5 |
| parse_then_build | 173.5 | 174.1 | 172.0 | 172.0 | 2923.6 | 2923.6 |
| raytrace | 465.5 | 467.7 | 3.3 | 3.3 | 5505.6 | 5505.6 |
| short_threads | 374.0 | 373.5 | 2.0 | 2.0 | 331.5 | 331.6 |
| words | 110.7 | 111.0 | 27.8 | 27.7 | 1608.2 | 1608.2 |

`expr`'s 2% in time came with the same instructions and fewer page faults: noise. The
`ecs_frames` variants, all within 1% but `kept lent`'s 3.5% faster, likewise.

## Where the code is

| Piece | Location |
|---|---|
| The climb both sides share | `crates/dz_flow/src/placement.rs`, `holds_part`, `value_parents`, `held_top` |
| The proposer's climb out of a block | `crates/dz_flow/src/placement.rs`, `valued_by` |
| The check's loop rules | `crates/dz_flow/src/ties/body.rs`, `region_site`, `kept_each_pass`, `grown_each_pass` |
| The test | `crates/dz_flow/tests/placement.rs`, `an_arm_value_kept_by_a_let_and_pushed_is_built_where_the_list_lives` |
