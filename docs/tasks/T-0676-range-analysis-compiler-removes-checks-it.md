---
id: T-0676
title: Range analysis: the compiler removes the checks it proves and reports the failures that are certain
milestone: none
status: open
kind: feature
area: checker
---

**Not before 0.5** (the user, 2026-12-15). Written from a design conversation that day, so a
later session can start without asking it again. It is an umbrella: each stage below becomes a
task of its own when it is started, and this one closes when the last does.

**What it is.** An analysis in `dz` itself that follows what is known about every value along
every path: the range of a number, the length of a container, which keys a map holds, which
state a value is in, which locks a thread holds. With it, each run-time check has one of three
outcomes:

| What the compiler knows | What happens |
|---|---|
| it always passes | the check is left out of the generated C |
| it always fails, from facts local to the code (below) | an error at that line |
| it cannot tell | the check stays, as today |

```dz
fn set(arr: &mut []i32, len: usize) {   // arr.len() == len
    if len < 10 {
        arr[10] = 3                     // error: here arr.len() is at most 9, so index 10 is
    }                                   // never in range
}

for i in 0..xs.len() {
    total += xs[i]                      // proved: no check in the C
}
```

**The rule that makes it safe to be incomplete: safety never depends on it.** Indexing is
checked in every build (§5.3, D-0037) and division by zero panics (§5.1); those checks stay
the guarantee. The analysis only removes checks it has proved and reports failures it has
proved. A weaker analysis costs a check, never soundness, so it can be simple, fast enough for
the editor, and grow one fact at a time. (This is the difference from contracts the compiler
must prove, which were weighed and set aside in the same conversation: a failed proof there
refuses the program, and pointer structures such as linked lists and hash maps need
separation logic to prove anything.)

**How far a fact reaches decides what it may do** (proposed in the conversation; see the open
questions):

| The fact comes from | It may |
|---|---|
| the function, its callees' summaries, the private fields of a type | remove checks, **give errors** |
| the whole program, an executable built whole | remove checks and code, **give warnings** |

Errors from whole-program facts are ruled out because a library compiled alone does not know
its users, an edit in one file would make another stop compiling, and code is written out of
order (a system before the code that spawns what it moves).

**Why it matters.**

- **Speed promised rather than hoped for.** Today `dz` leaves check removal to the C compiler
  (§5.3: "the optimiser proves it redundant"). TCC optimises nothing, so a TCC build pays
  every check; MSVC and GCC differ from clang. A check `dz` proves is gone on every compiler.
- **Bugs found at compile time that other languages find in production.** The scenarios below
  are the target, each a test case.
