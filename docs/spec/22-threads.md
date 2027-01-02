# 22. Threads

A program with no `unsafe` has no undefined behaviour (§1.1), and that promise holds across
threads: **such a program has no data race**, and the compiler checks it (D-0096, D-0112,
D-0118, D-0119, D-0120). Single-threaded code does not change for it.
Everything §5 to §14 allow on one thread stays allowed, a `&mut` beside a `&` included
(D-0094). The stricter rule of this section applies only where code runs at the same time as
other code, and is checked there.

The model is a game's job system, as Unity's ECS and EnTT have it: **a loop whose passes run
on every core**, and **systems that do not interfere run side by side**. A single-threaded
program becomes a parallel one by writing those two things where it wants them, never by
changing its types.

## 22.1 What another thread may see

This section's one rule says what memory another thread may see. Memory another thread can
see is, for as long as it can see it, one of three things:

1. **owned by one thread**, having arrived there by a move;
2. **frozen**: nothing writes or kills it until the threads that share it are done;
3. **behind a type that synchronises**: a `Mutex<T>`, an atomic, a `Once<T>`, a channel.

Ties (§6.7) name memory precisely enough to check this. Frozen memory is a tie that nothing
writes or kills for a span.

The rule refuses three things:

- a **data race**: memory written while another thread reads or writes it;
- a **thread outliving** the frame or region its references point into;
- **bookkeeping shared without atomics**, such as a count.

## 22.2 `Send` and `Share`

Two traits say what may cross to another thread:

- **`Send`**: a value may move to another thread, or be lent to it as `&mut`.
- **`Share`**: a value may be read through `&` by several threads at once.

The compiler works both out from a type's fields, as it works out whether a type is plain
(§6.3). Both are `std`'s, and nothing outside `std` implements them (DZ0596).

**A type is `Send` and `Share` when every field is.**

- Numbers, `bool`, plain structs and arrays of them are both.
- An `own ^mut T` counts as `T`, so a `Box<T>` is what `T` is.
- A raw `^T` or `^mut T` field that is not `own` makes a type neither, since what it points at
  may be anyone's.
- A C library's struct is what its fields are. One only the library sees into is neither, unless
  its recipe's `send` names it (§15.1): then a struct that owns one, in a field `own ^mut T`, is
  `Send` where the rest of it is, whatever the `T` holds, and `Share` no more than before. (D-0236)
- A type whose `drop` is `#[main_thread]` (§22.5) is neither, and neither is anything holding
  one, so it only ever dies on the main thread.
- A `#[main_thread] fn` is neither; a plain `fn` is both. A `view fn` is neither, since its type
  does not say what the closure captured; parallel code takes one as §22.7 says.
- A struct with a `virtual` method may, behind a `Box` or a pointer, be any struct that
  inherits it (§7.3). So it is `Send`, `Share` and free of a main-thread drop only if every
  one of them is too. (D-0125)

**Only `std` implements either by hand**, under `unsafe`, as it writes its containers' `kills`
clauses by hand (§6.7):

- `Mutex<T>`, the atomics, `Once<T>` and channels are `Share`.
- A `MutexGuard<T>` is `Share` where `T` is, since what it gives out is a `&T`. It is never `Send`:
  the thread that locked is the one that unlocks (§22.10).
- `List`, `String`, `HashMap` and the other containers are what their elements are. They hold
  `std`'s `^mut Allocator`, a raw pointer, but what a parallel call grows is placed for it
  (§22.6).
- `Rc<T>` and `Weak<T>` cross as §22.4 says.

Where a value is not `Send` or `Share`, the error names the field that stops it: "its field
`m_header` holds a raw pointer".

Generic code names them as bounds, `fn sum<T: Share + Add>(…)`, since a generic body is
checked where it is written (§8).

**`&T` is read-only all the way down** (§5.2): outside `unsafe`, nothing reachable through a
`&` is written. That is what makes `Share` mean what it says.

## 22.3 Running at the same time

Code runs at the same time in three ways:

- a **`parallel for`** loop, whose passes run on every core;
- a **`parallel { … }`** block, whose calls run side by side;
- a **thread started on its own**, by `spawn`.

The loop and the block are the language's own, written with the keyword `parallel` (D-0118,
D-0120). `spawn` is `std`'s, marked `#[parallel]` there (§12.8), which tells the checker to
hold it to this section's rule; user code never writes that attribute.

### `parallel for`

**`parallel for`** is a loop whose passes run on every core, each pass given an element no
other pass is given. (D-0120)

```dz
let dt = clock.delta()
parallel for _, &mut p, &v in w.query<&mut Position, &Velocity>() {
    p.x += v.x * dt
}
parallel for &mut e in enemies {
    e.think()
}
```

**What it loops over.** The head is a `for`'s (§10.4), bindings and all, and it loops over
what `for` would: a range, an array, a slice, or a container through the iterator it hands
out. That iterator splits between threads only if it implements `std`'s
**`ParallelIterate`**, as a `List`'s does (DZ0432). Its `passes()` counts what is left, and
its `part(start, end)` is an iterator of its own over those passes alone. `part` is an
`unsafe fn` (§5.2): whoever calls it keeps the ranges within `passes()` and apart, as the loop
does, and an iterator made of another passes that on when it calls that one's `part`. (D-0190)

