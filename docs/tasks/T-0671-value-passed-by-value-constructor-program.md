---
id: T-0671
title: "A value passed by value to a constructor of the program's own goes to the heap, even when what it builds is in a region"
milestone: M22
status: open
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

## Where the code is

| Piece | Location |
|---|---|
| "passed to `X`": an argument leaving through a call | `escape_of`'s `Up::Expr` arm, `crates/dz_flow/src/placement.rs` (`leaves(format!("passed to `{name}`"), …)`, about line 3888) |
| A by-value parameter that stays in the call, read from the callee's body | the parameter summaries `dz placements`' hover reads; `holds_part` and `boxes_argument`, the same file |
| A constructor building into `self`'s placement | `result_functions` and the constructor prologue: `placement.rs`, and `crates/dz_c/src/lower.rs` |
| The game's case | `read_formula` and `Formula`, `examples/roguelike/game/src/powers.dz` |
