---
id: T-0671
title: "A value passed by value to a constructor of the program's own goes to the heap, even when what it builds is in a region"
milestone: M22
status: done
kind: bug
area: memory
---

Found going through the heap sites of `examples/roguelike` (T-0138, 2026-12-15). An owning
value passed by value to a constructor the program wrote, which moves it into a field of
`self`, goes to the heap, "passed to `Named`", even when the value constructed is in a
region; given to a struct literal instead, it goes where the value goes. §14.6 says a value's
owned parts live where the value lives and that a constructor builds into wherever `self` is
placed, and a parameter moved into a field is an owned part of `self`, so this is placement
falling short of its rules (T-0398 is the work on heap sites as a whole).

```dazzle
pub struct Named {
    m_parts: List<i32>
    pub text: String

    pub Named(parts: List<i32>, text: String) {
        m_parts = parts
        self.text = text
    }

    pub fn size(&self) -> usize {
        return m_parts.len() + self.text.len()
    }
}

pub struct Plain {
    pub parts: List<i32>
    pub text: String
}

fn by_ctor(t: &str) -> Named {
    let mut parts = List<i32>()             // heap: passed to `Named`
    parts.push(1)
    return Named(parts, String(t))          // Named: result; String: heap
}

fn by_literal(t: &str) -> Plain {
    let mut parts = List<i32>()             // result: where the caller keeps it
    parts.push(1)
    return Plain{ parts: parts, text: String(t) }   // String: result
}

fn local_ctor(t: &str) -> usize {
    let n = Named(List<i32>(), String(t))   // Named: region; both arguments: heap
    return n.size()
}
```