**Pass counts.** The passes are cut into one range per core, in order. A pass count from
`indexed()` counts each range from the pass it starts at, so every pass's count is its own,
and below `passes()`.

- Over an iterator whose parts hand out every pass they cover (a range, an array, a slice, a
  `List`), the count is the element's place in the whole loop, what a plain `for` counts.
- An iterator that skips, such as a query past entities it does not match, or a filter,
  hands out fewer elements than passes. Its counts then have gaps, and which ones depends on
  how many cores cut the loop.

**When it ends.** The loop ends when every pass has, and what follows sees every pass's
writes.

**What a pass may do.** Since the passes run at once:

- **Each pass's element is its own**, so `&mut e` writes it freely. The element crosses to
  the pass's thread as §22.2 says: `Send` when given as `&mut` or a copy, `Share` as `&`
  (DZ0599).
- **An element is not a `&mut`, and holds none** (DZ0430): a container may hold one `&mut`
  twice, and two passes would write one place. So a `List<&mut Unit>` is not looped over so,
  nor is a list of slices that write. A `&mut` an iterator hands out itself, as a query's
  does, is one its `part` keeps apart.
- **A loop that consumes an array it owns**, `parallel for e in crates` (§6.4), gives each
  pass its element to own. The pass drops it on its own thread, or hands it on, and the array
  is left empty. So an element whose drop is the main thread's cannot be given one.
- **Whatever else the body uses from outside the loop is shared by every pass.** It may read
  what is `Share` (DZ0599), and may write nothing. An assignment to it, a `&mut self` method
  on it, or a `&mut` reached from it and passed on is an error naming the place (DZ0430).
- **The container is reached only through a pass's own element.** Where the passes write
  their elements, the container they loop over is not frozen, so reading another element, or
  the container whole, is an error (DZ0433). A field of the same value beside it,
  `self.scale` beside `self.speeds`, is apart and may be read. Where the container comes
  through a parameter, the function `lends` it, and its callers give it nothing else that
  reaches it (§22.12).
- **No pass can stop the others.** `break`, `return`, a jump out by `or return`, and a
  `continue` to a loop around this one are errors (DZ0431). `continue` ends its own pass, and
  a loop inside the body may `break` out of itself.
- **No pass may need the main thread** (DZ0598, §22.5). What a pass makes is placed as §22.6
  says.

A loop that adds something up, or makes a list, loops **`into`** it, below. One whose passes write what each other
made, such as two units striking one target, gathers the strikes so and applies them in a plain loop after it.

### `parallel for … into`

**`into all`** after what a `parallel for` goes over gives each thread an `all` of its own, and puts them together when
the loop ends. (D-0289)

```dz
struct Totals {
    pub hits:  i32
    pub worst: i32
}

impl Merge for Totals {
    fn merge(&mut self, part: Totals) {
        hits += part.hits
        worst = worst.max(part.worst)
    }
}

let mut all = Totals{}
parallel for &u in units into all {
    all.hits += u.hits
    all.worst = all.worst.max(u.hits)
}
let mut names = List<String>()
parallel for &u in units into names {
    names.push(u.name.clone())
}
```

- **In the body `all` is the thread's own.** It starts as `let all: Totals` would (§6.2), so a type with no default is an
  error (DZ0590). The `all` outside cannot be named there.
- **At the end each is merged into the `all` outside**, in the order of the passes, by `std`'s trait **`Merge`**:
  `fn merge(&mut self, part: Self)`, where `part` comes after what `self` holds. What `all` held before the loop
  stays, and comes first. So a list ends up as a plain `for` would have made it. A loop of no passes merges nothing.
- **Any type may implement `Merge`**, and the compiler knows none by name. `std` does for `List`, `Deque` and `String`, which put
  the part at the end; for `HashSet`, `BitSet` and `BinaryHeap`, which hold what was in either; and for `HashMap`, whose values are
  `Merge` too: a key that is in both keeps one value, the two merged.
- **A number is not `Merge`** (DZ0531), since nothing says whether two are added up or the biggest is kept. A struct with a
  `merge` of its own does.
- **`all` is a name**, a `let mut`, a parameter lent as `&mut`, or a field of `self`. It may be what the loop goes over, since nothing
  is merged into it before every pass has ended. Merging ends what its type's `merge` says it `kills`, as any call does.
- **Its type is `Send`** (DZ0599), since one thread merges what the others made. A list of references is not (§22.2), so a loop gathers
  copies, or places in the list it goes over.
- **How many parts there are is the machine's.** Each thread that runs the loop makes one, so a `merge` is to give the same however
  the passes were cut. Sums of `f32` and `f64` do not quite: they round differently in another order, so a total may differ in its last
  digits from one machine to another, and from a plain `for`'s. So may the order a `HashSet` or a `HashMap` is walked in.
- The rest is a `parallel for`'s, `parallel(n) for` and one inside another included. A loop that consumes an array it owns is not
  supported with `into` yet (DZ0801).

### The workers

The workers that run a loop's passes and a block's calls are a **pool that stays**. There is
one per core but the one the loop's or block's own thread runs on. The first loop or block
starts them, and they stop when the program ends, so a loop run every frame starts no
thread.

A `#[thread_local]` static (§7.7) on a worker lasts from loop to loop. It is dropped when the
program ends, as the main thread's are.

### `parallel { … }`

**`parallel { … }`** runs a few calls at the same time, and ends when every one has. (D-0118, D-0153)

