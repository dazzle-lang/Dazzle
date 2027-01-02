---
id: T-1657
title: Writing an optional of plain data in a private field asks for a tie and a kills clause
milestone: none
status: open
kind: feature
area: flow
filed: 2027-01-02
---

Found by the network package, whose socket keeps its time limit so:

```dz
pub struct Socket {
    m_limit: Duration? = none

    pub fn set_limit(&mut self, limit: Duration?) {
        m_limit = limit
    }
}
```

```
error[DZ0415]: `set_limit` kills `self.m_limit`, and its `kills` clause does not say so
```

`kills self` is enough, and no tie is needed for it. But a struct that keeps the socket in a private field of its own has to say `kills self` too, and so has all that is called on that one.

**The rule is there for a reason.** A method may lend what the optional holds, and `none` ends it (spec §6.7, "What kills what"). Without the clause, this caller is not told that `k` has ended:

```dz
pub enum Kind { Low = 3, High }

pub struct Socket {
    m_kind: Kind? = none

    pub fn kind(&self) -> (&Kind)? in self {
        if let &k = m_kind {
            return k
        }
        return none
    }

    pub fn clear(&mut self) kills self {
        m_kind = none
    }
}
```

**What could change is the user's to decide:**

1. **Nothing**, and the help says `kills self` first, which is shorter than the tie it says today.
2. **Writing an optional of plain data ends nothing**, where every pattern of bits is a value of what it holds: numbers, and structs and arrays of them, such as `Duration`. A reference into it then reads the old value or zeros, never
   memory of another, which is what `p.x = 1` already does to a reference. Not for a `bool`, an enum, a reference or a `^T`, whose bytes may be no value. It is a change to §6.7 and to what `docs/soundness-ties.md` §2 says of a payload, and a
   reference into `o` that reads a value after `o = none` is odd even where it is safe.
3. **A type that lends no view into a private field says so by its signatures**, so a write of that field needs no clause outside of it. No rule reads a whole type today, and adding a method that lends one would then change what the others must say.

| What | Where |
|---|---|
| the help | `report.rs`, "goes through a field", `crates/dz_flow/src/ties/` |
| what a write ends | spec §6.7, "What kills what"; `docs/soundness-ties.md` §2 |