**Where it shows.** `examples/roguelike`'s powers: `read_formula` hands `Formula(root,
String(text.trim()))` the tree it read and the formula's text, both on the heap
(`game/src/powers.dz:426` and `439`). It costs nothing there, the formulas being read once
into a `static` `Once` and each world's copy placed with the world, which is on the heap
anyway. A program whose constructors take what they keep, a `List` of parts or a name, and
whose values live in regions, pays a heap allocation and a free for each.

**The design question in it.** A function returning what a parameter owns says so, `-> T in
a@home` (D-0097, `DZ0421`), and its caller builds the argument where the result goes. A
constructor has no result type to write that on, and its `self` is new, so the compiler would
have to read it from the body: a parameter the body moves into a field of `self`, and nowhere
else, is built where the caller puts the value constructed. That is placement inferring from a
definition it can see, as "a parameter that stays in the call" already is, and changes no
program's spelling or meaning. If it turns out to need a clause on the constructor instead, or
a constructor's argument to be refused somewhere it is now accepted, that is a language change
and the user's call: ask before building it.

**What done looks like.** `by_ctor`'s and `local_ctor`'s arguments placed as `by_literal`'s
are, a test in `crates/dz_flow/tests/placement.rs`, and the region check (`ties/body.rs`)
agreeing (`the_region_check_refuses_nothing_the_proposer_places_in_the_corpus`). A
constructor that hands a parameter on elsewhere (to a thread, a static, a container it was
lent) keeps it on the heap. It changes where memory goes: `python3 tools/bench_ab.py`
before committing, and the corpus snapshot's diff read line by line.

## Done (2026-12-15)

**The fix: read from the body, as the task proposed, with no clause.** A constructor's
by-value parameter that keeps an allocator, used exactly once, as the whole value of a plain
assignment to a field of `self` that is one of the constructor's own statements, is an owned
part of the value constructed (`moved_into_self_only`, summarised per constructor in
`Staying::ctor_kept`, `crates/dz_flow/src/placement.rs`). A call then treats that argument
as a function's `in a@home` argument is treated: the proposer follows it to where the value
constructed goes (`result_in`), and the region check gives the result its regions and
follows the argument there (`ctor_keeps` in `placed_by_clauses` and `region_clauses`,
`ties/body.rs`). The same summary answers both, so they cannot disagree. A constructor that
hands the parameter on (to a static, a thread, a container it was lent), assigns it under a
branch or a loop, or reads it again does not qualify, and the argument keeps the heap. No
program's spelling or meaning changes, so this is not a language change and needed no
question.

Not changed: the homes analysis (`in x@home`, D-0097), which is about where a parameter's
memory already is, not about the sites a body makes.

**What moved.**
- `examples/roguelike`: 66 heap sites to 64, `read_formula`'s tree and text given to
  `Formula` (`powers.dz:426` and `439`).
- `Band`'s two names (`band.dz:189`, `save.dz:466`) stay on the heap, but for the true
  reason: `Band` keeps them, and the `Band` is put in an `Rc`.
- The corpus snapshot: `tests/run/binary_heap`'s list given to `BinaryHeap<i32>(list)`, which
  `std`'s constructor keeps, left it. None came.
- `a_drop_is_skipped_only_when_its_region_frees_everything`: `Taken(List<i32>())`'s list is in
  the region with `Taken` (18 region sites, from 17). Its drop is still kept.

**Measured** (`tools/bench_ab.py --instructions`, Linux, clang, seven runs a side, against
T-0670's commit):

| program | ms before | ms after |  | MiB before | MiB after | faults before | faults after | Minstr before | Minstr after |  | changed |
|---|---|---|---|---|---|---|---|---|---|---|---|
| astar | 302.3 | 301.5 | 0.997x | 9.7 | 9.7 | 4390 | 4391 | 3320.9 | 3320.9 | 1.0000x |  |
| double_buffer | 724.0 | 723.6 | 0.999x | 10.7 | 10.7 | 3902 | 3902 | 11057.8 | 11057.8 | 1.0000x |  |
| double_buffer run | 719.5 | 720.3 | 1.001x | 7.5 | 7.5 | 2372 | 2372 | 11056.4 | 11056.4 | 1.0000x |  |
| ecs | 121.6 | 121.5 | 1.000x | 2.0 | 1.9 | 134 | 136 | 3091.5 | 3091.5 | 1.0000x |  |
| ecs_frames | 225.5 | 227.3 | 1.008x | 10.9 | 11.0 | 2538 | 2537 | 4368.8 | 4368.8 | 1.0000x |  |
| ecs_frames fresh alone | 230.8 | 229.9 | 0.996x | 10.2 | 10.3 | 2292 | 2292 | 4317.8 | 4317.8 | 1.0000x |  |
| ecs_frames kept lent | 219.0 | 215.6 | 0.984x | 9.5 | 9.7 | 2165 | 2163 | 4237.1 | 4237.1 | 1.0000x |  |
| ecs_frames kept alone | 223.2 | 223.9 | 1.003x | 9.1 | 9.1 | 1998 | 1998 | 4234.9 | 4234.9 | 1.0000x |  |
| ecs_frames fresh buffered | 221.9 | 222.4 | 1.002x | 10.6 | 10.6 | 2363 | 2363 | 4187.5 | 4187.5 | 1.0000x |  |
| ecs_frames kept buffered | 223.3 | 222.2 | 0.995x | 10.5 | 10.4 | 2346 | 2346 | 4178.2 | 4178.2 | 1.0000x |  |
| expr | 91.5 | 92.3 | 1.009x | 86.5 | 87.9 | 3256 | 3642 | 1033.7 | 1033.7 | 1.0000x |  |
| frame | 184.0 | 184.2 | 1.001x | 2.8 | 2.8 | 397 | 397 | 2815.3 | 2815.3 | 1.0000x |  |
| frame_systems | 3127.3 | 3129.3 | 1.001x | 21.1 | 21.2 | 6780 | 6780 | 39621.8 | 39621.8 | 1.0000x |  |
| frame_temps | 223.4 | 223.4 | 1.000x | 5.6 | 5.6 | 1920 | 1921 | 5116.2 | 5116.2 | 1.0000x |  |
| generics | 476.3 | 476.6 | 1.001x | 15.7 | 15.7 | 2160 | 2161 | 3842.2 | 3842.2 | 1.0000x |  |
| json | 125.9 | 125.3 | 0.996x | 151.1 | 151.2 | 5596 | 5596 | 1700.9 | 1700.9 | 1.0000x |  |
| load_once | 71.2 | 70.4 | 0.988x | 125.6 | 125.7 | 4617 | 4613 | 808.4 | 808.4 | 1.0000x |  |
| nbody | 260.2 | 258.7 | 0.994x | 2.2 | 2.2 | 262 | 247 | 27852.5 | 27852.5 | 1.0000x |  |
| parse_then_build | 170.7 | 170.5 | 0.998x | 171.1 | 171.2 | 36008 | 36005 | 2871.7 | 2871.7 | 1.0000x |  |
| raytrace | 466.9 | 466.9 | 1.000x | 3.2 | 3.2 | 480 | 481 | 5505.6 | 5505.6 | 1.0000x |  |
| short_threads | 368.4 | 369.6 | 1.003x | 2.0 | 2.0 | 109 | 110 | 330.1 | 330.1 | 1.0000x |  |
| words | 114.5 | 114.5 | 1.000x | 27.7 | 27.8 | 2266 | 2266 | 1623.2 | 1623.2 | 1.0000x |  |

`expr`'s peak, 1.4 MiB higher, is noise: the new `bench_ab`, run after it, found every program's generated C the same from both compilers, `expr`'s included.

Not measured on Windows.

**Tests.** `what_a_constructor_keeps_goes_where_the_value_constructed_goes` in
`crates/dz_flow/tests/placement.rs`: the task's `by_ctor`, `by_literal` and `local_ctor`,
placed alike, and three constructors whose argument keeps the heap (one handing it to a
`Mutex` static, one assigning it under an `if`, one reading it before assigning it); the
region check refusing none.

## Where the code is

| Piece | Location |
|---|---|
| "passed to `X`": an argument leaving through a call | `escape_of`'s `Up::Expr` arm, `crates/dz_flow/src/placement.rs` (`leaves(format!("passed to `{name}`"), …)`, about line 3888) |
| A by-value parameter that stays in the call, read from the callee's body | the parameter summaries `dz placements`' hover reads; `holds_part` and `boxes_argument`, the same file |
| A constructor building into `self`'s placement | `result_functions` and the constructor prologue: `placement.rs`, and `crates/dz_c/src/lower.rs` |
| What a constructor keeps of its arguments | `Staying::ctor_kept`, `ctor_keeps` and `moved_into_self_only`, `placement.rs`; read by `result_in` there and by `ctor_keeps` in `crates/dz_flow/src/ties/body.rs` |
| The game's case | `read_formula` and `Formula`, `examples/roguelike/game/src/powers.dz` |
