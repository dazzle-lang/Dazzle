# What a real game finds in Dazzle, from 2026-12-24

A large game is being written in Dazzle from its first line: a simulation that must play the same from the same seed, an OpenGL picture, tools, and a new SDL 3 binding beside it. Whoever works on it writes down everything in Dazzle that is wrong or in the way. This file holds all of it, in one place.

**The first 27 entries are triaged** (T-0995, 2026-12-24): the table's last column has each one's task or decision, or says who it waits for. Where it waits for the user, the entry ends with the ways there are and one that is suggested; nothing there is settled. It grows while the game is written; new entries go at the end of the table with the next number, and open a new round.

**The short version**, at `04a41ce` (compiler 0.5.0, spec r358): the first day of the game found no safe code that reads the wrong memory. It found

- a call that goes to the wrong function, with a warning but no error ([GAME-15](#game-15));
- one program that `dz check` accepts and the C compiler refuses ([GAME-01](#game-01));
- plain arithmetic that gives another result with another C compiler, which a program that replays from a seed can't live with ([GAME-02](#game-02));
- the rest are things missing, and errors that send you the wrong way.

None of them stops the game: each has a way round, named in its entry.

**Second round, the same day**, at `f644b4c6` (spec r367). Every entry from GAME-01 on whose program stands alone was run again: GAME-15 is fixed, the others are as they were. New since then are GAME-28 to GAME-43, most of them from the SDL 3 binding. The worst are [GAME-28](#game-28), where safe code can race, [GAME-29](#game-29), a leak, and [GAME-30](#game-30). Two more were found at `04a41ce` and were already gone at `f644b4c6`, so they have no entry: a temporary made in one branch of an `if` value was dropped though the other branch ran (T-0986), and unsigned C constants from 2^31 on came in with another value (T-0949).

**Third round, 24 December**, still at `f644b4c6`: GAME-44 to GAME-49, all met when one program was built for the desktop and for a browser. The worst is [GAME-44](#game-44).

**Fourth round, the same day**: GAME-50 to GAME-55, from the second part of the SDL 3 binding. [GAME-51](#game-51) also concerns the `sdl2` binding as it is.

## How to use this file

Every entry stands alone. Unless it says otherwise, make a project with `std = { open = true }` and put the program in `src/main.dz`.

**Severity**, as in [the audit of 2026-12-22](audit-2026-12-22.md): *critical*: safe code silently gets wrong values. *High*: ordinary code fails in the C compiler, or results differ where they should not. *Medium*: something a game needs is missing, or an error misleads. *Low*: small. These are the reporter's; triage may change them.

**How sure.** *Ran*: the program in the entry was run on `04a41ce`, on Linux, and gave what the entry says. *Checked*: `dz check` was run on it, and the program was not. *Met*: it happened in the game's code and was not cut down to a program of its own.

## All entries

| Entry | Severity | What | Kind | How sure | Answer |
|---|---|---|---|---|---|
| [GAME-01](#game-01) | high | `fn main() !-> void` passes `dz check` and fails in the C compiler | bug | Ran | T-1000, D-0210 |
| [GAME-02](#game-02) | high | `a * b + c` gives other bits under clang than under gcc where the processor can fuse them | bug or design | Ran | T-1080, D-0225 |
| [GAME-03](#game-03) | medium | `f() or return as i32` gives three errors, and one advises what is already written | error message | Ran | T-1002 |
| [GAME-04](#game-04) | medium | A new plain value for a private `T?` field needs a `tie` and a `kills` clause in every caller | design | Ran | For the user |
| [GAME-05](#game-05) | medium | A struct with a `Box` of plain data cannot be cloned, and the help cannot be followed simply | design, error message | Ran | decided, T-1127, D-0232 |
| [GAME-06](#game-06) | medium | No way to say that a function never returns, `Process::exit` included | design | Ran | Not for now (the user) |
| [GAME-07](#game-07) | medium | No `#if` around the cases of a `switch` | design | Ran | T-1035 |
| [GAME-08](#game-08) | medium | What `{}` writes for NaN and the infinities, `parse_f32` does not read | missing | Ran | T-1007 |
| [GAME-09](#game-09) | medium | `dz test` does not show what a failing test printed | missing | Ran | T-1008 |
| [GAME-10](#game-10) | medium | Compilers of different commits all call themselves `0.5.0` | missing | Ran | T-1009 |
| [GAME-11](#game-11) | low | No `mut` in the names of a tuple, and a second error that is not one | missing, error message | Ran | T-1003; decided, T-1123, D-0229 |
| [GAME-12](#game-12) | low | `a or b` where both are `T?` is refused | design | Ran | T-1033 |
| [GAME-13](#game-13) | low | C's constants become `i32` in an array loop, where the same constant passes as `u32` | design | Ran | For the user |
| [GAME-14](#game-14) | low | A struct's first `List` changes the signatures of other modules | note | Ran, in part | Answered: `dz fix` |
| [GAME-15](#game-15) | **critical** | Calling a parameter or local that holds a function calls the module's function of the same name | bug | Ran | T-0996 |
| [GAME-16](#game-16) | medium | `f(&g() or return)`: the second of two errors sends you the wrong way | error message | Ran | T-1002 |
| [GAME-17](#game-17) | medium | `dz run file.dz` reads the program as a manifest | missing, error message | Ran | T-1005; decided, T-1129, D-0234 |
| [GAME-18](#game-18) | low | `==` for a struct of plain fields is written by hand, and a new field is forgotten silently | design | Ran | Waits for `#for` (T-0029) |
| [GAME-19](#game-19) | low | `Enum::from_value` wants an `i64` from an enum over `u8` | design | Ran | decided, T-1126, D-0231 |
| [GAME-20](#game-20) | low | `format!` cannot align left, nor give a width together with decimals | missing | Ran | T-1011, D-0212 |
| [GAME-21](#game-21) | medium | Manifests in one folder overwrite each other's `dazzle.lock`, and a pin is lost | bug or design | Ran | T-1001, D-0211 |
| [GAME-22](#game-22) | medium | A C function pointer cannot be given another type | missing | Ran | T-1006 |
| [GAME-23](#game-23) | low | One `}` too many in a method, and a second error at the end of the struct | error message | Ran | T-1003 |
| [GAME-24](#game-24) | low | `(T?)` is a tuple of one, and the errors speak of something else | error message | Ran | T-1004 |
| [GAME-25](#game-25) | low | `File::write(&path, …)`: the help does not name `write_text` | error message | Ran | T-1006 |
| [GAME-26](#game-26) | low | A helper method needs `pub` for the type beside it, a helper function does not | design | Ran | For the user |
| [GAME-27](#game-27) | low | No way from an `f32` to its bits and back without `unsafe` | missing | Ran | T-1010 |
| [GAME-28](#game-28) | **critical** | A bound on a struct's type parameter is not checked: safe code moves an `Rc` to another thread | bug | Ran | T-1085 |
| [GAME-29](#game-29) | high | `if let &mut h = rc.clone()` as the last statement of a fallible function leaks | bug | Ran | T-1090 |
| [GAME-30](#game-30) | high | A function pointer that came from C is called in safe code, whatever it takes | bug or design | Checked | decided, T-1130, D-0235 |
| [GAME-31](#game-31) | medium | An endless `loop` in a `!-> void` function gives a C warning | bug | Ran | T-1093 |
| [GAME-32](#game-32) | medium | A C handle can never be `Send`, even with `thread_safe = true` | missing | Ran | decided, T-1131, D-0236 |
| [GAME-33](#game-33) | medium | A function that takes a `T?` is refused where one that takes a `T` is wanted | design | Ran | decided, T-1120, D-0227 |
| [GAME-34](#game-34) | medium | `println!` into a pipe is held back until the program ends | design | Ran | decided, T-1128, D-0233 |
| [GAME-35](#game-35) | medium | No name for ending a value early, and the help for `drop(x)` says `Drop` | missing, error message | Ran | T-1099; decided, T-1121 |
| [GAME-36](#game-36) | medium | What a careful binding cannot say in its signatures | missing | Met | For the user |
| [GAME-37](#game-37) | low | A C union's member is read only in `unsafe`, though its `type` was tested | missing | Ran | decided, T-1132, D-0237 |
| [GAME-38](#game-38) | low | A `^cstr` casts to no other pointer, not even in `unsafe` | missing | Ran | decided, T-1133, D-0238 |
| [GAME-39](#game-39) | low | The size of a C type: neither error names `sizeof` | error message | Ran | T-1100 |
| [GAME-40](#game-40) | low | No `==` and no copy for a C struct's array member, and no `i32::MAX` | missing | Ran | decided, T-1125, D-0230 |
| [GAME-41](#game-41) | low | A struct literal in an `if` condition | error message | Ran | T-1101 |
| [GAME-42](#game-42) | low | A name defined twice: the type errors come first | error message | Ran | T-1102 |
| [GAME-43](#game-43) | low | `#[test, main_thread]` | error message | Ran | T-1103 |
| [GAME-44](#game-44) | medium | A recipe's folders for one target must exist while another is built | bug | Ran | T-1095 |
| [GAME-45](#game-45) | medium | A recipe's part for one target cannot say `same_thread` | missing | Ran | T-1098 |
| [GAME-46](#game-46) | medium | A C typedef of a number has no name, and its width differs on the web | missing | Ran | decided, T-1134, D-0239 |
| [GAME-47](#game-47) | low | A web release is linked without `-O` | missing | Ran | T-1097 |
| [GAME-48](#game-48) | low | A page with some memory prints "unsupported syscall: __syscall_madvise" | bug | Ran | T-1096 |
| [GAME-49](#game-49) | low | Three small things of a program that is built for the desktop and the web | missing, error message | Met | T-1104 |
| [GAME-50](#game-50) | high | `or { e -> ...; return }` never drops `e`: a leak | bug | Ran | T-1094 |
| [GAME-51](#game-51) | high | A guard's slice in a `pub` field can be kept after the guard's `drop`, without a word | design | Ran | decided, T-1119, D-0226 |
| [GAME-52](#game-52) | medium | `construct` through a `&mut` pointer passes `check` and fails in the C compiler | bug | Ran | T-1110 |
| [GAME-53](#game-53) | low | `return []` as an empty slice | missing | Ran | decided, T-1122, D-0228 |
| [GAME-54](#game-54) | medium | No way to lend a `&mut T` that the borrower cannot replace | missing | Met | decided, T-1124 |
| [GAME-55](#game-55) | low | Building for the web with an empty Emscripten cache, and what a failed CMake says | error message | Met | T-1104 |

## The entries

<a id="game-01"></a>
### GAME-01: a `main` that can fail

```dazzle
fn main() !-> void {
    return error("x")
}
```

**Got.** `dz check` says nothing. `dz build` stops in the C compiler:

```
dz_glue.c:246:5: error: too few arguments to function 'm__main_'
```

**Expected.** Either a DZ error in `check`, or the program prints the error and ends with exit code 1. The second is what every program of the game writes by hand.

**Way round.** `main` cannot fail and calls a `run` that can. Found while writing the SDL 3 binding.

<a id="game-02"></a>
### GAME-02: the same arithmetic, other bits

```dazzle
fn main() {
    let mut x: f32 = 0.3
    for i in 0..200 {
        x = 3.9 * x * (1 - x) + 0.0001 * (i as f32)
        x = x - x.floor()
    }
    println!("{}", x)
}
```

**Got**, with `DZ_CFLAGS="-march=native" dz run . --release --cc …`: gcc prints `0.5204852`, clang prints `0.20339713`. Without `-march=native` gcc prints `0.5204852` on this x86-64 machine, and with `-march=native -ffp-contract=off` as well. The loop is chosen so that one last bit grows until it shows.

**Why.** clang may join `a * b + c` into one fused step, which rounds once instead of twice, wherever the processor has it. On x86-64 that takes a flag such as `-march=native`; on ARM64 (Macs, phones) the processor always has it, so there it should need no flag. *That part is reasoned, not run.*

**Why it matters.** A run that is saved as a seed and played again must be the same run, in a debug build, a release build and on another machine. So must a bug report, a saved test and a film made on another PC.

**Suggested.** Pass `-ffp-contract=off` (MSVC: `/fp:precise`) to every C compiler for Dazzle's own code, and write the promise into the spec: `+ - * /` and `sqrt` on floats give the same bits everywhere. A program that wants the speed asks for it. `crates/dz/tests/run.rs` already passes the flag for one test. This costs some speed in vector code, so it needs measuring with `tools/bench_ab.py`.

**Way round.** The game's build script sets `DZ_CFLAGS`. A manifest cannot do it.

<a id="game-03"></a>
### GAME-03: `or return as i32`

```dazzle
fn number(s: &str) !-> u8 {
    return s.len() as u8
}

fn twice(s: &str) !-> i32 {
    return number(s) or return as i32
}

fn main() {}
```

**Got.** Three errors for one mistake: DZ0501 "expected `i32`, found `u8`", whose help says to write `... as i32`, which is there; DZ0501 "`return` needs a value here"; and DZ0523.

**Expected.** One error that says what happened: `as i32` was read as part of what comes after `or`, so write `(number(s) or return) as i32`.

<a id="game-04"></a>
### GAME-04: a plain value in a private optional

```dazzle
struct Man {
    pub n: i32 = 0
}

struct Eye {
    m_follow: Man?

    pub fn next(&mut self) {
        m_follow = Man{ n: 3 }
    }
}

fn main() {
    let mut e = Eye{}
    e.next()
}
```

**Got.** DZ0415: `next` kills `self.m_follow`. Because the field is private it also wants a `tie` with a name, and then every caller up the chain needs the clause too.

**The question.** `Man` owns nothing, so nothing is freed. What can go wrong is a reference into the optional that is `none` afterwards. Could the clause be left out when no such reference can leave the type, as here, where the field is private and no method hands out a view of it?

**Way round.** The clauses are written. In the game's viewer that is a `tie` and a clause on three functions, for "follow the next one". A second case: a list kept in a private field as a cache, two types down, took five signatures, and the errors name one level a run, so it took three runs to get through (met).

**Answer.** DZ0415 is the rule as it stands (§6.7), not a fault. Two ways to need fewer clauses:

- **Leave the clause out where nothing can be hurt**: the field is private, the value is plain data, and no signature of the type gives a reference into it. The compiler can read all three from the type's own declaration. It is not a clause inferred, since there is no effect on a caller to declare; but adding one method that lends the field then makes the clause needed in the methods that write it.
- **Say all of a chain at once**: `dz check` names one level a run, so a cache two types down takes three runs. That asks nothing of the language.

Suggested: the second in any case, and the first if the clauses turn out to be common in the game.

<a id="game-05"></a>
### GAME-05: cloning what holds a `Box`

```dazzle
struct World {
    pub tick: i32 = 0
}

struct Play {
    pub world: Box<World>
}

fn main() {
    let a = Play{ world: Box(World{}) }
    let b = a.clone()
    println!("{}", b.world.tick)
}
```

**Got.** DZ0403, "its field `world` is move-only: move the value instead, or give `Play` an `impl Clone`".

**The question.** `World` can be copied, so a clone of the box is clear: a new box with a copy. `List<T>` does this. Should `Box<T>` be `Clone` when `T` is? The game keeps its whole world in a `Box` and wants copies of it: to step back in time, and to play "what if" from one moment.

**Way round.** Playing from the start again, which is slow for a long run.

**Answer.** DZ0403 is right as the language stands. "`Clone` when `T` is" is not enough for a `Box`: a `Box<Shape>` may hold a `Circle` (§14.5), and a copy made as a `Shape` would cut it. `List<T>` holds its values themselves and has no such case. The ways:

- **`Clone` for a `Box<T>` whose `T` is `Clone` and has no `virtual` method**, which is what makes the upcast possible. It needs the compiler to say so, as no bound does today.
- **For every `T`, copied as what it was made as**, through the vtable, as `drop` and the size are found now. Then every type with a `virtual` method carries a copy function.
- **As it is, with a help that writes the `impl`.** It is short, and was run: `impl Clone for Play { fn clone(&mut self, other: &Play) { if let &w = other.world { world = Box(w.clone()) } } }`.

Suggested: the first. It covers the game's world, and the second can follow.

<a id="game-06"></a>
### GAME-06: a function that never returns

```dazzle
fn number(good: bool) -> i32 {
    if good {
        return 1
    }
    Process::exit(1)
}

fn main() {
    println!("{}", number(true))
}
```

**Got.** DZ0405, "this function must return `i32` and does not on every path", though nothing comes after `Process::exit`. `panic!` is known to end a path; no function can say the same of itself.

**Way round.** Errors go up to `main`, which alone ends the program. That is better code anyway, so this may well be refused.

<a id="game-07"></a>
### GAME-07: a flag between the cases

```dazzle
union Ask {
    Wait {}
    Force { man: i32 }
}

fn obey(a: &Ask) -> i32 {
    switch a {
        case Wait { return 0 }
        #if TOOLS {
            case Force(&f) { return f.man }
        } #else {
            case Force { return -1 }
        }
    }
}

fn main() {
    println!("{}", obey(&Ask::Force{ man: 7 }))
}
```

(`TOOLS` is a flag registered in the manifest.)

**Got.** DZ0201, "expected `case`, found `#`". It is as the spec says: `#if` stands around declarations, fields, methods and statements (§12.10).

**The question.** `#if` can take a variant's fields and a type's methods away, but not the arm that belongs to them, so a command that only the tools have must stay in the program that ships.

**Way round.** The case is always there and calls a function that `#if` chooses.

<a id="game-08"></a>
### GAME-08: NaN and the infinities as text

```dazzle
fn main() {
    let zero: f32 = 0
    for x in [zero / zero, 1 / zero, -1 / zero] {
        let text = format!("{}", x)
        let back = if let y = text.as_str().parse_f32() {
            format!("{}", y)
        } else {
            String("nothing")
        }
        println!("written {}, read back {}", text, back)
    }
}
```

**Got.** `NaN`, `inf` and `-inf` are written, and each is read back as nothing.

**Expected.** What `{}` writes for a number, parsing reads back. Near T-0887 and T-0894.

**Way round.** The game's saves use words of their own for the three.

<a id="game-09"></a>
### GAME-09: what a failing test printed

```dazzle
fn main() {}

#[test]
fn says_and_fails() {
    println!("the number was 41")
    assert(false)
}
```

**Got.** The panic, its place and its stack. "the number was 41" is nowhere.

**Expected.** What the test printed, under its FAIL line. A test that passed stays quiet.

**Way round.** `panic!` with the numbers in its text.

<a id="game-10"></a>
### GAME-10: which `dz` is this

`dz --version` says `dz 0.5.0` for the release and for every commit after it. On the machine where the game is made there were several compilers of that name at once, some with the faults of the audit of 2026-12-22 fixed and some not.

**Expected.** A build that is not a release names its commit: `dz 0.5.0+04a41ce`.

**Way round.** The game pins a commit, keeps its own copy of `dz` and calls it through one script.

<a id="game-11"></a>
### GAME-11: `mut` in a tuple's names

```dazzle
fn both() -> (i32, i32) {
    return (1, 2)
}

fn main() {
    let (a, mut b) = both()
    b += a
    println!("{}", b)
}
```

**Got.** DZ0207, "expected a binding name, found keyword `mut`", and then DZ0201, "expected `}` to close a block, found end of file", which is not true.

**Two things.** The second error should not be there, whatever is decided about the first. And could the names of a tuple take `mut`, one by one? `let (mut a, mut b)` gives the same two errors.

**Way round.** `let mut c = b` on the next line.

**Answer.** The second error is gone, and the first says what to write (T-1003). Whether the names may take `mut` one by one, `let (a, mut b) = …`, is a question for the user. For: only what changes is marked, as everywhere else. Against: a second way to write what `let mut (a, b)` does. Suggested: allow it, beside the one before the tuple.

<a id="game-12"></a>
### GAME-12: this one, or else that one, or none

```dazzle
fn pick(a: i32?, b: i32?) -> i32? {
    return a or b
}

fn main() {
    println!("{}", pick(none, 3) or 0)
}
```

**Got.** DZ0523: the clause "produces `i32?`, but `i32` is needed". It follows from the rule that `or` gives a `T` or leaves (§9.4), so this may be refused.

**Way round.** An `if let`.

<a id="game-13"></a>
### GAME-13: C's constants in an array

With a header `k.h` that holds

```c
#define GL_X 0x0B
#define GL_Y 0x0C
static inline unsigned want(unsigned x) { return x; }
```

and is imported as `k`:

```dazzle
fn main() {
    println!("{}", k::want(k::GL_X))
    for what in [k::GL_X, k::GL_Y] {
        println!("{}", k::want(what))
    }
}
```

**Got.** The first call is fine, since the constant takes the type that is wanted. In the loop it is DZ0501, "expected `u32`, found `i32`", since the array settles its type before the call is seen.

**Way round.** `as u32` on each, or an array with its type written out.

**Answer.** Not a fault: a constant of a header is a literal of its value (§15.2, r363), and `[11, 12]` is an array of `i32` too, whose elements a `u32` parameter refuses the same way. The ways:

- **As it is.** `let all: [2]u32 = […]` works, and so does `as u32` on the first element, which gives the others their type.
- **Look ahead**: the array's type from how the loop's variable is used. Nothing in the language does that today, and an error would then be said far from its cause.
- **The header's own type**, which C does not give a `#define`.

Suggested: as it is.

<a id="game-14"></a>
### GAME-14: the first `List` in a struct of another module

Module `lib` has `pub struct Book { pub n: i32 = 0 }`. Module `app` has

```dazzle
struct Picture {
    pub book: lib::Book
}

fn build(book: lib::Book) -> Picture {
    return Picture{ book: book }
}
```

When `Book` gets its first `List`, `build` no longer checks: DZ0421, write `in book@home`. That is right, and `dz fix` writes it (ran). In the game it then went on to the caller of `build`, one function at a time (met, not cut down).

**The question.** Could `check` name all the functions of the chain at once, or `dz fix` go on until it is done? Otherwise only a note on what a small change in a library does to the code that uses it.

**Answer.** `dz fix` goes on until it is done: with a chain of three functions, one run wrote `in book@home` in all three (run on 2026-12-24, on two modules as above). `dz check` names one a run, since what a caller must say follows from what its callee says, which is not written yet. No task. Naming the whole chain at once is the second way out of [GAME-04](#game-04).

<a id="game-15"></a>
### GAME-15: the wrong function is called

```dazzle
fn act(n: i32) -> i32 {
    return n + 1
}

fn twice(n: i32) -> i32 {
    return n * 2
}

fn ask(act: fn(i32) -> i32) -> i32 {
    return act(10)
}

fn main() {
    println!("parameter: {}", ask(twice))
    let act = twice
    println!("local: {}", act(10))
}
```

**Got.** `parameter: 11` and `local: 11`, in debug and in release. Both calls go to the module's `act`. The only sign is a warning that the parameter and the local are never used, whose help says to rename or remove them.

**Expected.** 20 and 20. A parameter or a local may hide a name of the module (§7.1), and it does everywhere but in a call.

**More.** When the two functions take different arguments, it is an error about the number of arguments, which points at the wrong function too.

**Way round.** Another name for the parameter.

<a id="game-16"></a>
### GAME-16: a reference to a call that may fail

```dazzle
fn g() !-> String {
    return String("x")
}

fn f(s: &String) -> usize {
    return s.len()
}

fn run() !-> usize {
    return f(&g() or return)
}

fn main() {
    println!("{}", run() or 0)
}
```

**Got.** DZ0525, "`or` needs something that can fail, found `&!-> String`", and then DZ0516, "an absence is not a failure to pass on", which advises `or return error("…")`. That does not help: the `&` was taken before the `or`.

**Expected.** One error that says so: write `&(g() or return)`, or a `let` first.

<a id="game-17"></a>
### GAME-17: running one file

`dz run lone.dz` on a program of three lines gives six errors, all DZ0003 "manifest has no `[module]` table", pointing at `fn main()`.

**Expected.** Either it runs the file, which is what most would try first, or one error that says `dz run` takes a project's folder.

**Answer.** One error now, which says that `dz` takes a project's folder, and which folder the file is in (T-1005). Whether `dz run lone.dz` should run it is a question for the user. It would be a project with that one file and `std` open, its build in the user's cache folder. Suggested: yes, for `run` and `check` alone. It is the first thing one tries, and Go, Zig and Odin do it.

<a id="game-18"></a>
### GAME-18: comparing plain structs

`a == b` on a struct of plain fields is DZ0531, and the help says to write `impl Eq`. By hand that is a comparison for each field (13 in one place of the game), and a field added later is left out without a word. Near T-0029, with which it could be written once.

<a id="game-19"></a>
### GAME-19: an enum from its number

With `enum Foot : u8`, `Foot::from_value(n)` refuses a `u8`: it takes `i64`. The number read from a file has the enum's own type, so every such line needs `as i64`.

**Answer.** As D-0130 has it, the user's choice: `from_value(value: i64)`, one signature for every enum, which `fn parse<E: Enum>(n: i64)` relies on. The ways:

- **Any integer type.** The function would take a parameter `N: Integer`. The checker already gives a literal its type there, and generic code goes on working.
- **The enum's own type**, `u8` for `Foot`. A generic body would then need a name for it, and callers with an `i64` a cast that can lose bits.
- **As it is.** `as i64` loses nothing from any type but a `u64`.

Suggested: the first.

<a id="game-20"></a>
### GAME-20: columns of text

`{:<8}` and `{:>8.2}` are DZ0526. `{:N}` pads and `{:.N}` gives decimals, but not both at once, and there is no way to say left or right. A table of numbers takes a `format!` inside a `print!`.

**Answer.** A width together with decimals was there already: `{:8.2}` (§12.9). The side is new.

<a id="game-21"></a>
### GAME-21: one lock for all manifests

A folder with two manifests, `one.toml` and `two.toml`, each with its own program. `one.toml` has a git source with a `rev`; `two.toml` fetches nothing. The game keeps its programs like this, since they share one tree of modules.

**Got.** `dz check one.toml` writes `dazzle.lock` with the pin. `dz check two.toml` writes the same file again without it, and says "check it in". The next build of `one.toml` resolves anew. With a `version` instead of a `rev`, that can be another commit, without a word; and git shows a changed file after each build of another program.

**Expected.** A lock for each manifest (`one.lock`), or entries that another manifest of the folder needs stay.

**Way round.** The game copies what it uses into its own tree and fetches nothing.

<a id="game-22"></a>
### GAME-22: a C function pointer of another type

```dazzle
fn plain() {
}

fn main() {
    let f: fn() = plain
    let g = unsafe { f as fn(i32) -> i32 }
    println!("{}", unsafe { g(1) })
}
```

**Got.** DZ0511, "cannot cast `fn() -> void` to `fn(i32) -> i32`".

**Why it matters.** C libraries that look functions up by name (`SDL_GL_GetProcAddress`, `dlsym`, OpenGL's own loaders) all return one plain function pointer, which the caller gives its real type. In C that is a cast.

**Expected.** The cast inside `unsafe`, or a help that names what to use.

**Way round.** An array of one function pointer, its `.ptr` cast to a pointer to the other type, read back.

**Answer.** It could be done already: one function type becomes another through its address, `f as ^void as fn(i32) -> i32` in `unsafe` (§10.6, D-0160), and a loader's `void*` is cast directly. The error did not say so, and does now.

<a id="game-23"></a>
### GAME-23: one brace too many

```dazzle
struct A {
    n: i32

    fn one(&self) -> i32 {
        if n > 0 {
            return 1
        }}
        return 2
    }

    fn two(&self) -> i32 {
        return n
    }
}

fn main() {
}
```

**Got.** DZ0202 at `return 2`, "expected a member, found keyword `return`", which is right, and a second DZ0202 at the struct's last `}`, "expected a declaration", which is a consequence. Neither speaks of the brace. In a long file the second one is a screen away and looks like a fault of its own.

**Expected.** One error; best with a note at the `}` that closed the method.

<a id="game-24"></a>
### GAME-24: brackets around an optional type

```dazzle
fn first(a: &[3](usize?)) -> usize {
    return a[0] or 7
}

fn main() {
    let a: [3](usize?) = [none, none, none]
    println!("{}", first(&a))
}
```

**Got.** Four errors: "`or` needs something that can fail, found `(usize?)`", and three times "`none` needs an optional type here". Nothing says that `(usize?)` is a tuple with one part. `[3]usize?` is what was meant.

**Expected.** An error or a warning at the type: a tuple of one is nearly always brackets.

**Answer.** §5.4 said that parentheses group one type, so `(usize?)` is `usize?` now, and the program prints 7.

<a id="game-25"></a>
### GAME-25: writing a text file

`File::write(&Path("x.txt"), "hello")` gives DZ0501, "`&Path` does not inherit from `File`", with a help about calling it on something that inherits. The static function is `File::write_text`. A help that names it would do, as other wrong names already get one.

<a id="game-26"></a>
### GAME-26: helpers of a type, in one file

```dazzle
struct A {
    pub n: i32

    fn hidden(&self) -> i32 {
        return n
    }
}

fn loose(a: i32) -> i32 {
    return a
}

struct B {
    pub fn sum(&self, a: &A) -> i32 {
        return a.hidden() + loose(1)
    }
}

fn main() {
    println!("{}", B{}.sum(&A{ n: 1 }))
}
```

**Got.** DZ0506 for `a.hidden()`; `loose(1)` is fine. So a helper that only the neighbour in the same file needs is marked `pub` when it is a method and not when it is a function, or becomes a function for no other reason.

**Expected.** Perhaps nothing: this is the rule of §4. It is here because it came up in several files of the game, and `pub(module)` was not found by those who met it until the help named it.

**Answer.** As §4 says, for a method and for a function. A method is private to its type and a function to its module, so what looks like one rule is two. The ways:

- **As it is**: `pub(module)` says that the rest of the module may use it, and the help names it.
- **A private method visible in its module**, as a function is. Then nothing says "only this type", which is what keeps `m_` fields right.

Suggested: as it is.

<a id="game-27"></a>
### GAME-27: the bits of a number

`x.to_bits()` on an `f32` is DZ0505, and there is no other name for it. Writing a binary file, a checksum over numbers, or comparing two runs bit by bit each take a pointer cast inside `unsafe`. Wanted: `to_bits` and `from_bits` on `f32` and `f64`, safe.

<a id="game-28"></a>
### GAME-28: a struct's bound is not checked

```dazzle
struct State {
    pub n: Rc<i32>
}

struct Holder<S: Send> {
    pub s: S

    pub fn take_it(s: S) {
        let _ = s
    }
}

fn main() {
    let n = Rc<i32>(1)
    Holder<State>::take_it(State{ n: n.clone() })
    let _ = Holder<State>{ s: State{ n: n } }
}
```

**Got.** `dz check` says nothing, neither to the literal nor to the static method. The same bound on a function's own parameter, `fn take<S: Send>(s: S)`, is DZ0531, as it should be here.

**Why it matters.** A library that hands state to another thread writes exactly this bound. With it on the struct, a user moves an `Rc` over without a word of `unsafe`, and its count is raced on. The SDL 3 binding met it with the state of its audio callback.

**Way round.** A free function with the bound on its own parameter, in place of `Holder<S>::open`.

<a id="game-29"></a>
### GAME-29: a clone that is never dropped

```dazzle
struct Node {
    pub name: i32
}

impl Drop for Node {
    fn drop(&mut self) {
        println!("drop {}", name)
    }
}

fn adopt(b: &Rc<Node>) !-> void {
    if let &mut h = b.clone() {
        h.name = 3
    }
}

fn main() {
    let b = Rc<Node>(Node{ name: 2 })
    adopt(&b) or { ignore }
}
```

**Got.** Nothing is printed: the clone is not dropped, so the count never reaches zero. AddressSanitizer reports the memory.

**Expected.** `drop 3`. That comes when `adopt` is `-> void`, when any statement follows the `if`, or when the clone gets a name first.

**Why it matters.** In the SDL 3 binding this kept windows open for ever.

<a id="game-30"></a>
### GAME-30: C's function pointers are safe to call

With a header that holds

```c
typedef void (*Proc)(void);
Proc get_proc(const char *name);
```

imported as `c`:

```dazzle
fn main() {
    let f = c::get_proc("glClearColor") or return
    f()
}
```

**Got.** `dz check` accepts it. The function behind `f` takes four floats, and nobody can know from here. Every loader (`dlsym`, `SDL_GL_GetProcAddress`) returns such a pointer.

**Expected.** A function pointer that came from C is called in `unsafe`. Its other half is [GAME-22](#game-22): giving it its real type is refused.

**Way round.** The binding returns a `^void` instead.

<a id="game-31"></a>
### GAME-31: a loop that does not end

```dazzle
fn step(n: i32) !-> i32 {
    if n > 2 {
        return error("end")
    }
    return n + 1
}

fn run() !-> void {
    let mut n = 0
    loop {
        n = step(n) or {
            println!("again")
            Process::exit(0)
            continue
        }
    }
}

fn main() {
    run() or {
        ignore
    }
}
```

**Got.** `dz check` says nothing, and gcc warns: "function declared 'noreturn' has a 'return' statement", at `continue`. A warning today; if the compiler believes `noreturn`, what follows a `return` there is undefined. Near [GAME-06](#game-06).

<a id="game-32"></a>
### GAME-32: a C handle for another thread

A handle over an imported opaque struct, `struct Out { pub(module) m: own ^mut c::Stream }`, is refused by `spawn(play, out)` with DZ0531, "`Out` does not implement `Send`". The recipe says `thread_safe = true`, and only `std` may implement `Send`.

**Why it matters.** SDL locks its audio streams, and filling one from a thread of its own is what they are for. With the binding a program can't: sound is decoded and handed over on the main thread.

**Expected.** A way for a binding's author to say it: a word in the recipe for a type, or an `unsafe impl Send`.

<a id="game-33"></a>
### GAME-33: a function that takes more than is asked

A C function's callback parameters are imported as optional: `load_all` takes a `(fn(^cstr) -> (fn())?)?`. Passed where a function that takes the same thing without the `?` is wanted, it is DZ0501. It takes every value the caller could hand it. So a wrapper over a C function with a callback carries the odd type in its own signature.

<a id="game-34"></a>
### GAME-34: what a running program has printed

```dazzle
fn main() {
    println!("first")
    Time::sleep(Duration::from_secs_f32(2.0))
    println!("second")
}
```

**Got.** Run through a pipe (`app | cat`) and stopped after 1.5 seconds, it has shown nothing. C does the same. But a watcher, a server or a long check that reports as it goes is read through a pipe by editors, by CI and by other programs, and what was printed is lost when it is stopped.

**Expected.** A line written when it ends, or a `flush` that `dz api` finds. Rust writes line by line, for this reason.

**Way round.** `eprintln!`.

<a id="game-35"></a>
### GAME-35: ending a value early

`drop(xs)` is DZ0301, "cannot find value `drop` in this scope", with the help "did you mean `Drop`?". Nothing says how a value is ended before its scope is: a lock let go, a file closed. The binding's tests write `fn end<T>(_x: T) {}`.

<a id="game-36"></a>
### GAME-36: what a binding cannot say

From writing the SDL 3 binding so that its users need no `unsafe`. No programs; each is a check that happens at run time, or by hand, because no signature can hold it.

1. "This call ends every handle this library made." `SDL_Quit` does. The handles are the program's own locals, so `quit` cannot name them in a `kills`. Every method checks an era number and panics.
2. "This value is for another thread", outside `spawn`. The state of a callback that C runs on its own thread must live on the heap at a fixed place; today that takes a static list of boxes and five `unsafe`s.
3. A recipe's CMake `options` cannot name the folder of another recipe's source. The pinned commit stands twice in the manifest, and the CMake file finds the folder by how `dz` spells it.
4. `static_text` has no form for a C function that may return null, so such text is copied.
5. `own ^mut X` and `^mut X` neither convert nor compare: one `unsafe` in each handle.
6. A helper cannot make an error in the caller's name: `return error("SDL_X: {}", get_error())` stands there some 200 times.
7. A method that takes a `view fn(&mut S)` and hands it state through an untied pointer was accepted without `kills self`, and a program could clear a list while reading it. That is the author's mistake inside `unsafe`; a lint could name it.

<a id="game-37"></a>
### GAME-37: a tagged C union

After `if e.type == 1`, `e.key` is still DZ0528. SDL's events are the usual shape: a union whose first field says which member is there. A recipe could say so (`tag = "type"`, and which value means which member). The binding's whole translation of events stands in one `unsafe` block.

<a id="game-38"></a>
### GAME-38: a `^cstr` and other pointers

`e.text as ^u8` for a `^cstr` is DZ0511, in `unsafe` too, while `^u8 as ^cstr` is allowed. The help says that `as` converts between pointers. Freeing a text through a C struct's `const char *` needs it.

<a id="game-39"></a>
### GAME-39: the size of a C type

`c::Event::size()` is "has no member `size`", and `c::Event::size` gets a help about constructors. `sizeof(c::Event)` works, and neither message says so.

<a id="game-40"></a>
### GAME-40: arrays inside C structs

`a.data == b.data` for a `uint8_t data[16]` (a GUID) is DZ0531, and `let copy = a.data` is DZ0707, so both are loops. In the same place `i32::MAX` was looked for: there is no name for a type's largest value.

<a id="game-41"></a>
### GAME-41: a literal in a condition

`if V{ x: 2 }.big() {` gives "expected end of statement, found `:`" and one more at the `{`. That a struct literal in a condition needs brackets, or a `let`, is not said.

<a id="game-42"></a>
### GAME-42: one name twice

Two functions `apart` in one module, with other parameters. The first errors are about types inside the first one's body and at its calls, as if the second one's signature held there; "`apart` is defined more than once" comes third. It should come first, or alone. Met with a helper in a `_test.dz`, whose names share the module's.

<a id="game-43"></a>
### GAME-43: two attributes

`#[test, main_thread]` is "expected `]` to close the attribute, found `,`". Two lines are meant; a help could say so.

<a id="game-44"></a>
### GAME-44: folders of a target that is not being built

```toml
[cpp.libs.maths]
import = ["math.h"]
keeps  = []

[cpp.libs.maths.target.web]
include_dirs = ["only-for-a-page"]
```

`dz check` on Linux, for Linux: DZ0004, "directory `only-for-a-page` does not exist". Make the empty folder and it passes. The folder holds a library built by Emscripten, so whoever builds only for the desktop has none.

**Why it matters.** The desktop build was red on every machine that had never made a page, and green on the one that had. **Expected.** A target's folders are looked for when that target is built. **Way round.** Empty folders in their place.

<a id="game-45"></a>
### GAME-45: `same_thread` for one target

```toml
[cpp.libs.em.target.web]
import      = ["emscripten.h"]
same_thread = ["emscripten_set_main_loop_arg"]
```

DZ0004, "unknown key `same_thread`", also with `--target web`. In `[cpp.libs.em]` it stands for every target, and on Linux the function is in no header. So Emscripten's own loop, which every page needs, cannot be named where it exists. Checked for Linux, the same recipe also gives DZ0003, "imports no header", because its only `import` belongs to the web. **Way round.** A header of our own declares the function again for all targets; nothing then holds that copy against Emscripten's.

<a id="game-46"></a>
### GAME-46: a C number type without a name

```c
#include <stddef.h>
typedef ptrdiff_t how_many;
static inline int is_even(how_many n) { return n % 2 == 0; }
```

`sizes::is_even(list.len() as sizes::how_many)` is DZ0301, "module `sizes` has no `how_many`". The parameter is `i64` on Linux and `i32` on the web, so a cast that is right for one does not compile for the other. OpenGL's `GLsizeiptr` is such a type. **Expected.** The name, or one word for "as wide as C has it here". **Way round.** `#if POINTER_32` with both widths.

<a id="game-47"></a>
### GAME-47: a web release is linked without `-O`

`dz build --release --target web` of a program with one `println!`, Emscripten 7.0.5: 78,759 bytes of js and 55,131 of wasm. With `DZ_LDFLAGS=-O2`: 15,811 and 27,541. Emscripten's linker does work of its own at `-O`, and without it its checks and long names stay in. **To weigh.** In one large program with much arithmetic, `-O2` and `-O3` at the link made it a sixth slower than `-O1` or nothing (4.0 s against 3.4 s in node). So `-O2` is not simply the answer.

<a id="game-48"></a>
### GAME-48: `madvise` in a page

A list of 200,000 strings, built as in GAME-47 and run in node: the right answer, after "warning: unsupported syscall: __syscall_madvise" four times. The memory gives pages back in a way a page does not have. In a browser the lines fill the console.

<a id="game-49"></a>
### GAME-49: one program, two targets

- `///` above a top-level `#if` is a syntax error (DZ0202), though what it speaks of is the `pub const` inside.
- A dependency used only under `#if OS_WEB` is "never used" (DZ0313) on the desktop.
- A plain function that C calls cannot call a `#[main_thread]` one, not even in `unsafe` (DZ0592). `same_thread` in the recipe is what helps, and the message does not name it.

<a id="game-50"></a>
### GAME-50: a handler that leaves the function does not drop the error

```dazzle
fn b() {
    let _ = a() or { e ->
        println!("{}", e.message)
        return
    }
}
```

The C made of this has no `dz_drop` of `e`. A handler that gives a value, or ends its block without `return`, does drop it. Mostly nothing shows, because the message lies in the caller's region, which frees it. Where the failing function puts the message on the heap, each error leaks it. That happens when the function touches a `static` whose type has a `Drop` that moves a value into C's memory. Called 100 times, AddressSanitizer reports 8,800 bytes in 100 blocks. The whole program:

```dazzle
struct All {
    pub list: List<Box<i32>>
    pub n:    u32
}

static ALL: All = All{ list: List<Box<i32>>(), n: 0 }

impl Drop for All {
    fn drop(&mut self) {
        let b = list.pop() or return
        unsafe {
            let to = c::own_malloc(8) as ^mut Box<i32>    // malloc, from a header of our own
            if to != null {
                construct(to[0], b)
            }
        }
    }
}

#[main_thread]
fn a() !-> u32 {
    ALL.n += 1
    if ALL.n > 0 {
        return error("a text long enough to be on the heap, {}, surely, and longer", 1)
    }
    return ALL.n
}
```

with `b` as above, marked `#[main_thread]`, and a `main` that calls it 100 times. Beside [GAME-29](#game-29), another leak on the way out of a block.

<a id="game-51"></a>
### GAME-51: a guard's slice outlives the guard

```dazzle
struct Texture {
    pub(module) bytes: [4]u8

    pub(module) fn lock(&mut self) -> Lock in self {
        return Lock{ pixels: &mut bytes[..] }
    }
}

view struct Lock {
    pub pixels: &mut []u8
}

impl Drop for Lock {
    fn drop(&mut self) {
        println!("unlocked")
    }
}

fn end(_l: Lock) {}

fn main() {
    let mut t = Texture{ bytes: [1, 2, 3, 4] }
    let l = t.lock()
    let p = l.pixels
    end(l)
    p[0] = 9
    println!("{}", p[0])
}
```

Prints "unlocked", then 9. `p` points into what the guard views, not into the guard, so by the rules it may stay. But a guard's `drop` is what ends the right to those bytes: over a locked texture or a mapped buffer this writes to memory that is gone, in safe code. It is the natural way to write such a guard, and **the `sdl2` binding's `TextureLock` is written like this**. **Way round.** The slice in a private field, given out by a method with a `tie`; then keeping it is refused. **The question.** Should a `pub` reference field in a view struct with a `drop` be a warning, or be bound to the guard itself?

<a id="game-52"></a>
### GAME-52: `construct` through a pointer

```dazzle
let to = c::own_malloc(8) as ^mut Box<i32> or return
construct(to, Box<i32>(1))
```

`dz check` accepts it and the C compiler does not ("incompatible types when assigning"). It wants the place, `construct(to[0], b)`. With a `&mut Box<T>` in place of the pointer that spelling is refused ("cannot be indexed"), and there is no other.

<a id="game-53"></a>
### GAME-53: an empty slice

In `fn none_of(a: &[]i32) -> &[]i32 in a`, `return []` is DZ0507, "cannot store a temporary array as `&[]i32`". There is nothing in it that could be gone. **Way round.** `a[0..0]`.

<a id="game-54"></a>
### GAME-54: lending something that must stay where it is

A C library lends an object that it frees itself, for as long as a lock is held. Given out as `&mut T`, the borrower may call `replace(&mut lent, other)`, walks off with the lent one and leaves its own to be freed twice. So the binding leaves such a function out (`SDL_LockTextureToSurface`). A `&mut` that allows calls and field writes but no replacing would do.

<a id="game-55"></a>
### GAME-55: two messages when a C library is built

- `dz build --target web` with an empty `EM_CACHE` stops because libclang does not find `stdio.h`, and names the library's header. Emscripten makes its system headers on first use; `embuilder build sysroot`, or any run of `emcc`, helps. The message could say so.
- When CMake's configure fails, the help blames the recipe's `options`, also when CMake has said why itself.

## What the game wants from tasks that are open

Not new; here so that triage can weigh them.

| Task | Why the game wants it |
|---|---|
| T-0474, how many workers | several programs share one machine, and tests of threads |
| T-0889, arguments through `dz run` | every tool of the game takes some |
| T-0891, renaming files and running programs in `std` | safe saves (write beside, then rename) and piping a film to ffmpeg |
| T-0887, numbers from text in every type | data files; `parse_i32` was looked for and not there |
| T-0874, T-0876, tests of containers and of threads | the engine leans on both |

Also wanted, with no task yet: `sin`, `cos`, `exp` and `atan2` that give the same bits on every machine. They come from the system's C library today and differ from one library to the next, so the game has its own. That belongs with [GAME-02](#game-02).
