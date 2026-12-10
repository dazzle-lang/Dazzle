---
id: D-0129
title: A function type says lends, so a lending function can be a value
status: decided
---

**Decided, 2026-11-29, r169: spec §22.12 and §6.7.** The user's call. It answers what
[D-0119](D-0119-lends-p-function-says-it-gives.md) left open.

**The question.** A function that `lends` a parameter could not be a function value, since a
function type had no `lends`. Building M19's proof showed what that costs: an ECS keeps its
systems as values, so no registered system could split its loop with `parallel for`
([T-0294](../tasks/T-0294-system-that-splits-its-loop-cannot.md)).

**Decided.** A function type writes `lends`, beside `kills` and `sends`:
`fn(w: &mut World) kills w lends w`, more than one name parenthesised. A function fits a type
that lends at least what it does, parameter by position, so one that lends nothing fits any;
one that lends more is refused (DZ0428). A call through a value reads the type's clause as a
call by name reads the function's: what is given there goes to the heap, the other arguments
are kept apart from it (DZ0434), and the caller's own clause says so (DZ0425). A pointer to
a C function lends nothing, and only what lends nothing fits it. As with `kills`, the clause
is not part of the C++ type.

**Why not keep calling it by name.** That needs no language change, but then no library could
schedule a parallel system from a list, which is where the threads design was heading
(D-0096, "registered systems, scheduled automatically"). Trait methods and overrides already
declare `lends` and are called indirectly; function values were the one exception.

**What it costs.** A list of systems typed with `lends w` makes whoever runs it say `lends`,
and puts the world on the heap even when no system in it runs in parallel.

**Found on the way, and fixed with it (T-0300).** A function type's clauses are left out of
type equality, and the checker relied on that equality where it must not: through a generic
argument, a `&mut`, the join of two branches or elements, and a trait method's or override's
signature, a function's `kills` or `#[main_thread]` was dropped. That was a use after free,
and a data race, in safe code. §6.7 now says where the clauses must agree.

**Refined by D-0161 (r252, 2026-12-10), the user's call:** where this says what is given there "goes to the heap", what is lent now goes to the shared region of the scope it would be in, which any thread may grow; the heap only where it would not be in a region at all. What the clause means, what it keeps apart and what it is checked against are unchanged.
