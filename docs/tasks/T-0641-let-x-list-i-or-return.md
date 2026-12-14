---
id: T-0641
title: "`let x = list[i] or return` copies a value out of a list of optionals, and both drop it"
milestone: none
status: done
kind: bug
area: flow
---

Found growing the roguelike (T-0138, 2026-12-14): `tests/run/roguelike_sim` crashed in
`regions_run_without_their_stack`'s mode, `DZ_REGIONS=0`, from T-0138's powers commit
(`ff5991aa`) on, a double free in `read_powers`. Safe code that frees twice is the
compiler's, and the worst kind: with regions, as every other test runs, each drop is a
no-op in its region and nothing shows.

```dz
struct Formula {
    pub text: String
}

fn main() {
    let mut found = List<Formula?>()
    for _ in 0..2 {
        found.push(none)
    }
    for i in 0..2 {
        let f = Formula{ text: format!("a formula long enough for the heap, {}", i) }
        found[i] = f
    }
    let f = found[1] or return
    println!("{}", f.text)
}
```

`DZ_REGIONS=0 dz build`, then the program: `Segmentation fault`. The C copies the value
out of the list and drops it twice, once as `f` and once with the list:

```c
if ((*t_17).has) {
    f_1 = (*t_17).value;
} else { … }
…
dz_drop__voidout_Formula(&f_1);
dz_drop__std_List_1_opt_voidout_Formula(&found);
```

`found[1]` is a place the function does not own, so `or` on it either binds a reference,
as it does for a handle (`Box`, `Rc`: T-0561), or is a move out of a borrowed place,
DZ0402. It may do neither: it copies a value that is not plain data. Which of the two the
language means is §10's and §6's to say; today the checker and `dz_flow` accept it and
the backend copies.

The game binds the element by reference, `if let &f = found[i]`, in `read_powers`
(`examples/roguelike/game/src/powers.dz`), with a comment naming this task.

**Fixed (2026-12-14).** §9.4 already said it: `or` reads a `&T?` as the optional only when
`T` can be copied (D-0035), and D-0106 made a copy through a reference plain data's alone. The
checker asked `copyable`, which a `Formula` is, since a `String` has a `copy` of its own, so
`found[i] or return` was let through and the C copied its bytes. It asks `plain` now, as a
plain read of an element does (`read_element`): `DZ0402`, with `if let &v = …` as the help. A
field through a reference, `shelf.kept or return`, was already `dz_flow`'s DZ0402. The game's
`read_powers` keeps `if let &f = found[…]`, which is the form the rule asks for.
`tests/errors/or_moves_out_of_element.dz` holds it, with `nums[0] or 0` on plain data beside.

## Where the code is

| What | Where |
|---|---|
| What `or` on an indexed optional place yields, its type and whether it moves | `or` in `crates/dz_check/src/` (the `Or` expression), and moves out of places in `crates/dz_flow/src/` (DZ0402) |
| The rule, a `&T?` read by `or` only when `T` is plain | `or_on` in `crates/dz_check/src/check.rs` |
| The copy it made: `f = (*t).value` | `or_expr` in `crates/dz_c/src/lower.rs` |
| A mode that shows it: every allocation on the heap | `DZ_REGIONS=0`, `regions_run_without_their_stack` in `crates/dz/tests/run.rs` |