```dz
parallel {
    physics(&mut w.positions, &w.velocities)
    animate(&mut w.skeletons, &w.time)
}
```

- **Each line is one call**, to a function or a method, or a `let` of one (DZ0597). An
  assignment, a loop, or a value that is not a call is worked out before the block. A call
  whose result no `let` binds must return nothing. A block a `defer` runs (§6.5) binds
  nothing, since it runs after everything that could read a result.
- **A `let` binds what its call returns, after the block.** The name is a local of the block
  around it from the next statement on. No line of the block may name it (DZ0324), since
  every call starts before any has finished. A pattern takes a tuple apart, `let (lo, hi) =
  bounds(&xs)`, and a declared type is what the call returns.
- **A result crosses back.** It is made on the thread that ran the call and read on this one,
  so its type is `Send` (DZ0599), and what it owns is on the heap (§22.6). A view a call
  returns, `-> &T in xs`, is tied as its signature says, as after any call.
- **A fallible call's `let` takes its `or`** there, as anywhere (§9.7). The clause runs after
  every call has finished, on this thread, one `let` after another in the order written. So
  `or return` passes on the first failing line's failure, and what the other lines made is
  dropped as the function leaves.

```dz
parallel {
    let mesh = build_mesh(&chunk)
    let route = find_route(&grid, start, goal) or Route()
    let count = load_count("units.txt") or return
    log_frame(&stats)
}
draw(&mesh, &path, count)
```

- **Every argument is evaluated first**, in order, on the thread that runs the block, the
  receiver and default arguments included. Then the calls start. So what the arguments make
  and what they move is done before any call runs.
- **The first call runs on that thread, and each other on one of the program's workers.**
  The block ends when every call has, and what follows sees every call's writes. A call no
  worker has taken by the time the first ends runs on the block's thread. So a block with
  more calls than there are cores, or one inside a pass while every worker is busy, runs
  some calls one after another: one call never waits for another to do something.
- **No call may need the main thread** (DZ0598, §22.5), inside `unsafe` too, which vouches
  for a static, not for where a function runs.
- **What crosses is held to §22.2** (DZ0599), and two calls to the rule below (DZ0424). An
  `Rc` or a `Weak` crosses as §22.4 says.

A block may be in any function, `on start` and a call of another block included. It opens no
scope of its own, and its `let`s declare into the block around it.

**Work that waits for some of the calls and not for all of them** is a function with a block of its own, called from
the block. Here the units are placed as soon as the map and the units are there, while the sounds still load:

```dz
fn load_world(w: &mut World) kills w lends w {
    parallel {
        load_map(&mut w.map)
        load_units(&mut w.units)
    }
    place_units(&mut w)
}

parallel {
    load_world(&mut world)
    load_sounds(&mut sounds)
}
```

### `parallel(n)`

**`parallel(n)`** in front of either says how many threads may run it at once, the one that started it counted: to leave cores for
something else, or because each pass uses much memory or a whole disk. (D-0288)

```dz
parallel(2) for &mut u in units {
    load_portrait(u)
}
let cores = settings.threads
parallel(cores) {
    physics(&mut w.positions, &w.velocities)
    animate(&mut w.skeletons, &w.time)
    log_frame(&stats)
}
```

- **`n` is any integer expression**, a constant, a variable or a call, worked out once, before the loop's head or the block's
  arguments. Less than 1 counts as 1, which runs every pass, or every call, on this thread, in order. More than there are cores
  changes nothing. What is no integer is an error (DZ0501).
- **It says how fast, and never what.** A loop is cut into no more than `n` ranges, and a block's calls are taken one after
  another by no more than `n` threads. What a program gives does not change with it. The counts of `indexed()` over an
  iterator that skips follow how the loop is cut, as the pass counts above say, and so follow `n` too.
- **It is for that loop or block alone.** A `parallel` inside one of the passes or calls is not held to it: it runs on
  as many threads as it says itself.
- There is no number for the whole program: a plain `parallel` uses every core.

### `spawn`

**`spawn`** starts a thread that lives on its own, `spawn(physics_thread, inbox, outbox)`,
and gives back a handle that joins it (§22.11). It is a plain generic function whose
arguments are a pack (§8.7), so no macro writes it.

### The rule between calls that run at once

**A place one call writes is touched by no other call, and a place several calls only read
is frozen while they run.** A `&` beside a `&` is fine. A `&mut` beside anything that reaches
the same place is an error naming both calls (DZ0424).

```dz
struct World {
    pub positions: List<f32> = List<f32>()
    pub velocities: List<f32> = List<f32>()
}
fn physics(at: &mut List<f32>, by: &List<f32>) {}
fn render(at: &List<f32>) {}
let mut w = World{}
parallel {
    physics(&mut w.positions, &w.velocities)
    render(&w.positions)               // error[DZ0424]: `physics` writes `w.positions`, which `render` reads
}
```

The check reads each call's arguments, as §6.7 reads them for a call's kills:

- An argument crosses as `&T` only if `T` is `Share`, and as `&mut T` or by value only if `T`
  is `Send`. A method's receiver is an argument: `&mut self` is a `&mut`, and `&self` a `&`.
- A call writes what it is lent as `&mut`, and what is moved into it, which is gone before
  any call starts. A value copied into it is read.
