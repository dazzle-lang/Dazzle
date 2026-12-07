---
id: T-0460
title: A reference result says exactly where it points, and must say it
milestone: M12
status: done
kind: feature
area: ownership
---

**Settled by the user on 2026-12-07 (D-0155), built in three tasks.** This one is rule 1 and
`@*` (rule 4); rule 2, a required `in` that `dz fix` writes, with rule 5, is T-0463;
rules 3 and 6, a view struct's named ties filled with `into @t`, are T-0464. The design
below is kept whole, as it was settled, since the three build on it. Reported from a
session using Dazzle on a real project, where it ruled out an undo `Edit` guard and any
scoped "begin, change, commit" over a container. It also takes in a second problem found
while discussing it: a change made through a reference ends that reference itself.

## What goes wrong today

A guard over a list dies when the list grows through it:

```dz
view struct Edit {
    m_list: &mut List<i32>
    pub Edit(list: &mut List<i32>) { m_list = list }
    pub fn list(&mut self) -> &mut List<i32> { return m_list }
}

let mut e = Edit(&mut xs)
e.list().push(1)
e.list().len()      // DZ0413: `e` points "anywhere in `xs`", and a push changed `xs`
```

So does an accessor, at its second use, if the first changed what the field owns:

```dz
fn hero_of(w: &mut World) -> &mut Actor { return &mut w.hero }

let h = hero_of(&mut w)
h.pack.push(5)          // "this call kills `w`"
h.hp = 3                // DZ0413: `h` points into `w`
```

`fn wrap(list: &mut List<i32>) -> &mut List<i32> { return list }` is the same, with
`r.push(1)` then `r.len()`. All three programs are safe: a push moves the array the list
owns, never the `List` or the `Actor` the reference points at.

They are refused because a caller checks a call against the signature only, and no
signature can say where its result is. A result with no `in` is "in its one view input as a
whole" (§6.7), which the checker keeps as a *broad* view (`Origin::broad`): one that may be
anywhere under `w`, what `w` owns included. A change made through it cannot be placed more
exactly than that, so it is recorded as a change somewhere in `w` (T-0324), which ends every
view into `w`, the one it was made through among them. And a clause does not help: `in
w.hero` also names everything `w.hero` owns, a constructor takes no `in` at all (`DZ0202`),
and `doc.edit()` can only say `-> Edit in self`.

## The design

### 1. A place named in `in` or a `tie` is that place's own bytes

That is the value, with its inline fields, but not what it owns behind a pointer. A path
goes on to that: `in w.hero.pack@items` is the array `pack` owns. `kills` keeps its meaning,
a place and everything under it, since killing a place destroys what it owns. A kill ends a
view when the view lies in the killed branch.

```dz
fn hero_of(w: &mut World) -> &mut Actor in w.hero { return &mut w.hero }

let h = hero_of(&mut w)
h.pack.push(5)      // kills w.hero.pack@items: the array, not the Actor `h` points at
h.hp = 3            // fine

let first = &h.pack[0]
h.pack.push(1)
println!("{}", first)   // DZ0413: it was in the array that moved
```

`in w` would hold for `hero_of` too, since `hero` is inline in `World`, but then a change
made through `h` can only be placed "one step below somewhere in `w`", which ends a view into
`w.villain.name@text` as well. `in w.hero` places it exactly.

What this gives without anything more:

- A change made through a reference never ends that reference: what a call through `h`
  moves is what `h`'s value owns, and ownership is a tree, so it cannot hold `h`'s value.
- `fn wrap(list: &mut List<i32>) -> &mut List<i32> in list` works: `r` is the `List`, and a
  push kills `list@items`.
- A `String` field: `&h.name` is in `w.hero`'s own bytes, and `h.name.as_str()` is in
  `w.hero.name@text`. `h.name.push_str("!")` ends the second, not `h`.

### 2. Every result that is a reference or a view struct says `in`

