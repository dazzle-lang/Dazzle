---
id: T-0238
title: An override may kill more than its base's clause promises, so a call through the base frees what a caller holds
milestone: M15
status: done
kind: bug
area: ownership
---

**Done in r203, 2026-12-05.** An override's clauses are held to the method it overrides as
an implementation's are to its trait's, refused at the `override` with `DZ0909` (new;
DZ0573's words are a trait's). All four clauses a call through the base reads were holes,
each shown at run time by a probe that r202 built: `kills` and the result's `in`
(heap-use-after-free under AddressSanitizer), `sends` and the result's `in x@home` (a region
freed under what it held: a segfault, a stack-use-after-return under ASan, and correct output
with `DZ_REGIONS=0`). `lends` and `#[main_thread]` were already held to the base. An
override that promises less is accepted. Paths are compared as written, as for traits, so a
base's tie and an override's spelling of its fields do not match (the safe side). The ECS
case is gone: `AnyStorage` went with T-0246. `docs/log/r81-ties.md` has the rest.

**What is wrong (found 2026-12-05).** A call through a base reference trusts the base
method's `kills` clause, but an `override` is not held to it: an override may kill what the
base's clause leaves out. So safe code reads freed memory. This builds and, under
AddressSanitizer, is a heap-use-after-free at `println!`:

```dz
struct Base {
    pub m_a: List<i32>
    pub m_b: List<i32>

    pub virtual fn grow(&mut self) kills self.m_a@items {
    }
}

struct Derived : Base {
    pub override fn grow(&mut self) kills self.m_b@items {   // accepted: more than Base's
        for i in 0..1000 {
            m_b.push(i)
        }
    }
}

fn poke(b: &mut Base) kills b.m_a@items {
    let r = &b.m_b[0]
    b.grow()                       // Base's clause says m_b survives; Derived's frees it
    println!("{}", r)
}

fn main() {
    let mut d: Derived
    d.m_b.push(5)
    poke(&mut d)
}
```

The trait method's equivalent is refused: an implementation may kill no more than its
trait's method promises (`DZ0573`, §6.7). An override should be held to its base's clause
the same way, refused at the `override` with a code of its own or `DZ0573`'s.

**What it would take.** Where an override's signature is matched against the base's
(`check_overrides` in `crates/dz_check/src/check.rs`), also check that every path the
override's clause names is within the base's clause, with `self` read as the same value,
as an implementation's clause is checked against its trait's. A `tests/errors` case (the
program above, refused) and a `tests/flow` case that a narrower override is accepted. A
program that compiled may now be refused, but only one that was unsound, so it is a fix:
`docs/log/`, and a §21 row only if the user wants the rule spelled in §6.7.

**History.** Found first on 2026-11-17 writing `ecs`'s library (T-0172), from the other
side: a base whose own body killed nothing could not promise `kills self` for its overrides
(`DZ0416`, "`remove` never kills `self`"), so `AnyStorage::remove` had to be abstract. r174
(D-0135, 2026-11-30) answered that half: a clause is the most a function may kill, so
`pub virtual fn remove(&mut self, e: Entity) kills self {}` is accepted now (checked
2026-12-05). The task asked then "whether an override that kills more than its base
promises is refused"; it was not checked until 2026-12-05, and it is not.

| What | Where |
|---|---|
| An override's signature against the base's | `check_overrides`, `check_override_signature` in `crates/dz_check/src/check.rs` (`BAD_OVERRIDE`) |
| An override's clauses against the base's | `clauses_within_base` in `crates/dz_check/src/check.rs` (`OVERRIDE_CLAUSE_WIDER`, DZ0909) |
| An implementation's clauses against its trait's, the rule shared | `clauses_within_trait`, `clauses_within`, `Ceiling` in `crates/dz_check/src/check.rs` (`IMPL_CLAUSE_WIDER`, DZ0573) |
| Paths compared by parameter position | `FnKills::kills_within`, `results_within`, `sends_within`, `homes_within` in `crates/dz_hir/src/ty.rs` |
| An override's `lends` against the base's (already held) | `lends_within_ceiling` in `crates/dz_check/src/check.rs` (DZ0429) |
| Tests | `tests/errors/override_*.dz`, `tests/flow/override_narrower_than_base.dz`, `Pantry` in `tests/workspace/typed`, `WidePantry` in `typeerrors`, `DZ0909` in `crates/dz_diag/explain/check.md` |
| The ECS case that started it (gone since T-0246) | `tests/bench_programs/ecs/libs/ecs/src/storage.dz` had `AnyStorage::remove` |