- Two fields of one value are apart, and so are two elements whose indices are proven to
  differ, `cells[0]` and `cells[2]`. `cells[i]` and `cells[j]` may be one.
- A view (§6.7), a query included, may cross into a parallel loop or a `parallel` block,
  which wait for every call. It never crosses into `spawn`, which does not wait, so `spawn`'s
  arguments are values.
- A reference into a `#[thread_local]` static (§7.7) does not cross, nor is one looped over
  (DZ0441): it is to the copy of the thread that took it, which may write that by name
  meanwhile. Nor is one given to a function that gives that parameter to another thread, which
  the compiler finds from the bodies (T-0897). A copy of the value crosses, and code that names
  the static has its thread's own. (D-0187)
- A view taken by value writes what it views, unless that is `Share`. The exception: it only
  reads a type's part (§22.8) that nothing it holds can write.

Two systems that need the same data run one after the other, or read last frame's copy.

### Panics

**A panic on any thread ends the program**, as it does on the main thread (§9.8), with the
worker's message and location.

## 22.4 `Rc` across threads

There is no `Arc`. **`Rc<T>` and `Weak<T>` cross into a parallel loop and a `parallel`
block**, and are checked as one thread already checks them (§14.5).

**The value of every `Rc<T>` of one `T` and one birthplace is one place.** A birthplace is an
`Rc<T>(…)` in the program (§14.5). Calls that only read through `Rc<Texture>` run side by
side. A call that writes through an `Rc<Texture>` conflicts with every other call that
reaches one that may come from the same `Rc<Texture>(…)` (DZ0424). So two handles made apart
are written side by side:

```dz
let mut left = Rc<Counter>(Counter{ value: 1 })
let mut right = Rc<Counter>(Counter{ value: 2 })
if let &mut a = left {
    if let &mut b = right {
        parallel {
            increment(a)               // `left` and `right` hold two values
            increment(b)
        }
    }
}
```

See D-0164.

```dz
parallel {
    draw(&sprites)                     // reads through every sprite's `Rc<Texture>`
    draw_ui(&panels)                   // and so does this, beside it
    resize(&mut atlas)                 // writes through an `Rc<Atlas>`: apart from both
}
```

- **A handle crosses as its value does** (§22.2). Lent as `&`, an `Rc<T>`'s `T` must be
  `Share`, since every thread that reaches one may read it. Lent as `&mut` or given by value,
  `T` must be `Send` too, since the call may write the value, or drop it as its last owner, and
  still `Share`, since it may keep a clone of the handle (DZ0599). What holds one crosses the same way: a `List<Rc<Texture>>` as `Texture` does.
- **Only a body writes an `Rc`'s value.** A handle a call is lent as `&mut`, is given, or
  reaches through what it is lent is only read, unless the function writes through it, which
  the next rule finds. Replacing a handle writes the place that holds it, which the rule
  between calls already keeps apart. Dropping one, the last included, lowers a count that is
  atomic here, and the value goes only when no handle anywhere is left. So two calls lent
  worlds whose actors share `Rc<Breed>`s run side by side when neither writes a `Breed`. An
  `Rc<Button>` and an `Rc<UiElement>` may hold one value, so they meet too. (D-0165)
- **A call writes the value of every `Rc<T>` its function writes through**, however the
  function came by the handle. Lent one through `&`, it may clone it and write through the
  clone, or write through one it keeps in a `#[thread_local]` static. Which values each
  function writes is worked out from the bodies over the whole program, as §14.5 says: its
  callees, what it drops and the function values it is given included. Nothing is written in
  a signature for it. Two calls given `&sprites` that each write a `Texture` through a clone
  are refused side by side (DZ0424), as two given `&mut` that do it are. (D-0162)
- **A pass of a `parallel for` writes through no `Rc`** (DZ0430), itself or in a call. Any
  handle a pass reaches, one it made included, may hold the value another pass writes.
- **A pass may hold handles in the element it writes**, and replace or drop them. Two
  elements may hold one value, which no pass writes, by the rule above. (D-0165)
- **A pass reads no `Rc` whose value may hold what the passes write** (DZ0433). A loop over
  `bag.items`, where `bag` is an `Rc<Bag>`'s value, reads no other `Rc<Bag>` in its body.

**Atomic counts.** (D-0154) An `Rc<T>`'s counts are atomic when code running at
the same time may reach a `T`'s value, and plain integers otherwise. So a program pays for
atomics only on the handles its parallel code touches; the compiler sees the whole program
(§8.4).

- What a parallel loop's passes or a `parallel` block's calls reach is what they read and are
  given, followed through fields, type arguments, an `Rc`'s own value, and the structs that
  inherit a polymorphic one. A pass that reaches an `Rc<Scene>` may clone the scene's
  `Rc<Mesh>`, so both count with atomics.
- An `Rc<Button>` and an `Rc<UiElement>` share one count, so either reached makes both
  atomic.
- Parallel code in a generic body that reaches a type parameter makes every count atomic.
- `spawn` makes no count atomic, since it takes no `Rc`.
- Where nothing in an `if let` or `or` body can release the handle, no count is taken at all.

**`spawn` takes no `Rc` or `Weak`**, in any value it is given. Nothing waits for its thread,
so no scope lets the compiler see who writes when. A spawned thread shares through a channel,
a `Mutex<T>` or an atomic.

## 22.5 Statics and C: `#[main_thread]`