Leaving it out is an error, and `dz fix` writes the **narrowest** clause the body gives
(the user's call, 2026-12-07): `return &mut w.hero` gives `in w.hero`, `return &w.hero.pack[0]`
gives `in w.hero.pack@items`, and a body returning from two places gives `in (w.hero,
w.villain)`. The body is held to it, `DZ0414`, as it is today. Where a caller's use fails
because a clause is wider than its body, the help names the narrower one, as today
(T-0308).

### 3. A view struct's ties, bound by its constructor or by a function

The spelling is the user's, 2026-12-07: `list: &mut List<String> into @list` on a parameter,
`into` rather than `in` because the argument goes into the tie, where `in` says where a
reference points; `into` is a keyword only there, so a parameter may still be named `into`.
A bare `@list` is a tie of the value being made: the argument for `list` is where `@list`
is, exactly as it was given. `Edit(&mut xs)` is at `xs`; an argument that was already
anywhere in `world` stays so. The body must keep under `@list` something in the parameter's
own bytes, or `DZ0414`.

A function or method returning a view struct says where its ties are with `in`, as any
result does: `-> Edit in self@lines`, and for two ties from two parts of `self`, `-> Merge
in (self@a, self@b)` (the user's, 2026-12-07). A function building one over two of its
parameters writes both: `fn merge(a: &mut List<i32> into @into, b: &mut List<i32> into @from) ->
Merge`.

D-0093 point 3, "one tie for everything its fields view", becomes: one tie for each tie the
struct declares, and the value is alive while all of them are.

```dz
view struct Edit {
    m_list: &mut List<String>
    m_len: usize
    m_keep: bool
    tie @list = m_list                    // what `m_list` refers to: the List itself
    tie @items = m_list@items             // the array that List owns

    pub Edit(list: &mut List<String> into @list) {
        m_list = list
        m_len = m_list.len()
        m_keep = false
    }

    pub fn lines(&mut self) -> &mut List<String> in self@list {
        return m_list
    }

    pub fn first(&self) -> (&String)? in self@items {
        return m_list.first()
    }

    pub fn commit(&mut self) {
        m_keep = true
    }
}

impl Drop for Edit {
    fn drop(&mut self) {
        if !m_keep {
            m_list.truncate(m_len)        // nothing committed: roll back
        }
    }
}

pub struct Doc {
    m_lines: List<String>
    tie @lines = m_lines

    pub fn edit(&mut self) -> Edit in self@lines {
        return Edit(&mut m_lines)
    }

    pub fn count(&self) -> usize {
        return m_lines.len()
    }
}

fn main() {
    let mut doc = Doc()
    {
        let mut e = doc.edit()
        e.lines().push(String("hello"))   // moves the array: `e` lives on
        e.lines().push(String("world"))
        e.commit()
    }
    {
        let mut e = doc.edit()
        e.lines().push(String("draft"))
    }                                     // not committed: rolled back
    println!("{}", doc.count())           // 2
}
```

What stays refused, because it is wrong:

```dz
let mut e = doc.edit()
let first = e.first() or return           // in `@items`: the array
e.lines().push(String("x"))               // moves the array
println!("{}", first)                     // DZ0413

let mut e = doc.edit()
let moved = doc                           // moves the List `e` points at
e.lines().len()                           // DZ0413

pub fn edit(&mut self) -> Edit in self@lines {
    return Edit(&mut m_pages[0])          // DZ0414: this is in `self.m_pages@items`
}
```

### 4. `in self@*` is anywhere in `self`, what it owns included

The user's call, 2026-12-07. A trait method has no body, so `Index`'s `index` must allow any
implementation, and a `pub` function may want room to change, as a wide `kills` clause
gives. It is today's broad view, spelled out. A change made through such a result still
never ends that result: what a call through `r` moves is what `r`'s value owns, wherever `r`
is.

### 5. From four places under one parameter, `dz fix` writes the parameter

As `kills` does (the user's call, 2026-12-07): `in (w.hero, w.villain, w.boss, w.pet)`
becomes `in w`.

### 6. A view struct names every tie, and its constructor says which tie each argument fills

The user's call, 2026-12-07, over keeping one unnamed tie for a struct that declares none.
A reference, slice, `&str` or `view` argument written `into @t` is kept under `@t`; one with no
clause is only read, and the struct is not tied to it. A body that stores what no clause
lets it is `DZ0414`, and `dz fix` adds the `tie` and the `into @t`. So the signature says
which arguments the struct keeps, and an error can say which tie a value lives through:

```dz
view struct Cursor {
    m_text: &str
    m_pos: usize
    tie @text = m_text

    pub Cursor(text: &str into @text, opts: &Options) {
        m_text = text
        m_pos = opts.start        // only read: `opts` is not kept
    }
}

let c = Cursor(src.as_str(), &opts)
opts.start = 5                    // `c` lives on
```

The adapters in std that declare no tie today (`Map`, `Filter`, `Indexed`, `Chars`) gain one
for each field that holds a view, and their constructors an `into @t` for each argument they
keep. D-0093 point 3, "one tie for everything its fields view", is replaced by this rule.

## Kept from before

- **Said in the spec (§6.7):** a write to an enum or optional ends every view
  into its payload, though the payload is inline (`Origin::payload`); a short `String`'s text
  is inside the `String`, so `@text` is declared over it and moving the string ends it.
  Own bytes means a kill of a tie of a place never ends a view of the place itself, not that
  the place's bytes never change.

## The migration

Counted 2026-12-07: `std` has 92 reference results, 19 with no `in`; the examples 14, 3 with
none. `std` also writes `in self` 22 times, and each must be checked against its body, since
`in self` becomes `self`'s own bytes and some may return into `self@items`. `dz fix` writes
every one; read its diff.

## To build, in order

1. T-0461, the hole where a body is not held to a view struct's `in`. It needs no input,
   and the rest stands on it.
2. Rule 1 in `dz_flow`: an origin `in` a place is that place's own bytes, a kill through it
   placed exactly.
3. Rule 2: a missing clause is an error (a new code in `dz_diag`'s ownership range), and
   `dz fix` writes the narrowest. Migrate `std` and the examples.
4. Rule 3: parse `into @t` on a parameter (`dz_parse`), check it names a declared tie
   (`dz_check`), bind each tie at the call and hold the body to it (`dz_flow`).
5. Spec §6.7, a decision (revising D-0093 point 3 and §6.7's elided `in`), the §21 row, and
   the site's ownership pages (`tour/safety.mdx` and wherever a result is shown with no
   `in`).
6. Tests: the `typed`/`typeerrors` pair, `tests/flow/` for every refusal above, and the
   `Edit` program and `hero_of` in `tests/run/`. Also the cases the reporting session met
   again at `8de133b0` (2026-12-07), each refused today: `fn xs_of(b: &mut Bag) -> &mut
   List<i32> in b.xs`, then `r.push(1)` and `r.len()` (the kill comes out as `b.xs`); a view
   struct's accessor `-> &mut List<i32> in self@list`; and `Editor.begin() -> Edit in
   (self@ws, self@history)`, a guard over two of `self`'s parts, whose kill comes out as
   `ed@ws`. That last one is the program the report wants: an undo guard that only `Editor`
   hands out.

## Built (2026-12-07)

Rule 1 and `@*`, as below; steps 3 and 4 of the order above are T-0463 and T-0464.

- **At a call** (`invoke`), a result `in` a place is exact there, its `payload` that place,
  when the place's type is the result's (`in w.hero` for an `&mut Actor`), or the path ends
  in a tie (`in self@text`, `in self@[T]`), which is the memory its type declares whatever
  the type of the field it names. A result of another type than its place (`in w` for an
  `&mut Actor`) is anywhere under the place, as before: a caller cannot tell where. So is
  one with no `in` (T-0463 makes that an error) and one `in …@*`.
- **In the body** (the return check), each view held to an exact place must fit it on its
  own: under the place's own bytes, with no pointer between, and its payload no narrower
  than the place. A view anywhere under a place fits only when that place owns nothing and
  points nowhere, so anywhere in it is its own bytes; a place reached through a view (`tie
  @text = m_text` with `m_text: &str`, a parameter `s: &str`) is what the view points at.
  A payload is spelt as the ties name it, as the origin's place is, so one type's part of a
  `TypeMap` compares with `self@[T]`. An element read through a call is two views, one at
  the element and one tied to the array it is in; the first fits the array's own bytes when
  the second does, since the element is inline there, but a part of the element, its text,
  does not.
- **`@*`** parses as a tie named `*`, is allowed only at the end of a result's `in`
  (`DZ0914` elsewhere), and an implementation's result fits a trait's `in self@*` wherever
  under `self` it is (`results_within`).
- **The migration.** `std`: the trait methods with no body say `in self@*` (`Elements`,
  `StrKeys`, `Slice`, `SliceMut`, `Text`'s cuts), the allocators `in (self@*, p@*)`, and
  the iterators over a container are tied to its elements (`tie @items = m_map@items`, not
  `= m_map`). The examples and test programs: `in s` returning a string's text is `in
  s@text`, `in self.members` returning an element is `in self.members@items`, and a tie
  over a list of strings names their text too (`m_lines[*]@text`).
- **`tests/errors/fn_value_kills_own_part.dz`** held `xs`, a `&mut List<i32>`, across a call
  growing that list, and expected `DZ0413`. That is now legal, the point of this task, so the
  program holds an element of it instead.

Tests: `tests/flow/result_in_own_bytes.dz` and `result_beyond_its_in.dz`,
`tests/errors/anywhere_in_a_kills.dz`, `tests/run/own_bytes`, and the `typed`/`typeerrors`
pair (`xs_of`, `Shelved`; `Bookcase`).

## Where the code is

| What | Where |
|---|---|
| A broad view and what ends it | `crates/dz_flow/src/ties/body.rs`, `Origin::broad`, `Origin::ended_by`, `Origin::anywhere` |
| A kill made through a broad view | `crates/dz_flow/src/ties/body.rs`, T-0324's widening |
| A call's result tied to its input | `crates/dz_flow/src/ties/body.rs`, where `broad: true` is set for a result with no `in` |
| Clauses parsed after a signature | `crates/dz_parse/src/` (where `kills` and `in` are parsed) |
| The offered clause | `crates/dz_flow/src/ties/report.rs`, `narrower_in` |
| The rule | spec §6.7, "With no `in`, a result is in its one view input"; D-0093 point 3 |
| Repro | the three programs at the top, `dz check` |
| A result exact at a call, or anywhere | `crates/dz_flow/src/ties/body.rs`, `invoke` (`itself`, `tie`, `payload`) |
| A body held to its `in` | `crates/dz_flow/src/ties/body.rs`, the return check (`fits`, `own`), `expected_exact`, `expected_plain` |
| A tie path's type | `crates/dz_flow/src/ties.rs`, `path_ty` |
| `@*` | `crates/dz_parse/src/item.rs` (`parse_tie_path`), `crates/dz_check/src/ties.rs` (`Step::Anywhere`, `ends_anywhere`, `DZ0914`), `crates/dz_hir/src/ty.rs` (`results_within`) |
