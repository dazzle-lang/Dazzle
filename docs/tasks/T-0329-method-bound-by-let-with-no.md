---
id: T-0329
title: A method bound by let with no type, then called, is DZ0436 when it has a kills clause
milestone: M20
status: open
kind: bug
area: ownership
---

Met 2026-11-30 while writing a test for D-0142. **Ready to build: the cause is found, the fix
and its tests are below, and nothing here is the user's to decide.** Valid code is refused:

```dz
pub struct Shelf {
    pub names: List<i32>

    pub fn add(&mut self) kills self.names@items {
        names.push(1)
    }
}

fn main() {
    let mut s = Shelf{}
    let f = Shelf::add
    f(&mut s)          // DZ0436: a callee's tie path does not resolve
}
```

With the type written, `let f: fn(s: &mut Shelf) kills s.names@items = Shelf::add`, the call
is fine, which is how `tests/run/method_values` writes every one of its values. A method
with no clause is fine either way.

## The cause (read from the code, 2026-11-30)

1. `method_value` in `crates/dz_check/src/check.rs` gives `Shelf::add` a function type whose
   first parameter is the receiver, **named `self`**, with `takes_self` cleared, and keeps
   the method's clauses as they are written: `FnKills::Known { names: ["self"], paths:
   [self.names@items], … }`.
2. A call through the value reads that type as a signature (`signature_at` in
   `crates/dz_flow/src/ties/body.rs`, through `dz_check::ties::fn_type_sig`), with no
   `self_ty`.
3. `resolve` in `crates/dz_check/src/ties.rs` treats a path whose root is spelt `self` as
   the receiver whatever the signature is, and needs `takes_self` and `self_ty` for it. A
   function type has neither, so the path is "`…` has no `self`", `invoke` gives up with "a
   callee's tie path does not resolve", and safe code that cannot be followed is `DZ0436`.

With the type written the paths start at the type's own parameter name, `s`, so nothing
goes wrong. So the bug is only in a value whose type is the method's own.

## The fix

In `resolve`, where the root is spelt `self`: when the signature takes no receiver
(`takes_self` is `None`) and has a parameter named `self`, resolve the path at that
parameter, `Root::Param(i)`, as any other parameter's. Only `method_value` makes such a
signature: `self` is not a name a program can give a parameter. Check the same spelling
where a clause other than `kills` is read from a function type, since all of them are kept
on the value: `sends` (`sends_to_self` and `Staying` in `body.rs` compare
`root.name == "self"`), an `in` on the result, `in …@home`, and `lends`.

Not the other way, renaming the receiver where the type is made: its name shows in
messages (`DZ0568`, "this function kills `self`"), where `self` is what a reader expects.

## Tests to add

| What | Where |
|---|---|
| `let add = Shelf::add` with no type, called, for a method with `kills`, one with `kills` and `sends`, and one whose result says `in self@items`: runs and prints what the typed spelling does | `tests/run/method_values`, new lines beside lines 54 to 73, and its `expected.txt` |
| The clause is honoured, not dropped: a reference into `shelf.names` kept across a call through the untyped value is `DZ0413` | a new `tests/flow/method_value_kills.dz` |
| The same value in `typed/` with zero diagnostics | `tests/workspace/typed/src/`, beside the method-value cases already there |
| D-0142's test can then store its function with no type: `let f = World::stored` | `a_clause_of_four_paths_is_written_as_its_parameter`, `crates/dz/tests/fix.rs` |

**Done when** the program at the top checks with no diagnostic and runs, the tests above
pass, and `cargo test --workspace --no-fail-fast` is green. No spec change: §8.1 already
says a method value keeps its clauses, so this goes in `docs/log/`, not §21.

## Where the code is

| Piece | Where |
|---|---|
| The type a method value is given: the receiver inserted as a parameter named `self`, then `FnKills::Known { names, paths, … }` | `method_value`, `crates/dz_check/src/check.rs` |
| A path's root resolved: the `path.root.name == "self"` arm | `resolve`, `crates/dz_check/src/ties.rs` |
| A function type read as a signature | `fn_type_sig`, `crates/dz_check/src/ties.rs`; `signature_at`, `crates/dz_flow/src/ties/body.rs` |
| Where the call gives up | "a callee's tie path does not resolve", `invoke` in `crates/dz_flow/src/ties/body.rs` |
| What passes today, every value with its type written | `tests/run/method_values` |