A static is reached by name, not through an argument, so §22.3's check cannot see it from a
call. **A function that touches a plain static, or calls C its recipe does not mark
thread-safe (§15.1), is written `#[main_thread]`**, and so is every function that calls one:

```dz
static FRAME_COUNT: u64 = 0

#[main_thread]
fn tick() { FRAME_COUNT += 1 }

#[main_thread]
fn draw_hud(hud: &Hud) { rl::DrawText(hud.title, 10, 10, 20, rl::WHITE) }
```

The attribute is held to the body as a `kills` clause is (§6.7). A body that needs it and
lacks it is an error (DZ0592), and so is one that has it and does not need it (DZ0593); `dz
fix` writes it. A body with a part this build leaves out, under an `#if` (§12.10), may have it and
not need it here, since the part may need it in the build that keeps it. An entry point (`on start`, a `#[test]`, a `#[bench]`) is on the main thread
already. A `#[main_thread]` function is never run by a parallel loop, a `parallel` block or
`spawn`. It becomes a value only of a function type written with it, `#[main_thread] fn(w:
&World)`.

**What needs no `#[main_thread]`:**

- a `const`;
- a `#[thread_local]` static, of which each thread has its own (§7.7), built when the thread first
  touches it and dropped when the thread ends. So its value may need nothing of the main thread:
  one whose initialiser does, or whose type has a `#[main_thread]` drop, is refused (DZ0592);
- a static whose type synchronises: a `Mutex`, an atomic or a `Once`;
- a static touched only inside `unsafe`, which vouches for it there, as for a `kills`
  clause. `std`'s heap is such a one, so allocating runs anywhere.

A plain `u64` is `Share`, but a static of one is written by assignment, never through `&`, so
it is the main thread's. Which types synchronise is `std`'s to say, with a trait of its own
that no program names.

**Where it is held:**

- **A call through a function value.** A call through a value of type `#[main_thread] fn(…)`
  is the main thread's, as a call by name is, inside `unsafe` too. Any function fits that type, and only one that
  runs anywhere fits a plain `fn(…)` (DZ0594).
- **A callback handed to C.** A C function pointer is not a `#[main_thread]` one, since the library may call
  it on a thread of its own, as miniaudio's audio thread calls its data callback. So a
  `#[main_thread]` function is refused where it is handed to C, unless the recipe's
  `same_thread` names the function that takes the callback, or the field or the global that
  holds it (§15.1, D-0151), which makes it a `#[main_thread] fn`. A global is C's to call as a
  field is: `c::on_tick = f` asks that `f` run anywhere, and `&mut c::on_tick` is refused
  (D-0260). A function pointer read from a global or a macro, a loader's, is Dazzle's to call,
  and is a `#[main_thread] unsafe fn`.
- **Traits and overrides.** A method that implements a trait's, or overrides a `virtual` one,
  may need the main thread only where the method it implements says `#[main_thread]`, since a
  call through the trait or the base may run anywhere (DZ0595). A `virtual` method and a
  trait's default body may say it without needing it, for what replaces them.
- **The handler of a library's event** runs on the main thread where it is lent `&mut` state, and needs no mark to
  touch a plain static. One that is lent the state as `&` may run on any thread, so it may need nothing of the
  main one (DZ0595, §3.1).
- **A `drop` may be `#[main_thread]`**, as one that gives back what a GPU or a window made
  must be. A value of such a type, or of anything holding one, must die on the main thread.
  It is neither `Send` nor `Share`, and a function that makes one, by a literal or a call, or
  takes one by value, is `#[main_thread]` itself. Lent by `&`, it is no one's to drop.
- **A generic is held at the types it is used with.** `fn churn<T>() { let x: T }` needs no main
  thread until `T` is a type that does, so what says it is the code that chose the type:
  `churn<Window>()` is called from a `#[main_thread]` function (DZ0592), is no call of parallel
  code (DZ0598), and is a value of a `#[main_thread] fn` type only, so `spawn(churn<Window>)` is
  refused (DZ0594). The generic itself says nothing. A method that an `impl` or an `override`
  gives at such a type is refused where the type is chosen (DZ0595).
- **A field's default** that is written runs wherever its struct is built, so it may need nothing of
  the main thread. A constructor that does is called from a function that is `#[main_thread]`.
- **A field with no default written**, whose type has a constructor of the main thread, is asked for
  where it is built at its default: `App{}`, `let app: App`, and a constructor that does not build it by an opening
  assignment (§6.2) need the main thread (DZ0592), and a `clone` may not do it (DZ0595). `App{ renderer: r }`
  builds no default, so any thread may write it.
- **A constructor** may be `#[main_thread]`, as a function may.

## 22.6 Placement

Where a parallel call's memory lives. **A region is grown only by the thread that opened
it**: its memory is that thread's (§14.6). So what another thread may grow is never in one. (D-0161)

- **The shared region.** What a parallel call is lent as `&mut`, and a container whose
  elements a pass of a `parallel for` is given as `&mut` and may grow, are in the shared
  region of the scope whose region they would be in. That is a second region of the scope,
  opened and ended with it, which any thread may grow, each allocation taking a lock.
- **The heap.** What a parallel call is given by value, and what it builds there, is placed as
  for code the compiler cannot see (§14.6): on the heap. So is a value `spawn` takes, since it
  outlives every region, and what a pass of a `parallel for` makes and keeps past the pass,
  outside a lent container.