- **Facts across a type's methods.** Fields are private and encapsulation is enforced, so the
  compiler sees every line that writes them and can check that every method keeps a fact
  such as `m_len <= capacity`. That is what would make a container over a buffer of always
  valid slots cost one index check rather than two (an idea from the same conversation for
  taking `unsafe` out of `std`'s containers other than `List`; not filed).

**The scenarios** (E error, W warning, O optimisation). Spellings are what a program would
write; the messages are drafts.

1. **Panics certain or impossible**
   - Off by one through arithmetic, E: `for y in 0..=HEIGHT { tiles[y * WIDTH + x] }`, "on the
     last pass y == HEIGHT, so the index is one past the end". With `0..HEIGHT`, O.
   - A reachable `or unreachable`, E, across a call: `reset(&mut enemies)` whose summary says
     it empties the list, then `enemies.first() or unreachable`.
   - Popping more than is pushed, E: a loop that checks `!stack.is_empty()` and pops twice.
   - Division by zero on a named path, W: `total / enemies.len()` after `wave_cleared()`.
2. **Arithmetic that is defined but wrong** (overflow wraps, §5.1)
   - A counter too small, W: `alive: u8` counted over a list that can hold 60,000.
   - Unsigned subtraction that wraps and what it leads to, E when certain: `wanted.len() -
     have.len()` passed to `List<Item>(gap)`, which then asks for 2^64 elements.
   - A narrowing `as` that always truncates, E.
3. **Containers, maps, keys**
   - A stale `SlotMap` key, E, across a call: `despawn(&mut world, target)`, then
     `world.units.get(target)`.
   - A constant key never inserted, E: a table holding `"walk"` and `"sprint"` asked for `"run"`
     with `or unreachable`.
   - A loop that never runs, W.
4. **Locks, channels, threads** (§22)
   - Locking a mutex the thread holds, E, across a call: a `Mutex` is not reentrant (§22.10),
     so `on_kill` holding `SCORE` and calling `add_score`, which locks it, waits forever.
   - Two locks in opposite orders on two threads, W, whole program, from each function's
     summary of the locks it takes and in what order.
   - A receive loop that never ends, E: `rx.recv() or break` while a `Sender` is still alive in
     the same function (§22.14 gives `none` only once every sender is dropped).
5. **States**
   - An enum variant nothing sets, W, whole program: `State::Paused`.
   - Use in the wrong state (typestate worked out from calls), E: a `File` written after
     `close()`.
   - A `Once` read before the only code that sets it has run, E.
6. **Games and ECS**, whole program, so W and O
   - A query that never matches: nothing calls `world.add<Velocity>`, which `dz_mono`'s list of
     instances answers; an ECS that adds components by a run-time id or from a file hides it.
   - A component added and never read: W, and an executable build need not store it.
   - An event sent and never received.
   - Systems in an order where one reads what another writes later, when the schedule is a
     constant the compiler can see.
7. **Memory and real time** (counts, not clocks; fits `#[no_heap]`, D-0144)
   - Growth that never stops, W: a list in `main`'s region pushed every pass of the game loop
     with nothing in the loop removing from it.
   - An upper bound on what a pass allocates, shown in the editor, where sizes are known.
   - A container built each pass with the same size, reused, O.
8. **Floats**: NaN from normalising a vector that can be zero, `acos` of a dot product rounding
   past 1.0, W. Ranges work for floats, but rounding makes them weak.
9. **Dead code and constants**: a branch never taken (`cfg.difficulty` only ever set to 1..3),
   W, and local when `cfg`'s fields are private; a function never called, W; an argument the
   same at every call, O, by specialising.

**What the checks cost, measured (2026-12-29).** The C of LangArena's 49 tasks was built as it is and with every index check of a slice, an array, a `List` and a `Deque` taken out, by clang at `--release`, on Windows. That is more than
any analysis could take out. On average 7% (the geometric mean of the 49), half of them under 3%, and 12 over 10%:

| Task | with, seconds | without | |
|---|---|---|---|
| Sort::Merge | 1.601 | 0.978 | 1.64x |
| Compress::HuffDecode | 0.806 | 0.508 | 1.59x |
| Base64::Encode | 1.822 | 1.259 | 1.45x |
| Brainfuck::Array | 1.287 | 0.981 | 1.31x |
| Base64::Decode | 2.210 | 1.697 | 1.30x |
| Maze::Generator | 0.603 | 0.501 | 1.21x |
| Etc::GameOfLife | 2.139 | 1.867 | 1.15x |

Most of what is at the top is what ranges do not prove: an index read out of a table, a tape's position, a cursor that moves by what was read. So with clang stage 1 is worth its errors more than its speed, and a program that
needs the last of it in one loop has `unsafe`. Not measured: the bench suite, and TCC and MSVC, where the C compiler removes fewer and the gain would be greater.

**Why it is not built.** Nothing in the compiler tracks values across paths beyond constants:
a divisor that is a constant zero is `DZ0580`, and that is all. `dz_flow` tracks moves, drops
and ties (§6), not numbers.

**What it would take**, in stages, each useful alone and each its own task when started:

| Stage | The fact | Covers |
|---|---|---|
| 1 | ranges of integers along paths, and a summary per function of what it needs, guarantees and when it panics | scenarios 1 to 3, the core |
| 2 | lengths and counts, and facts about private fields kept by every method | 1 and 7 |
| 3 | sets of values: keys, variants set, components added (`dz_mono`'s instances) | 3, 5, 6, 9 |
| 4 | order of events: locks held, typestate, `Once`, senders alive | 4 and 5, the hardest |

- **Where the code would be** (a proposal; none of it exists): a pass over the typed tree
  after `dz_flow`, one function at a time, its summaries cached per function so the language
  server reruns only what changed (invariant 3); `dz_c` emitting an unchecked access where the
  pass proved the check; diagnostics in a new range of `crates/dz_diag/src/codes.rs`.
- **Every message points at user code** (invariant 5): a fact that came through a callee
  names the call and the line in the callee that makes it true.
- **Prior art**: Go's `prove` pass (bounds checks removed with no syntax, and a flag that
  lists the ones kept), SPARK and GNATprove for Ada, the range-check elimination in Java's JIT.

**Open, for the user, before stage 1:**

1. **A certain failure from local facts: an error or a warning?** Proposed: an error. An error
   is a language change (what a valid program is), so it gets a decision file and a §21 row
   when it lands; a warning is compiler work only.
2. **A later release may stop compiling code that compiles now**, since a smarter analysis
   finds more certain failures. Accepted before 1.0, as for `#[no_heap]` (D-0144 point 2)?
3. **Show the checks that stayed?** In the editor and a `dz` command, with why each stayed
   ("index from a hash: unknown"), as `dz placements` shows placement (§14.6).
