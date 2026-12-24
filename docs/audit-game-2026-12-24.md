# What a real game finds in Dazzle, from 2026-12-24

A large game is being written in Dazzle from its first line: a simulation that must play the same from the same seed, an OpenGL picture, tools, and a new SDL 3 binding beside it. Whoever works on it writes down everything in Dazzle that is wrong or in the way. This file holds all of it, in one place.

**It is not triaged.** Nothing here is a task or a decision yet. T-0942 is the task to go through it: which entry becomes a bug, which a design question for the user, which is refused with a reason. It grows while the game is written; new entries go at the end of the table with the next number.

**The short version**, at `04a41ce` (compiler 0.5.0, spec r358): the first day of the game found no safe code that reads the wrong memory. It found

- a call that goes to the wrong function, with a warning but no error ([GAME-15](#game-15));
- one program that `dz check` accepts and the C compiler refuses ([GAME-01](#game-01));
- plain arithmetic that gives another result with another C compiler, which a program that replays from a seed can't live with ([GAME-02](#game-02));
- the rest are things missing, and errors that send you the wrong way.

None of them stops the game: each has a way round, named in its entry.

## How to use this file

Every entry stands alone. Unless it says otherwise, make a project with `std = { open = true }` and put the program in `src/main.dz`.

**Severity**, as in [the audit of 2026-12-22](audit-2026-12-22.md): *critical*: safe code silently gets wrong values. *High*: ordinary code fails in the C compiler, or results differ where they should not. *Medium*: something a game needs is missing, or an error misleads. *Low*: small. These are the reporter's; triage may change them.

**How sure.** *Ran*: the program in the entry was run on `04a41ce`, on Linux, and gave what the entry says. *Met*: it happened in the game's code and was not cut down to a program of its own.

## All entries

| Entry | Severity | What | Kind | How sure |
|---|---|---|---|---|
| [GAME-01](#game-01) | high | `fn main() !-> void` passes `dz check` and fails in the C compiler | bug | Ran |
| [GAME-02](#game-02) | high | `a * b + c` gives other bits under clang than under gcc where the processor can fuse them | bug or design | Ran |
| [GAME-03](#game-03) | medium | `f() or return as i32` gives three errors, and one advises what is already written | error message | Ran |
| [GAME-04](#game-04) | medium | A new plain value for a private `T?` field needs a `tie` and a `kills` clause in every caller | design | Ran |
| [GAME-05](#game-05) | medium | A struct with a `Box` of plain data cannot be cloned, and the help cannot be followed simply | design, error message | Ran |
| [GAME-06](#game-06) | medium | No way to say that a function never returns, `Process::exit` included | design | Ran |
| [GAME-07](#game-07) | medium | No `#if` around the cases of a `switch` | design | Ran |
| [GAME-08](#game-08) | medium | What `{}` writes for NaN and the infinities, `parse_f32` does not read | missing | Ran |
| [GAME-09](#game-09) | medium | `dz test` does not show what a failing test printed | missing | Ran |
| [GAME-10](#game-10) | medium | Compilers of different commits all call themselves `0.5.0` | missing | Ran |
| [GAME-11](#game-11) | low | No `mut` in the names of a tuple, and a second error that is not one | missing, error message | Ran |
| [GAME-12](#game-12) | low | `a or b` where both are `T?` is refused | design | Ran |
| [GAME-13](#game-13) | low | C's constants become `i32` in an array loop, where the same constant passes as `u32` | design | Ran |
| [GAME-14](#game-14) | low | A struct's first `List` changes the signatures of other modules | note | Ran, in part |
| [GAME-15](#game-15) | **critical** | Calling a parameter or local that holds a function calls the module's function of the same name | bug | Ran |
| [GAME-16](#game-16) | medium | `f(&g() or return)`: the second of two errors sends you the wrong way | error message | Ran |
| [GAME-17](#game-17) | medium | `dz run file.dz` reads the program as a manifest | missing, error message | Ran |
| [GAME-18](#game-18) | low | `==` for a struct of plain fields is written by hand, and a new field is forgotten silently | design | Ran |
| [GAME-19](#game-19) | low | `Enum::from_value` wants an `i64` from an enum over `u8` | design | Ran |
| [GAME-20](#game-20) | low | `format!` cannot align left, nor give a width together with decimals | missing | Ran |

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

**The question.** `#if` can take a variant's fields and a type's methods away, but not the arm that belongs to them, so a command that only the tools have must stay in the player's program.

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

<a id="game-18"></a>
### GAME-18: comparing plain structs

`a == b` on a struct of plain fields is DZ0531, and the help says to write `impl Eq`. By hand that is a comparison for each field (13 in one place of the game), and a field added later is left out without a word. Near T-0029, with which it could be written once.

<a id="game-19"></a>
### GAME-19: an enum from its number

With `enum Foot : u8`, `Foot::from_value(n)` refuses a `u8`: it takes `i64`. The number read from a file has the enum's own type, so every such line needs `as i64`.

<a id="game-20"></a>
### GAME-20: columns of text

`{:<8}` and `{:>8.2}` are DZ0526. `{:N}` pads and `{:.N}` gives decimals, but not both at once, and there is no way to say left or right. A table of numbers takes a `format!` inside a `print!`.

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