- **The worker's regions.** Each worker has its own region stack, which only it grows. A pass
  places what it makes and drops in a region of its own there, opened as the pass starts and
  freed as it ends, as a pass of any loop does; and a function the pass calls places what it
  makes there too, as a function does on any thread. (T-0624)

A container that reaches a `parallel` call or a `parallel for` from further out, through a
parameter, is placed by a caller that cannot see the block. `lends` in the signature tells it
(§22.12), and it puts that container in its scope's shared region. Only a scope that lends
something has a shared region, so a program pays for threads only in what it gives them.

## 22.7 Closures in parallel code

A closure given to code that runs at the same time is checked as its captures would be.

A view closure (§7.8) captures by reference. Passed to code that runs at once, its captures
are checked as that code's arguments are (§22.3): a captured `&mut` crosses only into one
call, a captured `&` only if it is `Share`.

- **In a `parallel` block**, a closure given to a call, or called there itself, is each of its
  captures given to that call. Two calls whose closures both write `n`, or one writing it while another reads it,
  are refused as two calls writing `n` are (DZ0424).
- **In a `parallel for`**, a closure made in a pass that writes a place from outside the loop
  writes it on every pass, as the pass writing it itself would (DZ0430).
- **Anywhere one is given to another thread**, by a call in a `parallel` block, by a pass that uses
  one from outside the loop, or by a function that `lends` it (§22.12), what it captured to read is
  `Share` and what it captured to write is `Send` (DZ0599), and its body needs nothing of the main
  thread (DZ0598, §22.5).
- **Which closure it is must be known there.** It is followed through locals, fields and what
  `std`'s functions are given. One that another function of the program returned, or put in a value
  it was lent, is refused (DZ0599): only that function's body says what it captured.

```dz error=DZ0424
fn run(f: view fn()) {
    f()
}

on start() {
    let mut n = 0
    parallel {
        run(fn() { n += 1 })
        run(fn() { n += 2 })     // error[DZ0424]: both calls write `n`
    }
}
```

```dz error=DZ0430
fn run(f: view fn()) {
    f()
}

on start() {
    let mut n = 0
    let limit = 10
    let under = fn() -> bool { return n < limit }
    parallel for _i in 0..100 {
        let _u = under()         // fine: `under` only reads
        run(fn() { n += 1 })     // error[DZ0430]: every pass writes `n`
    }
}
```

**A closure bound once to a local**, `let f = fn() { … }`, is checked as the closure itself
is. Any other closure's type does not say whether it writes what it captures: a `view fn`
parameter, say, or a value holding one, as a view struct may. Given to code that runs at
once, by `&` too, or called there, such a value is taken to write everything it views. So two calls of a
`parallel` block may not both be given one that reaches the same place, a pass of a `parallel
for` may not use one from outside the loop, and a function that gives its own `view fn`
parameter to such code says `lends` for it (§22.12).

## 22.8 Queries keyed by type

See D-0096 and D-0124.

An ECS keeps one storage per component type in one map, and a query holds several of them.
To the ties check (§6.7) the map would be one place, so two systems on different components
would always conflict. A library writes a query from the pieces below. None of it is in
`std` but the `TypeMap`.

- **A tie per type**, `tie @[T] = m_sets[T]`, over a map `std` promises keeps each type's
  storage apart: its `TypeMap`. `self@[Position]` and `self@[Sprite]` are apart. In a generic
  body, two parameters' parts may be one type's, and count as overlapping. A path may go on
  into a part, which is a value of its type: `self@[SparseSet<Health>]@items`.
- **One tie per type of a pack**: `in self@[..SparseSet<A::Component>]` ties the result to
  each of them.
- **A query over a pack** (§8.7), asked as `world.query<&mut Position, &Velocity>()`. `&T`
  and `&mut T` implement a trait of the library's (§7.6), which says what each becomes: a
  view holding a `&` of the component's storage, or a `&mut` of it.
- **`ref` type parameters**, for a body that takes either a `&T` or a `&mut T`. `ref A` takes
  those and only those, is a `view` parameter (§6.7), and `A::Target` is what it points at.

```dz sketch
view struct Query<view ..A: Access> { pools: (..A::Pool) … }

pub fn query<view ..A: Access>(&mut self) -> Query<..A> in self@[..SparseSet<A::Component>] {
    …
    let mut query = Query<..A>{ pools: (..A::wrap(self.pool_mut<A::Component>()),) }
    …
}

fn physics(q: Query<&mut Position, &Velocity>) {
    for _, &mut p, &v in q { p.x += v.x }
}
```

**What is said of one type's part is held to that part.** A body whose signature names
`self@[T]`, in an `in` or a `kills`, returns and ends memory of `T`'s part and no other: not
another type's, not `U`'s, not any element of a container. Callers keep two types' parts
apart on the strength of it (DZ0414, DZ0415). Only a `TypeMap`'s storage, or a part reached
through one, can be returned under such a path. And one `tie` names memory in one type's
part, or in none: two types' parts are not one span of validity (DZ0562).

**What a query writes is what it can write.** A view passed by value to a parallel call only
reads a type's part where nothing it holds reaches that type mutably, and nothing it holds
mutably may contain it or be contained by it. Otherwise it writes the part.

- A struct with a `virtual` method, a trait's value and a `TypeMap` may contain anything.
- A `&` field only reads (§5.2). So `Query<&mut Position, &Velocity>` writes the positions
  and reads the velocities, and a second system may read the velocities beside it.
- What cannot be followed, such as a type that erases what it holds or a raw pointer of the
  library's own, counts as a write.

`examples/ecs` is such a library.

## 22.9 Atomics

**`Atomic<T>`** is a value several threads may read and write at once (D-0113). `T` is
`bool` or an integer type, and nothing else can be made one.

```dz
static NEXT_ID: Atomic<u32> = Atomic<u32>(0)

fn new_id() -> u32 {
    return NEXT_ID.add(1)
}
```

Every operation takes `&self`, since writing through a shared reference is what the type is
for:

| Operation | What it does | Returns |
|---|---|---|
| `load()` | reads the value | the value |
| `store(v)` | replaces the value | nothing |
| `swap(v)` | replaces the value | the value it had |
| `compare_exchange(expected, v)` | stores `v` if the value is `expected` | the value it found, so it stored exactly when that equals `expected` |
| `add(n)`, `sub(n)` | integers only; wrap on overflow | the value it had |

Every operation is **sequentially consistent**: all threads see all atomic operations in one
order. Weaker orderings are not in the language yet.

An `Atomic` is not plain data (§6.3), so using one by value moves it: two copies would be two
separate counters. `clone` makes a new one from a single read. A `static` of one may start as
`Atomic<T>(c)` for a constant `c` (§7.7).

## 22.10 `Mutex<T>`

**`Mutex<T>`** owns a value that one thread at a time may reach (D-0114).
`lock()` waits for its turn and returns a **`MutexGuard<T>`**. Dropping the guard releases the
lock.

```dz
static SCORE: Mutex<i32> = Mutex<i32>(0)

fn add(points: i32) {
    let mut held = SCORE.lock()
    let score = held.get_mut()
    score += points
}                                   // unlocked here
```

`get()` gives the value as `&T`, and `get_mut()` as `&mut T`. Each is **tied to the guard**,
so it cannot be used once the guard is dropped, moved or assigned over. A guard that was not
kept gives out nothing that outlives its statement: `m.lock().get()` bound to a name is
`DZ0407`.

A guard is a view (§6.7). It lives in a local, a parameter or a result, never in a field or a
container, and its mutex cannot be moved or dropped while it exists. A `Mutex` is not plain
data, so it is never copied. A `static` of one may start as `Mutex<T>(v)`, for any `v` a
static may start as (§7.7).

There is **no poisoned state**, since a panic on any thread ends the program (§22.3). A mutex
is **not reentrant**: locking one the thread already holds waits forever.

## 22.11 Starting a thread

**`spawn(entry, args…)`** runs `entry(args…)` on a new thread and returns a **`Thread`**, the
handle that joins it (D-0117). Its arguments are a pack (§8.7, D-0121): any number,
each of its own type, `fn spawn<..A: Send>(entry: fn(..A), args: ..A) -> Thread`.

```dz
fn sum_range(first: u32, last: u32) { … }

let mut t = spawn(sum_range, 0, 100)
t.join()
```

- The arguments move to the thread, into an allocation on the heap that the thread frees as
  it starts (§22.6).
- `join()` waits for the thread to finish, and everything it wrote is then visible. Joining
  again does nothing.
- A `Thread` dropped without being joined **detaches**: the thread runs on, and ends with the
  program. The program's statics are then not dropped (§7.7).
- `entry` may kill what its thread's own `#[thread_local]` statics own (§7.7), and says so in its
  `kills` clause; who calls `spawn` does not (§6.7, D-0275).
- A thread returns nothing. It shares through an atomic (§22.9) or a `Mutex<T>` (§22.10).

What crosses is checked, so a program with no `unsafe` that starts threads has no data
race. Every argument is `Send`, so it holds no `Rc`, view or raw pointer (§22.2). `entry` is a
plain `fn(..A)`, which a `#[main_thread]` function is not (§22.5). What the arguments hold is
placed on the heap, never in a region of the code that started the thread (§22.6).

## 22.12 Lending to a block: `lends`

A function whose body gives a parameter to a `parallel` block or a `parallel for`, to be
written there, says so in its signature with `lends` (D-0119).

Where memory lives is decided by the function that makes it. It puts the memory in its
region, used by one thread at a time, unless it knows two threads may grow it at once
(§14.6). A container made in a function with a `parallel` block, and given to its calls, is
placed seeing the block. One made further up and handed down as a parameter is not, so the
function that gives it to a block says so:

```dz
fn frame(w: &mut World) kills w.positions@items, w.velocities@items lends w {
    parallel {
        fill(&mut w.positions, 3000)
        fill(&mut w.velocities, 2000)
    }
}

fn game_loop(w: &mut World) kills w.positions@items, w.velocities@items lends w {
    frame(w)                        // passes `w` on to a function that lends it
}

on start() {
    let mut w = World{ … }          // in main's shared region: `game_loop` lends what it is given
    game_loop(&mut w)
}
```

- **`lends p`** says that some call in a `parallel` block, or a pass of a `parallel for`,
  writes what `p` reaches, and may grow it. That is: written through `&mut`, a `&mut self`
  receiver or a view, or an element of it given to each pass as `&mut`, directly or through a
  function that `lends` it in turn. A caller puts what it gives there in its scope's shared
  region (§22.6), where the function may grow it, which its `kills` clause says. Where the
  value would not be in a region at all, a result or a home, it goes on the heap. (D-0161)
- **A caller gives nothing else that reaches it** (DZ0434). The function is checked once,
  with its parameters taken as separate, so `both(&mut xs, &xs)` would have another thread
  write `xs` while the function reads it. Refused: the same value twice, a value beside a
  struct it is a field of, two elements that may be one, and the value inside an `Rc` beside
  an `Rc` that may hold it (§14.5). Allowed: two values, two fields, and two elements whose
  indices differ. A `kills` clause keeps its argument apart the same way (§6.7).
- **It names whole parameters** the function can change its caller's memory through: a
  `&mut` or `^mut` one, `self` for `&mut self`, or a view taken by value
  (DZ0427). What is lent as `&` is only read, and what is given by value is the function's
  own.
- **It is held to the body**, as `kills` is. A body that lends a parameter its clause leaves
  out is an error (DZ0425), and so is a clause naming one the body never lends (DZ0426); `dz
  fix` writes it. A body with a part this build leaves out, under an `#if`, may name one it does not
  lend here, as with `#[main_thread]` (§22.5). Whatever is written counts, an `i32` too, since the clause is also what
  keeps callers from giving it twice.
- **A function type says it too**, `fn(w: &mut World) kills w lends w`, with more than one
  name parenthesised, as `kills` is there (§6.7). A function fits a type that lends at least
  what it does, parameter by position, so one that lends nothing fits any. One that lends more
  than the type says is refused (DZ0428). A call through a value reads the type's `lends` as
  a call by name reads the function's: the same values go to a shared region, the same
  arguments are kept apart, and the caller's clause says so. A pointer to a C function lends
  nothing. (D-0129)
- **An implementation of a trait method, or an override,** lends only what the method it
  implements says (DZ0429).

So a list of systems can hold one that splits its loop:

```dz
fn movement(w: &mut World) kills w.bodies[*].trail@items lends w {
    parallel for &mut b in w.bodies { … }
}

let mut systems = List<fn(w: &mut World) kills w lends w>()
systems.push(movement)
systems.push(naming)                // lends nothing, and fits
```

The clause changes where memory lives and which calls a program may write, never what a
running program does (§14.6). It is what lets a region be grown by one thread only, and two
threads never write what a third reads, so nothing is locked or checked at run time
(§22.6).

## 22.13 `Once<T>`

**`Once<T>`** is a value built the first time it is asked for, by whichever thread asks
first, and read by every thread after (D-0152). It is made from the function that
builds it, a `fn() -> T`, so a `static` may start as one, and the value is never missing:

```dz
static SQUARES: Once<List<i32>> = Once<List<i32>>(squares)

fn squares() -> List<i32> {
    let mut xs = List<i32>()
    for i in 0..10 {
        xs.push(i * i)
    }
    return xs
}

fn square(i: usize) -> i32 {
    return SQUARES.get()[i]
}
```

- **`get()`** gives the value as `&T`, tied to the `Once`. The first call on any thread runs
  the function. A thread that calls it meanwhile waits for that one, and every later call
  reads what it built, taking no lock.
- **Nothing sets it**, so nothing can set it twice. A value that must be filled in from
  outside, from `on start` say, belongs in a `Mutex<T?>`.
- The function reaching its own `Once` **waits forever**, as a mutex locked twice does.
- A `Once<T>` is `Share` and `Send` when `T` is both, since one thread builds the value and
  every thread reads it. A `static` of one needs no `#[main_thread]` (§22.5). It is not plain
  data, and dropping it drops the value, if it was built.

## 22.14 Channels

A **channel** carries values from any number of threads to one, in the order each sender
sent them (D-0152). `channel<T>()` makes its two ends, a **`Sender<T>`** and a
**`Receiver<T>`**:

```dz
fn produce(out: Sender<i32>, from: i32) {
    for i in from..from + 3 {
        out.send(i)
    }
}

on start() {
    let (tx, rx) = channel<i32>()
    let mut worker = spawn(produce, tx.clone(), 10)
    produce(tx, 0)
    let mut total = 0
    loop {
        let n = rx.recv() or break
        total += n
    }
    worker.join()
    println!("{}", total)              // 36
}
```

- **`send(v)`** queues `v` and never waits: a channel is unbounded. It gives `false`, and
  drops `v`, once the receiver is gone, so a thread that sends knows to stop.
- **`clone()`** makes another sender. A `spawn`ed thread is given one of its own, as it can
  borrow nothing (§22.11).
- **`recv()`** waits for the next value and gives a `T?`. It gives `none` once every sender is
  gone and nothing is left, which is how a receiver knows sending is over. **`try_recv()`**
  does not wait, and gives `none` when nothing is there now.
- A `Sender<T>` is `Send` and `Share`, and a `Receiver<T>` is `Send`, when `T` is `Send`.
  Neither holds an `Rc`, which `spawn` refuses (§22.4).
- What no one received is dropped when the `Receiver` is, though senders are left (D-0274). So a
  request that carries the `Sender` of its answer is never kept by a thread that has ended: that
  `Sender` goes with it, and whoever waits for the answer gets `none`.

Not built: a bounded channel, whose `send` waits when it is full, and one with several
receivers. Either can be added beside this one.
