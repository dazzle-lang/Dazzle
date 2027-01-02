# 14. Memory and allocators

**No program names an allocator.** The compiler decides where each value's memory comes
from: the region of the scope the value lives in, the place a caller wants a result, or the
heap (§14.6). Ties check every reference into that memory (§6.7), so no choice can leave a
reference dangling. (D-0091)

The allocators are the standard library's own. `std`'s containers take memory from them in
`unsafe` code, through the `Allocator` trait below. A program sees what the compiler chose,
since the editor and `dz placements` show it (§14.6), and never writes it. A program that
wants raw memory takes it from C.

### What a program cannot name

**The `Allocator` trait and every allocator are `std`'s alone.** A program that names
`Allocator` or `Allocators` cannot find them (`DZ0301`), and one that reads `#placement`
(§12.7) is refused (`DZ0917`). The compiler places a program's values, `std`'s containers
among them, and ties check every reference into them. An allocator a program held, and
freed into itself, would get around both. (D-0047, D-0091)

```dz error=DZ0301
on start() {
    let heap = Allocators::Global     // error[DZ0301]: the allocators are `std`'s
}
```

### Raw memory comes from C

**The language has no `alloc` or `free` of its own.** Underneath `std`'s heap is the C heap:
the standard library imports `stdlib.h` as a C library of its own (§15.1) and calls its
`malloc` and `free`, panicking when `malloc` returns null (§9.8). Nothing outside `std` can
name that import. **A program that wants raw memory imports `stdlib.h` with a recipe of its
own** and calls `malloc` and `free` in `unsafe`, as `examples/ownership` does:

```toml
[dependencies]
c = { cpp = "cstdlib" }

[cpp.libs.cstdlib]
import      = ["stdlib.h"]
thread_safe = ["malloc", "free"]
```

See D-0084.

### The `Allocator` trait

This is the trait `std`'s containers allocate through, and `std`'s alone. A container stores
the allocator it was placed in, which it reads as `#placement` (§12.7, §14.6), and takes its
memory from that one.

```dz
pub(module) trait Allocator {
    fn alloc(&mut self, size: usize, align: usize, loc: SourceLocation = #location) -> ^mut u8 in self@*
    fn realloc(&mut self, p: ^mut u8, old_size: usize, new_size: usize, align: usize,
               loc: SourceLocation = #location) -> ^mut u8 in (self@*, p@*)
    fn free(&mut self, p: ^mut u8, size: usize, align: usize, loc: SourceLocation = #location)

    // whether what it hands out is released when a scope ends: a region
    fn scoped(&self) -> bool { return false }
    // grow or shrink the block at `p` without moving it, when it can
    fn resize_in_place(&mut self, p: ^mut u8, old_size: usize, new_size: usize, align: usize) -> bool {
        return false
    }
}

pub struct List<T> {
    m_allocator: ^mut Allocator = Allocators::Global

    pub List(capacity: usize = 0, loc: SourceLocation = #location) {
        m_allocator = unsafe { #placement }   // where the compiler put this list
        ...
    }
}
```

- **`&mut self`**: an arena changes on every allocation. (D-0047)
- **Sized free**: `free` is told the size and alignment the allocation was made with, so an
  allocator needs no header to remember them, and tracking can check them.
- **`loc`** is the caller's location (§12.7). A container forwards the one it was given, so a
  report names the line that built the container rather than the container's own code.
- **`scoped`** says whether what the allocator hands out is released when a scope ends, as
  a region's is, rather than when it is freed.
- **`resize_in_place`** says whether the block was resized where it is; on `false` nothing
  has changed. A region can resize its last allocation by moving its bump. It never copies,
  so it is how a `List` of values that cannot move as bytes (§14.3) grows in a region without
  moving them.
- **`^mut Allocator` is one word.** It is a trait pointer (§7.6), which is what lets one
  `List<f32>` work with any allocator. Unlike other traits' pointers it is the allocator's
  address alone: each allocator keeps the table of its functions as a hidden first field.
  So a container pays one word for its allocator: a `List` is 32 bytes on a 64-bit target,
  and a `String` 24. Only a plain struct of the implementation's own module, with no type
  parameters, no base and no `virtual` method, may implement `Allocator` (`DZ0587`). (D-0103)

## 14.1 Why the compiler chooses, rather than a parameter

This section says why the compiler, not the caller, decides where memory comes from.

**A caller's choice is unchecked.** Odin passes the allocator as a parameter: a procedure
that allocates takes `allocator := context.allocator`, defaulting to the allocator in the
implicit `context` every procedure receives, which a scope can change for everything it
calls. An explicit parameter defaulting to the heap has the same shape without the context:
`List(8)` reads cleanly, and `List(8, &frame_arena)` is there when needed. Either way the
choice is the caller's, and nothing checks it: a value built in a frame arena and kept past
the arena's `reset()` dangles.

**In Dazzle the compiler chooses, and ties make every choice safe** (§6.7). Principle 1
(§1) is kept by showing the choice instead of writing it: the editor marks each allocation
with where it went, and `dz placements` lists them (§14.6).

## 14.2 Standard allocators

This section describes the allocators `std` places values in, the tools that check them,
and `std`'s containers.

`std` has two kinds of allocator, both its own: the **heap**, where the compiler puts what it
cannot put elsewhere, and the **regions and arenas** it places the rest in (§14.6). No
program names either.

- **The heap** is `malloc` and `free`, with nothing of its own in front of them: the C heap is
  already a good general-purpose allocator, and the platform's tools understand it. An
  alignment stricter than the C heap guarantees is over-allocated, with the heap's own
  pointer kept just before the one handed out.
- **A region** belongs to a scope. An allocation in it is a pointer bump in memory its thread
  holds, and the whole region is released in one step when the scope ends. Where a thread's
  regions take that memory from changes nothing a program does; `docs/memory.md` describes
  it.
- **A shared region** is a region of a scope that any thread may grow, for what another
  thread may grow (§14.6, §22.6). Its memory is the heap's.
- **An owner arena** belongs to a container and holds what the container holds, released
  all at once when the container is cleared (§14.6).

What a frame builds and drops needs no arena of the program's own. The compiler puts it in
the region of the function that builds it, released when that function returns (§14.6):

```dz
fn update(&mut self, dt: f32) {
    let visible = self.cull(&camera)    // in `update`'s region: freed at its end, no bookkeeping
    for &e in visible { e.draw(&mut self.batch) }
}
```

### Memory tracking

**Memory tracking** is off unless a build turns it on, with `dz run --track-memory` or
`[build] track_memory = true` in the root manifest. It costs nothing when off: it is the
standard library's `TRACK_MEMORY` flag (§12.10), and the tracker does not exist without it.
With it:

- every allocation from the heap is recorded with its size, alignment and `loc`;
- **a leak**, an allocation still live when the program ends, is reported with the line
  that allocated it;
- **a double free** panics, naming where it was allocated and where it was first freed;
- **a free the allocator never handed out** panics, a region's pointer freed into the heap
  among them;
- **a free whose size or alignment differs** from the allocation panics;
- **what is freed is poisoned** with `0xDD`, and so is all a region held when it ends, so a
  stale read shows.

The last three are mistakes only `std`'s own `unsafe` code can make, since no program frees
into an allocator. A program's mistakes with C's `malloc` are the sanitizers' to find.

### Checking `std`'s trusted clauses

`std`'s containers write their `kills` clauses by hand over `unsafe` code, and the ties
checker (§6.7) trusts them. Two checks test those clauses at run time.

- **A debug build** tests the half that costs nothing. A function whose clause leaves a
  `&mut` input's pointer tie out (`@items`) traps if the pointer changed by the time it
  returns: `` `List::push` killed `self@items`, which its clause does not name ``.
- **`[build] check_trusted = true`** adds the other half, for test runs. On entry it finds
  every tracked block the input's elements own, by following the words that point at a live
  block's start. On return it traps if one of them was freed or handed out again, unless the
  clause kills `[*]`. Each allocation is numbered, so a block freed and reused at the same
  address is not taken for the same one. It walks every element on every call and turns
  tracking on, so it is for tests, not for builds a person plays.

### Containers

**`List<T>`** is the growable array, in `std`. Its parameter is `view T`, so a list of
words split from a line, `List<&str>`, is a list too, and a view itself, kept in a local
(§6.7); so are `Deque`, `HashMap`, `HashSet` and `SlotMap`. `List<i32>()` is empty and
allocates nothing; `List<T>(capacity)` has room for `capacity` elements. It doubles when it grows;
`push`, `pop` (a `T?`), `insert_at`, `remove_at`, `swap_remove_at`, `remove_range(from, to)`, `clear`,
`truncate`, `resize` (new elements at their defaults), `reserve`, `shrink_to_fit`, `len`,
`capacity`, `is_empty`; `retain(keep)` keeps the elements a `view fn(&T) -> bool` says yes to,
in order, and drops the rest, `xs.retain(fn(x) { return x.id != id })` (below); `append(&mut other)` moves `other`'s elements onto the end;
`reverse`; `b[i]` reads and writes, checked against the length, and `get(i)` and
`get_mut(i)` are a `(&T)?` and a `(&mut T)?`, `none` past the end; `b[a..b]` views a part,
checked, and `slice(a, b)` and `slice_mut(a, b)` are a `(&[]T)?`, `none` where it would
panic (§5.3);
`as_slice()` and `as_mut_slice()` view the elements; `first()`, `last()`, `first_mut()` and
`last_mut()` are a `(&T)?`, `none` when the list is empty, as a map's lookup is (§9.1).

**A collection is made with its first values** in two ways, for a `List`, a `Deque`, a `HashSet`, a
`HashMap` and a `BinaryHeap` (D-0278):

```dz
let xs = List([1, 2, 3])                                        // a List<i32>
let seen = HashSet(["red", "blue"])
let mut prices = HashMap(["sword": 10, "bow": 7])

let ys: List<f32> = [1, 2.5]                                    // by the type asked for
let ages: HashMap<String, i32> = [String("ann"): 30]
struct Shop { pub sizes: List<i32> = [38, 40, 42] }
```

- **An array literal is the collection its place asks for**: a `let` with a type, a field, a
  parameter, what a function returns, an element of another literal. Asked for nothing it is an array,
  as ever (§5.3), and `List([…])` is how a list is asked for there. `[]` is an empty one.
- **A map's entry is `key: value`**, or the pair `(key, value)`. An entry where no map is wanted, and a
  value alone where one is, are `DZ0501`.
- **Each element is given to it in the order written**, as `push`, `insert` or `push_back` takes one:
  it moves in, so it need not be `Clone`, and it is held to the element's type as an argument is. So
  a key given twice has the last value. It allocates once, for all of them.
- `List([1, 2])` takes its type from the one wanted, then from the elements, or it is written,
  `List<u8>([1, 2])`. `List(16)` is still an empty one with room for 16.

A container asked for more bytes than half the address space, by its constructor, `reserve`,
`resize` or a `String`'s `repeat`, panics with "capacity overflow" at the line that asked. A
negative count cast to `usize` always is such a number, since the cast wraps (§5.1): `List<i32>(n
as usize)` with an `n` of -100 panics.

A list is cloneable when `T` is, and move-only otherwise (§6.3). A clone copies the elements
into a new allocation, wherever the clone is placed (§14.6). Every call that may allocate
takes `loc = #location`, so tracking names the line that pushed. So does every call that
panics on a position it was given, as `b[i]` does (§11.2): `insert_at`, `remove_at`,
`swap_remove_at`, `remove_range`, `swap` and `insert_slice_at` on a list, `key_at`,
`value_at` and `value_at_mut` on a `HashMap`, `key_at` on a `SlotMap` and `row` on a `Mat4`
panic naming the line that called them, not a line in `std`.

**A method that takes a position ends in `_at`**, where a method of the same verb takes a key
or a value: `xs.remove_at(i)` on a list panics when there is no element `i`, as `xs[i]`
does, and `m.remove(&k)` on a map gives `none` when there is no key `k`. So `List`'s and
`String`'s `insert_at`, `remove_at`, `swap_remove_at`, `insert_slice_at` and
`insert_str_at`, beside the maps' and sets' `insert` and `remove`. The old names are
`DZ0520`, and `dz fix` renames them.

What needs more of the element than the list does is a trait implemented for `List<T>`
with that bound, since a method cannot require more of `T` than its type does — as `sort`
is (§14.4). **`Search<T>`**, for an `Eq` element, a slice's too: `contains(&v)`, and `index_of(&v)`, a
`usize?`. **`Extend<T>`**, for a `Clone` one: `extend(xs)` and `insert_slice_at(i, xs)` copy a
slice in, and `fill(v)` overwrites every element. The first two grow the list, `kills
self@items` as `push` does, so a view of an element ends there and a slice of the list
itself is refused (`DZ0413`), which growing would free mid-copy; `fill` `kills self[*]`,
ending a view into what an element owned (§6.7). A list of `Eq` elements is `Eq`, and of
`Hash` elements `Hash`, so a list can key a map. (D-0081)

**`String`** is owned UTF-8 text, in `std`. `String("x")` or `String::from("x")` copy a
`&str`. It has `push_str`, `push` (a `char`, encoded), `insert_at(at, c)`, `insert_str_at(at, s)`,
`remove_at(at)` (the character there), `clear`, `reserve`, `byte_len` and `len()` (bytes and
characters, §5.3), `capacity` and `is_empty`. `as_str()` borrows the text, and `as_cstr()`
borrows it as a C string, since the bytes are always followed by a zero. `==` compares
text, and a clone copies it. `format!("…", args)` builds one from a format string (§12.9).

**Short text is kept inside the `String`**, allocating nothing, as `std::string` keeps
it: up to 15 bytes on a 64-bit target, where a `String` is three words, 24 bytes, and up to 7
on a 32-bit one, the web among them, where it is four words, 16 bytes. Longer text is where
the compiler places the string (§14.6). Short text moves with its `String`, so a view of it
dies when the string moves, and when a list holding it grows, sorts or swaps (§6.7).
(D-0095)

**`HashMap<K: Hash + Eq, V>`** maps keys to values, in `std`. `HashMap<K, V>()` is
empty and allocates nothing; `HashMap<K, V>(capacity)` has room for `capacity` entries.

- `insert(k, v)` adds or replaces, dropping a replaced value; `replace(k, v)` returns it as
  a `V?` instead.
- A lookup takes the key by reference and follows §9.1: `get(&k)` is a `(&V)?` and
  `get_mut(&k)` a `(&mut V)?`, `none` when the key is absent, so `let hp = health.get(&id)
  or return`. `remove(&k)` returns the value as a `V?`.
- `contains`, `len`, `is_empty`, `capacity`, `clear` and `reserve`.
- `get_or_insert(k, default)` is the value for `k` as a `&mut V`, after adding `default`
  when `k` was not there: counting in one lookup.
- `retain(keep)` drops the entries a `view fn(&K, &mut V) -> bool` says no to, asking each once.
- A loop visits every entry: `for k, &v in m`, or `for k, &mut v in m` to change the values
  (§10.4), the keys staying read-only. `keys()`, `values()` and `values_mut()` visit one
  side. By slot works too: `for s in 0..m.slot_count()` with `m.key_at(s)`, `m.value_at(s)`
  or `m.value_at_mut(s)`, each `none` for an empty slot. The order is the table's, which is
  no particular one.

Two maps are `==` when they have the same keys with equal values, in whatever order.

A map is cloneable when `K` and `V` both are, and move-only otherwise. It is a SwissTable: a
control byte per slot holds seven bits of the hash of the entry there, a lookup compares
eight of them at once and a key only where they match, and the table doubles at seven
eighths full. Removal may leave a marker that later probes pass, cleared when the table is
next rebuilt.

A map with `String` keys is also looked up by `&str`, with no `String` built to do it:
**`StrKeys<V>`**, implemented for `HashMap<String, V>` alone, gives `get_str`,
`get_mut_str`, `contains_str` and `remove_str`. A `String` hashes as its text, so the
`&str` finds the entry its `String` would.

```dz
let n = counts.get_or_insert(word, 0)
n += 1
let tex = textures.get_str(name) or return
```

**`HashSet<T: Hash + Eq>`** holds each value once, in `std`, on the same table as a
`HashMap`: `HashSet<T>(capacity)`, `insert(v)` (whether `v` was new — when it
was not, the set is unchanged and `v` dropped), `contains(&v)`, `remove(&v)` (whether it was
there), `retain(keep)` by a `view fn(&T) -> bool`, `clear`, `reserve`, `len`, `is_empty`, `capacity`, and `for &v in set`. A
`HashSet<String>` also answers `contains_str` and `remove_str` (**`StrSet`**).
`a.intersect_with(&b)` keeps what `b` has too, `a.difference_with(&b)` takes out what it has,
and `a.union_with(&b)`, for a cloneable `T`, adds a copy of what it has (**`Union`**), as a
`BitSet`'s methods of those names do. `a.is_subset_of(&b)` is whether `b` has all of `a`, and
`a == b` whether each has all of the other. It is cloneable when `T` is, and move-only
otherwise. (D-0081)

**`BinaryHeap<T: Ord>`** is a priority queue, in `std`. `pop()` takes out the **largest**
element as a `T?`, as C++'s `priority_queue` and Rust's `BinaryHeap` do, and `peek()` is a
`(&T)?` to it, `none` when the heap is empty. It is built by `BinaryHeap<T>(capacity)`, or
by `BinaryHeap<T>(items)` from a `List<T>` in place, and has `push(v)`, `len`, `is_empty`,
`capacity`, `clear`, `reserve`, and `as_slice()`, the elements in the heap's own order, which
`for &e in heap` goes over.
Equal elements come out in no particular order. It is cloneable when `T` is, and move-only
otherwise.

For the smallest first, each element goes in a **`Reverse<T: Ord>`**, whose one field,
`value`, it orders the other way round: `BinaryHeap<Reverse<Node>>`, with
`Reverse<Node>{ value: n }` pushed and `.value` read from what `pop` gives. A `Reverse` is
plain data when `T` is, and cloneable when `T` is. (D-0098)

```dz
let mut open = BinaryHeap<Reverse<Node>>()
open.push(Reverse<Node>{ value: start })
let node = (open.pop() or return).value      // the smallest
```

**`Deque<T>`** is a double-ended queue, in `std`: a growable ring buffer, so taking from
the front costs what taking from the back does, where a `List` moves every element.

- `Deque<T>(capacity)`; `push_back(v)` and `push_front(v)`; `pop_back()` and `pop_front()`,
  each a `T?`.
- `front()` and `back()`, each a `(&T)?`, and `front_mut()` and `back_mut()`, a
  `(&mut T)?`, `none` when the queue is empty (§9.1).
- `d[i]`, the `i`th element from the front, checked against the length, and `get(i)` and
  `get_mut(i)`, a `(&T)?` and a `(&mut T)?`, `none` past the end.
- `len`, `is_empty`, `capacity`, `clear`, `reserve`, `truncate(n)`, `retain(keep)` by a
  `view fn(&T) -> bool`, and `for &v in d` and `for &mut v in d`, front to back.
- `contains(&v)` and `index_of(&v)`, and `a == b`, the same elements in the same order, for a
  `T` that is `Eq`.

Its elements wrap round its buffer, which `tie [*] = m_data[*]` already covers, since `[*]`
on a pointer field names the whole array (§6.7). It is cloneable when `T` is, and move-only
otherwise; a clone's elements start at the front of its own buffer.

```dz
let mut frontier = Deque<Cell>()
frontier.push_back(start)
loop {                                             // a breadth-first search
    let c = frontier.pop_front() or break
    ...
}
```

**`BitSet`** is a set of small non-negative integers, one bit each, in `std`: bit `n` is a
bit of word `n / 64` of a `List<u64>`, which grows to hold the largest integer inserted.

- `BitSet(capacity)`; `insert(n)` (whether `n` was new), `remove(n)` (whether it was
  there) and `contains(n)`, all taking a `usize`.
- `len` (a population count), `is_empty`, `capacity`, `clear`, `reserve`.
- `union_with(&other)`, `intersect_with(&other)` and `difference_with(&other)`, on sets of
  any two lengths.
- `==`, which compares the integers held, not how far each set has grown.
- `for n in set`, the integers in increasing order.

It is cloneable. Its counts come from three methods every **integer** has, with Rust's
names: `count_ones()`, `trailing_zeros()` and `leading_zeros()`, each a `u32`, counted on the
bits of the type's own width. So `(-1 as i8).count_ones()` is 8, and the two counts of zeros
of `0` are the width.

```dz
let mut visited = BitSet(width * height)
visited.insert(cell)
if !visited.contains(next) { ... }
```

**`SlotMap<T>`** holds values that are added and removed in any order and named by a
**`Key<T>`**, in `std`. It is what to use where a struct would keep a reference to
something it does not own, such as an entity, a node or a connection, which a field cannot
be (D-0003).

- `insert(v)` returns the value's key.
- `get(k)` is a `(&T)?` and `get_mut(k)` a `(&mut T)?`, `none` once the value is removed
  (§9.1), so `let e = enemies.get(target) or return`. `remove(k)` returns the value as a
  `T?`.
- `contains`, `len`, `is_empty`, `capacity`, `clear`, `reserve`.
- `retain(keep)` drops the values a `view fn(Key<T>, &mut T) -> bool` says no to, asking each
  once.
- `for k, &v in m` and `for k, &mut v in m` visit every value with its key. `values()` and
  `values_mut()` are the values alone as a slice, and `key_at(i)` is the key of
  `values()[i]`.

The values sit together in one array in no particular order: removing one moves the last
into its place, which no key notices. A map is cloneable when `T` is, and move-only
otherwise; a clone's keys are the original's.

A `Key<T>` is a slot index and that slot's version: eight bytes of plain data (§6.3), `Eq`,
`Hash` and `Format` (`3v1`), so it can be kept in a field, key a `HashMap` and be written to
a file. It owns nothing. Removing a value moves its slot's version on, so every key to it
reads as absent from then on. That holds after the slot holds a new value too, until the
version comes round again, after 2³¹ reuses of that one slot. `T` is checked: a
`Key<Enemy>` is not a `Key<Bullet>`. `Key<T>()` is the null key, which no map holds, and
`is_null()` asks for it; `Key<T>(index, version)` rebuilds a key from what `index()` and
`version()` read. (D-0083)

```dz
struct Turret {
    pub target: Key<Enemy> = Key<Enemy>()
}

fn fire(t: &Turret, enemies: &mut SlotMap<Enemy>) {
    let e = enemies.get_mut(t.target) or return     // gone: dead, or never set
    e.hp -= 10
}
```

**`Hash`** is the `std` trait a key needs: `fn hash(&self) -> u64`, equal values hashing
equally. Integers, `bool`, `char` and `&str` implement it, and `Eq`, without an `impl`, and
the methods can be called on them directly — `id.hash()`, `name.eq(&other)`, `a.cmp(&b)`.
Floats do not implement `Hash`: `-0.0` and `0.0` are equal with different bits, and a float
key computed again is rarely the one stored. `String`
hashes as its text. A struct combines its fields' hashes with `hash_combine(seed, h)`.
Text's hash is the same every run, so a program with the same input does the same thing. It has no
seed, so keys can be made that all share one: a program that keys a map by text a stranger
sends uses a key type of its own, whose `Hash` mixes in a seed. (D-0194)

A reference to a value that is not a place — `m.get(&7)`, `&make()` — refers to a
temporary holding the value until the end of the enclosing block, and the literal takes its
type from what the reference is wanted to point at. The block is the one the statement is
in, so a branch's value may be one: `let s: &[]i32 = if k { &[1, 2] } else { &a }`. Kept
past that block, by assignment, by a copy, in a container or by `return`, it is `DZ0413`,
as a view of a local is. A reference to a part of the temporary, `&make().x` or `&make()[0]`
of an array, and a slice of its array, `make()[0..2]`, hold the whole of it as long.

**A container's elements live in its home** (§6.7): what `push` or `insert` is given is
built where the container is, and what `pop` or `remove` hands back is still there, which
their `sends` and `in self@home` say. A container keeps the allocator it was placed in, which
is how a function lent one builds into it (§14.6). (D-0097)

`std`'s regions and arenas are plain structs of its own implementing the trait. Asking the
compiler to place values in an allocator of the program's choosing, under a memory budget or
with no heap, is not expressible yet (§14.6).

## 14.3 Placement primitives

Container authors need to construct, destroy and move values in raw memory. Three
intrinsics do it:

```dz
construct(dst, value)     // store the value in dst; construct(dst) builds one at its defaults
destroy(dst)              // run dst's drop, leave the storage raw
move_out(dst)             // the value, moved out; the storage is left raw, as after destroy
```

`dst` is a place, `m_data[i]` or `p^`, and `value` is of its type, as in an assignment. A reference names
what it refers to: `construct(at, v)` on an `at: &mut T` stores the `T`. (T-1110)

**`destroy(at)` through a parameter `at: &mut T` is followed by a `construct(at, …)`** in the same
block. The value is the caller's, who will use it and drop it again, so between the two the place is
empty: a way out there, a `return`, a failure, a `break` or the block's end, is `DZ0402`, and a use of
`at` is `DZ0401`. Make first what may fail to be made.

```dz sketch
fn reset(at: &mut Player) !-> void kills at {
    let next = load() or return   // before: a failure here leaves `at` as it was
    unsafe {
        destroy(at)
        construct(at, next)
    }
}
```

To a caller the two are the one assignment `at = next`, and `kills` says the same. What else names the
place while it is empty, a static the caller lent, is for the `unsafe` to vouch for. Through a local
reference, `let at = &mut s`, the two are refused (`DZ0413`), since `s` names the place beside it.
(T-1135)

A constructor's arguments make the value `construct` is given: `construct(m_data[i], T(a,
b))`. In the C the compiler emits, `construct` stores the value into the storage, `destroy` calls
the type's drop (nothing, for a type with none), and `move_out` reads the value out and
leaves the storage as it is. They are the only place in the language where a value can be
observed in a not-yet-constructed state, so all three are `unsafe` (§5.2), as are `memcpy`
and `memmove`. `move_out` is how `List::pop` returns an element, and how growing a list of
move-only elements carries them to the new memory. (D-0016, D-0050)

Beside them, two intrinsics copy bytes. `memcpy(dst, src, n)` copies `n` bytes between
places that do not overlap, and `memmove(dst, src, n)` between places that may: it is what
shifts a list's tail along by a slot. Both are `unsafe`, and `dst` must be a pointer that may
be written through.

**Copying bytes is a copy** only for a type `T::is_trivially_copyable` says yes to (§5.5).
**It is a move for any type `T::is_relocatable` says yes to**, when the source is then
forgotten, never dropped or read. That is every type Dazzle defines, since a Dazzle move is
its fields' moves and a reset of the source, never code of the program's own. It is not an
imported C++ class with a destructor, whose move constructor is C++ code, nor an opaque C
handle. Moved as bytes, a value leaves no reset source behind, so no `drop` runs on one. (D-0105)

So `List` grows, shifts and appends with one `realloc`, `memmove` or `memcpy` for a
relocatable element, `Deque` grows with two copies of its ring, and `HashMap` moves each
entry into its new table with one. Any other element moves with `construct` and
`move_out`, one at a time.

## 14.4 The standard library: `std`

This section lists what the standard library holds beyond its containers (§14.2) and
handles (§14.5).

The standard library is **one module, `std`**, carried by the compiler as Dazzle source:
the language's traits (`Drop`, `Clone`, `Reload`, `Eq`, `Ord`, the operators, `Iterate`, `Format`,
`As`, `ImplicitAs`), its allocators, the containers, and the math, time, text, file and process
types below. Its types are flat (`std::String`, `std::List`, `std::Vec2`), with one
declaration to a file, as any project may organise itself (§3.1). A module names it in its
manifest like any dependency, and usually opens it (§3.2):

```toml
[dependencies]
std = { open = true }       # String, Vec2 — and std::Vec2 where needed
```

Every declaration the language itself relies on lives here, and the compiler reaches those
without the program naming them: a `for` over a `List` or a `println!` of a `Vec2` works in a
module that does not list `std`, which simply cannot write `List` or `Vec2` itself. Only what
a program uses is instantiated and emitted, so a flat, always-present library costs a
program nothing it does not call.

**Functions that belong to no type are in a module inside `std`** (D-0283): `io`, below. Nothing
is added to `dazzle.toml` for it. A module that opens `std` writes `io::read_line()`, and one that does
not, `std::io::read_line()`; `import std::io::{ read_line }` names one of them bare in a file. A
program's own `io`, a type, a dependency's key or anything else, is meant before it, and
`std::io` still reaches it then. What a value can be of stays a type of `std`: a `File`, a `Path`, a `Thread`.

The name `std` is reserved: a project named `std`, or a dependency key `std` with a `path`,
is an error. (D-0057)

**`take(&mut x)` and `replace(&mut x, v)`** move a value out of a place the caller lends,
leaving its defaults or `v` (§6.4, D-0141). A module's own declaration of either name is
the one its bare name means, as for any opened dependency; `std::take` names `std`'s.

**The math** holds:

- **Constants** `PI`, `TAU`, `E` (`f32`) and `PI_F64`.
- **`Float`**, implemented by `f32` and `f64`, and **`Integer`**, implemented by every integer
  type, both without an `impl`. Their methods are called on the number: `x.sqrt()`,
  `angle.sin()`, `t.lerp(to, 0.5)`, `hp.clamp(0, max)`, `seed.wrapping_mul(31)`,
  `a.checked_add(b)` (a `T?`), `n.saturating_sub(1)`, `mask.count_ones()`,
  `bits.trailing_zeros()`, `bits.leading_zeros()` (each a `u32`). A float also has what
  games reach for between `lerp` and `clamp`: `inverse_lerp`, `remap`, `smoothstep`,
  `move_towards`, `wrap`, `rem_euclid`, `ping_pong`, `angle_difference` and `lerp_angle`
  (the short way round), `approx_eq(rhs, epsilon)`, and `sinh`, `cosh`, `tanh`. A plain sum that
  does not fit stops a debug build and wraps in a release one (§5.1); an integer's `wrapping_add`,
  `wrapping_sub`, `wrapping_mul` and `wrapping_neg`, and the `checked_` and `saturating_` ones, do the
  same in both. `abs` of the most negative value is itself, and `pow` and an `Atomic`'s sums wrap, in
  both. A method of the wrong kind of number is an error that says which kind has it.
- **`FloatBits`**, implemented by `f32` and `f64`: `x.to_bits()` is the float as the bits it is held
  in, a `u32` for an `f32` and a `u64` for an `f64`, and `f32::from_bits(n)` the float of those bits.
  Both are safe, since every pattern of bits is a float.
- **`Number`**, implemented by every integer and float type, and required by both `Integer`
  and `Float`: the bound for code that works on either kind. `x.to_f64()`, and
  `lo.uniform(hi, bits)`, a value in `[lo, hi)` chosen by 64 random bits — what `Random`
  is built on, and what any other generator can use.
- **Vectors** `Vec2`, `Vec3`, `Vec4` of `f32`, and **`Vec2i`**, **`Vec3i`** of `i32`, with
  `+`, `-`, unary `-`, `==`, `*` and `/` by a scalar or, component by component, by a
  vector (integer vectors `*` only, and `/` by an `i32`), the scalar on either side, `2.0 * v`
  as well as `v * 2.0`, and `+=`, `-=`, `*=`, `/=` in place. Constants `ZERO`, `ONE`, and
  each axis and its opposite, `Vec3::Y`, `Vec2::NEG_X` (`Vec4` has the first two).
  Methods: `dot`, `length`, `length_squared`, `normalized`, `distance`, `distance_squared`,
  `lerp`, `min`, `max`, `abs`, `clamp` between two vectors, `clamp_length`, `move_towards`,
  `project_onto`, `reject_from`, `floor`, `ceil`, `round`, `sign`, `recip`, `is_finite`,
  `is_nan`, `is_normalized`, `approx_eq`; `reflect` and `refract`; `perp`, `perp_dot`,
  `angle`, `angle_to`, `rotated` and `Vec2::from_angle` on `Vec2`; `cross`, `angle_to`,
  `signed_angle_to`, `rotated` around an axis and `slerp` on `Vec3`; `to_vec2i` and
  `to_vec3i`, towards zero. The integer vectors have `min`, `max`, `clamp`, `abs`,
  `length_squared`, `manhattan` and `chebyshev`, and are `Hash`, so a grid position keys a
  `HashMap`.
- **`Quat`**, a rotation, identity at its defaults and as `Quat::IDENTITY`:
  `Quat::from_axis_angle`, `Quat::from_euler`, `Quat::from_rotation_arc` (one direction to
  another), `Quat::from_mat4`; `to_euler` and `to_axis_angle`, as tuples; `rotate` (also
  `q * v`), `q * q`, `normalized`, `conjugate`, `inverse`, `length_squared`,
  `is_normalized`, `angle_to`, `rotate_towards`, `slerp`, `lerp` (normalized, the short way
  round), `to_mat4`; and `+`, `-`, unary `-`, `* scalar` and `==` on the four numbers.
- **`Mat4`**, **column-major** and acting on column vectors: `m * v`, `projection * view *
  model`, `cols[3]` the translation — the OpenGL, GLSL and glm convention, right-handed.
  `Mat4::identity`, `translation`, `scaling`, `rotation`, `rotation_x`, `rotation_y`,
  `rotation_z`, `compose(translation, rotation, scale)` and its inverse `decompose`,
  `perspective` and `orthographic`, `look_at`, `row`, `col`, `transform_point`,
  `transform_vector`, `project_point` (divided by `w`), `transpose`, `determinant`, and
  `inverse` (a `Mat4?`, `none` when singular); `+`, `-`, unary `-` and `*` by a scalar on
  either side. Its layout is what OpenGL, Vulkan, Direct3D,
  Metal and SDL3's GPU API read as it is. raylib's `Matrix` is the same matrix stored in
  the transposed order, so converting to it is a copy field by field, never a cast.
- **`DepthRange`**, the last argument of `perspective` and `orthographic`, with no default:
  `.MinusOneToOne` for OpenGL and raylib, `.ZeroToOne` for Vulkan, Direct3D, Metal and
  SDL3's GPU API. The wrong one still draws, with geometry near the camera clipped away, so
  it is written at every call; a program fixed to one API names it once in a `const` or
  picks it with `#if` (§12.10). (D-0086)

Methods rather than free functions throughout, since there is no overloading (D-0005) and
one name must work across `f32`, `f64` and every vector: `a.lerp(b, t)` is the same call on
each. There is no generic `Vec3<T>`. (D-0055)

**Time** holds:

- **`Duration`**, a span to the nanosecond that is never negative: `Duration::from_secs`,
  `from_millis`, `from_micros`, `from_nanos`, `from_secs_f32`/`f64`; `as_secs`, `as_millis`,
  `as_micros`, `as_nanos`, `as_secs_f32`/`f64`, `is_zero`; `+`, `-` (stopping at zero), `==`,
  the comparisons, and `Hash`. A sum, or a `from_…`, past the longest, about 584 years, is the
  longest.
- **`Instant`**, a point on a monotonic clock, which never goes backwards: `Instant::now()`,
  `elapsed`, `since`, `later - earlier` giving a `Duration`, `instant + duration`, `==` and
  the comparisons.
- **`Time`**: `Time::sleep(d)`, at least `d` and as much longer as the operating system
  chooses, and `Time::unix()`, the wall clock as a `Duration` since 1970-01-01 UTC.

```dz
let start = Instant::now()
update(world)
let dt = start.elapsed().as_secs_f32()
```

Like the math, these are associated functions and methods of types, not free functions.

**Reading text.** The `Text` trait, implemented for `&str` and `String`, gives both the same
operations, literals included:

- `is_empty`, `starts_with`, `ends_with`, `contains`, `eq_ignore_ascii_case`;
- `find` and `rfind`, a byte offset as a `usize?`;
- `trim`, `trim_start`, `trim_end`, and `strip_prefix` and `strip_suffix`, a `(&str)?`,
  `none` when the text does not start or end so;
- `split_once(sep)`, the text before and after the first `sep`, a `(&str, &str)?`;
- `split(separator)`, `split_whitespace()` and `lines()`, iterators of `&str` views; a line
  ends at `\n` or `\r\n`, and a `\r` by itself is part of it;
- `replace(from, to)`, `to_ascii_lowercase`, `to_ascii_uppercase` and `repeat(n)`, each a
  new `String`;
- `parse_i32`, `parse_u8`, `parse_f32` and so on, one for each number type: the whole text as a
  number, or `none` for anything else, surrounding spaces and a value that does not fit included. What `{}`
  writes for a float they read back, `inf`, `-inf` and `NaN` too, spelled so and no other way.

Pieces are views of the text they came from, never copies. **`Join`** writes pieces with a
separator between them into a new `String`: `names.join(", ")` on a `&[]&str`, a
`List<&str>`, a `List<const &str>` or a `List<String>`.

```dz
let text = File::read_text(&config) or return
for line in text.lines() {
    if line.trim().starts_with("#") { continue }
    for field in line.split("=") { … }
}
let volume = setting.trim().parse_f32() or 1.0
```

See D-0071 and D-0081.

**What `retain` takes.** `keep` is a function or a closure (§7.8), in `List`, `Deque`,
`HashMap`, `HashSet` and `SlotMap`. A closure may read and write what it captures, and change the value a
map shows it as far as that kills nothing (`DZ0568`):

```dz
let mut dropped = 0
enemies.retain(fn(e) {
    if e.hp <= 0 { dropped += 1 }
    return e.hp > 0
})
```

It may not capture the collection being filtered, to read it or to change it, nor a view into
it or a reference to what holds it, since `retain` moves and drops elements between its calls
(`DZ0420`, `DZ0413`); nor keep what it is shown past its return (`DZ0421`). (T-0888)

**Sorting.** `xs.sort()` orders a `List` of anything `Ord` by `<` — through the `Sort`
trait — and `xs.sort_by(before)` by any strict order, a `view fn(&T, &T) -> bool`; `xs.swap(i,
j)` exchanges two elements. The sort is an introsort, as `std::sort` is: quicksort, with
insertion sort for short runs and a heapsort once quicksort splits badly; `sort()` puts the
same order on integers of 32 and 64 bits and on `char`s by their digits, with no comparison,
where there are enough of them and the system is a 64-bit one (T-1608). It allocates
nothing, is `n log n` at worst, and is not stable. An order that is not strict, `a <= b` or
one that answers at random, leaves the elements in an unspecified order, every one of them
still there: it never reads outside the list. `String`, `&str` and `Path` are `Ord` by
their bytes, which for UTF-8 is code-point order, not a language's alphabetical one. (D-0070)

A **slice** that may be written has `sort()`, `sort_by(before)`, `swap(i, j)` and `reverse()` too, so a part
of a list or an array is put in order where it is: `scores[0..n].sort()`, `a[..].reverse()`. Each ends the views into
what the elements own, `kills self[*]`, as writing an element does.

**`Random`** is one generator per thread, called through its type with no value to hold:
`Random::next_u32()`, `next_u64()`, `next_f32()` and `next_f64()` (the floats in `[0, 1)`),
`Random::range(lo, hi)` for any `Number` in `[lo, hi)` — `Random::range(1, 7)` is a die,
`Random::range<f32>(-1.0, 1.0)` a float — `Random::chance(p)`, and `Random::unit_vec2()` and
`unit_vec3()`, directions spread evenly. It seeds itself from the clocks on first use, so
runs differ; `Random::seed(n)` makes this thread's numbers repeat exactly. The generator is
SplitMix64: fast and well distributed, and not for cryptography. (D-0067)

**`Rng`** is a generator of the program's own, `let mut rng = Rng(42)`, with the same
functions as methods: `rng.range(1, 7)`, `rng.chance(p)`, `rng.next_f32()`. Its numbers are
those the thread's generator gives after `Random::seed` with that seed, and drawing from one
moves no other on. It is one `u64`, so a copy of it gives again what the first will: pass it
as `&mut Rng`. (D-0283)

**Text is UTF-8.** A `&str` views UTF-8 bytes and a `String` owns them; a character outside
ASCII takes two to four bytes, so every length and position says its unit (§5.3):
`byte_len` and `len()`, `byte(i)` and `char(n)`, `cut_bytes(a, b)` and `cut_chars(a, b)`,
each with a `get_` or `slice_` twin that gives `none` where it would panic.
Characters are decoded as they are read:

- `s.chars()` — or `for c in s` on a `String`, or `Chars(text)` on any `&str` — steps
  through the characters as `char`s. A byte that is not valid UTF-8, which only the
  unchecked `bytes as &str` can produce, reads as U+FFFD.
- `pop()` (the last character, a `char?`), `is_char_boundary(i)`, the cuts by bytes (a
  panic, or `none`, when an end falls inside a character) and `truncate(len)` (a panic
  inside one), so text is never cut into invalid bytes.
- `insert_at(at, c)`, `insert_str_at(at, s)` and `remove_at(at)` (the character starting there)
  change a `String` in place, and panic when `at` is not where a character starts.
- `String::from_utf8(bytes)` copies bytes that are valid UTF-8, `none` otherwise.
- A `char` formatted with `{}` is written as UTF-8, as a `&str` is.

Positions that `find`, `split` and the rest hand back are bytes, which is a step to reach.
Reaching a character by its number, `len()` and the `_chars` methods read the text from the
start, so they take time in proportion to the position: they are methods that say so, never
`s[i]`. (D-0069, D-0100)

**A C string from text.** A `&str` has no zero after it, so it is not a `&cstr`; a literal
is, as a `const &cstr` (§5.3). A `String` keeps a zero after its bytes, and `as_cstr()`
borrows the text as a `&cstr` tied to the `String`, with no copy — so text from anywhere
reaches a C function through one. Passed as an argument, a `String` or a `Path` *is* one,
through `std`'s `ImplicitAs<&cstr>` (§7.2), and `as &cstr` writes the same conversion
anywhere (§10.6). `std` implements `As<&cstr>` for both, and `As<&str>` for `String`:

```dz
let owned = String(name)
rl::LoadFileText(owned)                        // the same as owned.as_cstr(), or owned as &cstr
rl::DrawText(format!("hp {}", hp), 8, 8, 20, rl::RED)
```

`rl::LoadFileText(String(name).as_cstr())` is the same, since a temporary lives to the
end of its statement; binding that `&cstr` with `let` keeps a view of a temporary, which is an
error (`DZ0407`, §6.5). (D-0039, D-0081, D-0089)

**Files** are reached through three types, and no free functions:

- **`Path`**, a place in the file system, owning its text. `Path("assets") / "hero.png"`
  and `join` build one; a `\` becomes `/` and a trailing `/` is dropped, so the same text
  works on every platform, and an absolute part (`/…`, `C:/…`) replaces what it is joined
  to. `file_name`, `stem`, `extension`, `parent`, `with_extension`, `is_absolute`, `as_str`
  and `as_cstr` (for a C API) read it without touching the disk; `exists`, `is_file`,
  `is_dir` and `modified` (the last write, as a `Duration` since the Unix epoch) ask the
  disk. `==`, `<` and `Hash` compare the text. A path with a zero byte in it names nothing: no
  file is found or made by it.
- **`File`**, an open file: move-only, closed when dropped. `File::open(&path, mode)` with a
  `FileMode` of `.Read`, `.Write` (created or emptied), `.Append` or `.ReadWrite`; then
  `read(buf)` (0 at the end), `write(data)`, `seek(position)`, `position()`, `size()`,
  `flush()`. The whole-file functions are what most code wants: `File::read_bytes`,
  `File::read_text` (UTF-8, checked), `File::write_bytes`, `File::write_text`,
  `File::copy(&from, &to)`, `File::rename(&from, &to)` and `File::remove`. A copy and a rename go
  over a file already at `to`. `rename` takes a folder too, and replaces no folder and nothing by
  one (`IoError::AlreadyExists`); it moves to another folder of the same disk, not to another disk.
- **`Directory`**: `Directory::create` (with any missing parents; one that exists is fine),
  `Directory::remove` (empty), and `Directory::list`, the paths directly inside, sorted by
  their text so the order is the same on every platform.

```dz
let save = Path("saves") / "slot1.txt"
Directory::create(&save.parent()) or return
File::write_text(&save, state) or { e -> eprintln!("could not save: {}", e.message) }
let text = File::read_text(&save) or { e ->
    if e.code != IoError::NotFound as u32 {
        eprintln!("could not load: {}", e.message)
    }
    String()
}
```

**A lock on a file** keeps two programs from the same work at once (T-1559):

```dz
let lock = File::lock(&Path("world.lock")) or return
```

`File::lock(&path)` waits until no other program has that file's lock, and no other thread of this one, and gives a
`FileLock`, which has it until it is dropped. The system lets go of the lock of a program that ends, however it ends. Nothing is
said of the lock but by those who ask for it: a program that reads or writes the file without asking is not kept from it.
The file is made, empty, where there is none; what is in it is neither read nor changed, and it stays after, so it is best a file of its
own beside what it protects. A thread that asks again for a lock it has waits for ever. On the web, whose page is one program
with files of its own, the lock is between its threads.

A failure's `message` ends with why, in the same words on every system: `cannot open save/a.txt:
there is no such file or folder`.

`{}` writes a `Path`'s text.

Every call that touches the disk is fallible (§9), and its error's `code` is an `IoError`:
`NotFound`, `PermissionDenied`, `AlreadyExists`, `InvalidData` or `Other`. Paths are UTF-8
everywhere, including on Windows. (D-0068)

**The process**: `Process::args()`, the command line as a `List<String>` with the program
first, in UTF-8 on every platform; `Process::env(name)`, a variable as a `String?`; and
`Process::exit(code)`, which flushes output and ends the program at once, without dropping
what is still alive — an `on tick` that gives `.Stop` is the normal way to end (§3.1). It never comes back, so it
may stand where a value is needed, `or Process::exit(1)`, and end a function that returns one. Where two threads end the
program at once, by `Process::exit` or by coming to its end, the first decides the code and the
other waits for the end.

**Variables from a file** (T-1625): `Process::load_env(&Path(".env")) or return` reads a `.env` file and sets what it
names, so `Process::env("API_KEY")` finds them, and so do the C libraries of the program and the programs it starts.

```
# what this machine runs with
API_KEY=abc123
export GREETING="hello, \"you\"\n"    # a shell may read it too
PATTERN='a # b $HOME'
```

- **One that is set already keeps its value**, so what starts the program can choose another, and of two files the
  first one loaded decides. In one file, the last line for a name counts.
- A line is `NAME=value`, with blanks around the name and the `=` if you like, and `export` before it; blank lines and
  lines that start with `#` say nothing. A name is letters, digits, `_`, `.` and `-`, and starts with no digit.
- A value with no quotes is the rest of the line, without the blanks at its end. A `#` after a blank starts a comment,
  and one within a word is the value's: `a#b`. Nothing may be there: `NAME=` is an empty value.
- In double quotes, `\n`, `\r`, `\t`, `\"`, `\\` and `\$` are one character. In single quotes everything is itself.
  Either may go on over several lines, whose ends are `\n`. After the quote that ends it there is a comment or nothing.
- `$NAME` is not replaced by a variable's value, in quotes or out of them.
- A file that is not there or cannot be read, and a line that is none of this, is an error, which names the file and the
  line (`.env, line 3: no `=` after `API_KEY``; `IoError::InvalidData`), and then nothing of the file is set.

Load it as the program starts: a C library on another thread may be reading the environment.

**Another program** is run by a value of `Process` (T-0891):

```dz
let code = Process("git").arg("status").run() or return              // what it prints is shown
let head = Process("git").arg("rev-parse").arg("HEAD").output() or return
println!("{} {}", head.code, head.text.trim())                       // kept here instead

let mut pack = Process("tools/pack")
for f in files {
    pack.arg(f.as_str())
}
pack.run() or return
```

`run()` waits for its end and gives its exit code. It reads, prints and has the environment and the current folder
of the program that runs it, and what that one printed before comes out first. `output()` does the same and gives a
`ProcessOutput`: the `code`, and the `text` it printed, as it printed it, which must be UTF-8
(`IoError::InvalidData`). What it writes to the error stream is still shown.

An argument arrives as it was given, with its spaces, quotes and line ends: no shell reads it, so `*` and `$HOME` are
themselves, and nothing a user typed can become another command. A program that ends with a code other than 0 is no error;
one that cannot be started is, with `NotFound` where there is no such program. On Linux and macOS one that a signal
ended has 128 and the signal's number as its code.

A bare name is looked for in the folders of `PATH` alone, on every system, and one with a folder in it is a path. On Windows
`git` is `git.exe`. A `.cmd` or `.bat` file, as `npm` is there, is a script that `cmd` reads, and is refused with a
message that says so: `Process("cmd").arg("/c").arg("npm")` runs it, and `cmd` then reads the arguments its own way. A page
on the web can start no program, and each of these is an error there. No file the program has open is open in the one it starts.

**What is typed, piped in and printed** is `io`'s (D-0283, T-1590):

| Function | What it does |
|---|---|
| `io::read_line() -> String?` | waits for the next line and gives it without its end; `none` once there are no more |
| `io::read_text() !-> String` | all that is left, as text; `InvalidData` where it is not UTF-8 |
| `io::read_bytes() !-> List<u8>` | all that is left |
| `io::write_bytes(bytes: &[]u8) !-> void` | writes bytes as they are, after what was printed: a picture, a packed file |
| `io::flush()` | sends out what `print!` and `println!` hold (§12.9) |

Text goes out with `print!`. On Windows that ends a line with `\r\n`, and `write_bytes` changes nothing. What reads
first shows what the program has printed, so `print!("Name: ")` is a question. Text is UTF-8 everywhere, a
Windows console's too. Files are not here: they are `File`'s. A program that keeps running reads in its `on tick`:

```dz
struct Todo {
    pub items: List<String> = List<String>()
}

on start() -> Todo {
    return Todo{}
}

on tick(todo: &mut Todo) -> Flow {
    let text = io::read_line() or return .Stop
    todo.items.push(text)
    println!("{} to do", todo.items.len())
    return .Continue
}
```

`io::read_line()` keeps the tick waiting, and with it the new code of `dz dev reload` (§17.6): that goes in after the next line.

**JSON** is `json`'s (D-0284, T-1564): a value of a program's own type is written, and read back.

```dz
struct Unit {
    pub name: String
    pub hp:   i32 = 100
}

struct Save {
    pub level: i32 = 1
    pub units: List<Unit> = []
}

impl Serialize for Unit {}
impl Serialize for Save {}

fn load(text: &str) !-> Save {
    return json::read<Save>(text) or return
}

on start() {
    let mut save = Save{ level: 4 }
    save.units.push(Unit{ name: String("Ana") })
    println!("{}", json::write(&save))
}
```

| Function | What it does |
|---|---|
| `json::read<T>(text: &str) !-> T` | the `T` that the text is, all of it |
| `json::write(value: &T) -> String` | on one line, with no spaces |
| `json::write_lines(value: &T) -> String` | for a person to read: a line for each field and item |

**`impl Serialize for T {}` says that a `T` is written and read**, and is empty for a struct: the trait's own code goes over
the fields (§13.6), a base's first and private ones too, and writes each. A field whose type has no `impl` is an error that names it
(DZ0935). `std` has one for `bool`, the integers and floats, `String`, `T?`, `List`, `HashSet`, a `HashMap` whose keys are
`String`s, the vectors and `Quat`. A fixed array has none.

- **A field missing from the text keeps its default** (§6.2): `= 100` where it has one, otherwise 0, an empty `String`, `none`. A
  type with no default cannot be read (DZ0590). A `T?` tells a missing field from a 0.
- **One that the struct does not have is passed over**, so what a newer program wrote opens in an older one. Of two with one name, the
  last is meant.
- **A field's tag gives it another name**, `` pub name: String `json:"player_name"` ``, and `` `json:"-"` `` leaves it out both ways.
- **A failure says where it is**: ``line 3, units[0].hp: expected a whole number, found "ten"``. A number that its type cannot hold is
  one, and so are more text after the value and a text nested more than 128 deep.
- **A float is written in the digits that read back as it.** JSON has no infinity and no NaN: both are written `null`, and a
  `null` read as a float is NaN.

**A type that is to look otherwise writes its own two methods**, and so do an enum and a union, which have no fields to go over:

```dz
enum Mood {
    Calm
    Angry
}

impl Serialize for Mood {
    fn serialize(&self, to: &mut DataWriter) {
        to.text(self.name())
    }

    fn deserialize(&mut self, from: &mut DataReader) !-> void kills self {
        self = from.variant<Mood>() or return
    }
}
```

A `DataWriter` has `text`, `integer`, `unsigned`, `float`, `boolean` and `nothing`, each one value; `begin_list` and `end_list` around
items; and `begin_object` and `end_object` around fields, each a `key` and a value. A `DataReader` has the same names, each giving what
it reads; `next_item` and `next_key`, which say whether there is another; `skip`, past a value; `next_kind`, what is next; and
`place`, where the value is, for an error of the program's own.

**`json::Value` holds any JSON**, for a text whose shape is not known. It is a union of `Null`, `Bool`, `Integer`, `Float`, `Text`,
`List` and `Object`. `get(key)` and `at(index)` give a null where there is nothing, so they go one after another:

```dz
fn first_hp(text: &str) !-> i64 {
    let v = json::read<json::Value>(text) or return
    return v.get("units").at(0).get("hp").as_i64() or 100
}
```

**TOML** is `toml`'s, for the settings a person writes, and **CSV** is `csv`'s, for a sheet of rows (D-0284, T-1565). The `impl` that
JSON needs is theirs too, and all said of it above holds: a field that is missing, a tag, here `` `toml:"name"` `` and `` `csv:"name"` ``,
and where a mistake is.

```dz
struct Window {
    pub width:  i32 = 800
    pub height: i32 = 600
}

struct Config {
    pub volume: f64 = 0.5
    pub window: Window
}

struct Unit {
    pub name: String
    pub hp:   i32 = 100
}

impl Serialize for Window {}
impl Serialize for Config {}
impl Serialize for Unit {}

on start() !-> void {
    let config = toml::read<Config>("volume = 0.8\n\n[window]\nwidth = 1280\n") or return
    print!("{}", toml::write(&config) or return)

    let units = csv::read<Unit>("name,hp\nAna,5\nBo,7\n") or return
    print!("{}", csv::write(&units) or return)
}
```

| Function | What it does |
|---|---|
| `toml::read<T>(text: &str) !-> T` | the `T` that the text is, all of it |
| `toml::write(value: &T) !-> String` | a line for each field, then a `[table]` for each that has fields of its own |
| `csv::read<T>(text: &str, separator: char = ',') !-> List<T>` | a `T` for each line after the first, which names the fields |
| `csv::write(rows: &List<T>, separator: char = ',') !-> String` | the names, then a line for each |

- **`toml` reads TOML 1.1**, and so 1.0. A date or a time is read as a `String`, as it is written, since `std` has no type for one yet; a
  date that is none, 30 February, is an error. A `json::Value` holds any TOML, whose shape is not known.
- **TOML has no `null`.** A field that is `none` is left out, and comes back as `none`. A `none` in a list, and a value with no
  keys, such as a number or a list, are errors of `toml::write`.
- **In a list of structs each is a `[[units]]`**, and a small struct within one stays on its line: `at = { x = 1.0, y = 2.0 }`.
- **A cell of CSV holds one value**, so a field that is a struct or a list is an error of `csv::write`. A cell may be in quotes, with the
  separator, a line's end or `""`, which is one quote, in it (RFC 4180).
- **A cell with nothing in it is `none`**, or an empty `String`, and an error where a number is read. `""` is a text with nothing in it.
  A line with nothing in it is passed over, and one with more or fewer cells than the first is an error.

**Bytes as text** are `base64`'s, for a picture or a key in a file, a mail or an address that holds only text, and **whether bytes
are the same** is `sha256`'s to say, as a download's page does (T-1566):

```dz
let text = base64::encode(bytes.as_slice())
let back = base64::decode(text) or return
if sha256(back.as_slice()).as_str() != wanted {
    return error("the file did not arrive whole")
}
```

| Function | What it does |
|---|---|
| `base64::encode(bytes: &[]u8) -> String` | four characters for each three bytes, with `=` at the end to make up the last four (RFC 4648), and no line ends |
| `base64::decode(text: &str) !-> List<u8>` | the bytes. A space, a line end, a missing `=` or any other character is an error that says where |
| `sha256(bytes: &[]u8) -> String` | the SHA-256, as 64 hex digits in lower case |

`sha256` is not for passwords, which want a hash that is slow on purpose.

## 14.5 Handles: `Rc`, `Weak` and `Box`

A **handle** holds a value in an allocation of its own, as `List` holds its elements. Game
code shares things, such as a texture drawn by many sprites or an entity several systems
track, and a raw pointer is the wrong tool for it (§5.2). The standard library has three
handles:

| Handle | Owns | Cloning it, `h.clone()` | The value is dropped |
|---|---|---|---|
| `Rc<T>` | a share | shares the value, counting one more owner | with the last `Rc` |
| `Weak<T>` | nothing | refers to the same value | never by a `Weak` |
| `Box<T>` | all of it | makes a box of its own with a copy of the value, where `T` allows it | with the `Box` |

Like any value that owns something, a handle moves when it is used by value (§6.4).

```dz
let tex = Rc<Texture>(load("hero.png"))       // on the heap: a Weak can outlive any scope
let other = tex.clone()                        // tex.count() is now 2
let watch = Weak<Texture>(&tex)                // does not keep it alive
let node = Box<Node>(Node{ value: 1 })
```

Many values of one kind, made and removed by one owner and referred to from everywhere, such
as the entities of a level or the nodes of a graph, are better kept in a `SlotMap` (§14.2).
Its `Key` is a plain eight-byte value with no count to keep, the values sit together, and
one dies when its owner removes it rather than when the last `Rc` to it goes.

**A handle may be `null`**, referring to nothing, exactly as a pointer may. `null` is every
handle's default and what a moved-from one is left as, so a field of a handle type is
written `texture: Rc<Texture> = null`. `h = null` releases this handle — for an `Rc`, one
share, and the value only if it was the last. A `Weak` is also `null` once no `Rc` owns
its value: dropping the last `Rc` makes every `Weak` to it read as `null` at once, which is
how an asset owner unloads something others still refer to.

**Its value is reached as a pointer's is**, and never with a bare `.`: `h == null` and
`h != null` test it, `h or …` gives a reference to the value (§9.4), and `if let` binds it
with `v`, `&v` or `&mut v`. `&mut` needs the handle itself in a writable place. All of them work
through a reference to the handle too: `children[i] == null` on a `List<Box<Node>>` (D-0181).

```dz
if let &mut t = sprite.texture { t.width = 64 } else { use_placeholder() }
let target = self.target or return             // a Weak: `return` if the entity is gone
```

**A `Box<T>` is cloneable when `T` is and has no `virtual` method**, its own or a base's (D-0232).
The copy is a new `Box`, placed where it lives as any is (§14.6), and a `null` one's is `null`. So
what holds a `Box` of plain data or of a `String` is cloneable field by field (§6.3). With a
`virtual` method the box may hold a type derived from `T`, below, and a copy made as a `T` would
leave the rest of it out, so it is move-only and `b.clone()` is `DZ0403`.

```dz
struct World { pub tick: i32 = 0 }
struct Play  { pub world: Box<World> }

on start() {
    let now = Play{ world: Box(World{ tick: 3 }) }
    let before = now.clone()                       // a World of its own
    if let &w = before.world { println!("{}", w.tick) }
}
```

Generic code is checked at its definition, where a `T` may be a type with a `virtual` method, so
`T: Clone` alone does not make a `Box<T>` cloneable there. Ask it of the box instead:

```dz error=DZ0403
fn copy<T: Clone>(b: &Box<T>) -> Box<T> { return b.clone() }   // error[DZ0403]
fn copy_of<H: Clone>(h: &H) -> H { return h.clone() }          // a Box<World> is an H

on start() {}
```

**While the value is used, it cannot be freed.** `or` and `if let` on an `Rc` or a `Weak`
first take a strong `Rc` of their own, held until the `if let` block ends, or for `or` until
the enclosing block does, or in a `while` condition until it runs again (§6.5).
Whatever the code does meanwhile — sets the handle to `null`, or
removes the last other `Rc` from a map — the value outlives the reference:

```dz
if let &mut t = self.texture {
    self.texture = null        // releases this handle; the value is still held
    t.width += 1               // fine
}                              // dropped here, if that was the last owner
```

**And no longer than that.** What is got through one, a reference, a slice or a `&str` into the value,
ends with the block, even where the handle is still there, since writing over a handle needs no clause
and nothing would say it (`DZ0413`). Use it inside, take the `or` in the block that uses it, or copy
out what is needed:

```dz sketch
let mut name = ""
if let &t = self.texture { name = t.name.as_str() }
println!("{}", name)           // error[DZ0413]: used after the `Rc<Texture>` that kept it alive ended
```

That costs one count up and one down per `or` or `if let`. The counts are plain integers in
a program that runs nothing at the same time, and atomics in one that does. There is no
`Arc<T>`: an `Rc` crosses into parallel code itself, with atomic counts, and is checked by
type (§22.4).

**A `Box`'s value is in the box**, its `@value` (`tie @value = m_ptr[*]`). A `Box` has no
second owner to take, so a reference `or` or `if let` takes to its value is a view in
`self.node@value`, and emptying, replacing or moving the box ends it, as assigning a
`String` ends a view of its text (§6.7). The mistake is a compile-time error, not freed
memory:

```dz
struct Node { pub name: String = String() }
struct Tree {
    node: Box<Node> = null
    fn prune(&mut self) kills self.node {
        if let &n = self.node {
            self.node = null           // kills `self.node`, and `n` points into its `@value`
            println!("{}", n.name)     // error[DZ0413]: `n` died with the write above
        }
    }
}
```

A clause names what is inside the value through the tie: a function changing the boxed
node's name declares `kills self.node@value.name@text`. (D-0094)

**Two `Rc<T>`s hold one value only if they may come from one `Rc<T>(…)`.** Each
`Rc<T>(…)` written in the program is a *birthplace*, and the compiler works out, over the
whole program, which birthplaces each handle may come from. It follows a handle through:

- locals;
- fields of the program's structs, one field being one set, whatever value holds it;
- the parameters and results of functions, constructors and non-virtual methods called by
  name;
- `clone`, `guard` and `Weak`.

A handle put anywhere else (a `List` or other container, a tuple, a static, a type
parameter, a function value, a closure, a `virtual` or trait method) may afterwards be any
handle put in such a place, or one made where the compiler cannot see. Nothing is written
for it, and nothing runs.

The ties check (§6.7) takes the value every `Rc<T>` and `Weak<T>` of one birthplace holds as
one place. A view through one is ended by a kill through another that may share a
birthplace with it. A call given two such, one to change, is refused as a call given one
list twice is (`DZ0420`):

```dz
fn append_copy(dst: &mut List<String>, src: &List<String>) kills dst@items {}
let mut a = Rc<List<String>>(List<String>())
let mut b = a.clone()
if let &mut dst = a {
    if let &src = b {
        append_copy(&mut dst, &src)    // error[DZ0420]: `src` may be the list `dst` grows
    }
}
```

Made by two `Rc<List<String>>(…)`s and never put in one place, `a` and `b` hold two lists,
and the same call is accepted. Two elements of one `List<Rc<T>>`, or two handles one helper
made, may still hold one value. (D-0164)

**A call may write that value too**, and no `kills` says so, since in the callee's body the
value is no parameter's either. So a call ends a view into the value of every `Rc<T>` that
may share a birthplace with one it may write. A call may write a handle's value when it is:

- given the handle, or something holding one, through `&mut` or by value;
- given a closure that captures one other than through `&`;
- a call of a `view fn` whose captures it does not know;
- **running a function that writes through any `Rc<T>`**, however it came by the handle.

The last is needed because a function lent an `Rc` through `&` may clone it and write
through the clone, or write through one it keeps in a `#[thread_local]` static. So the
compiler works out from the bodies, over the whole program, which `Rc` values each function
writes, itself or through what it calls, drops or is given to call. Nothing is written for
it. What dies is the part it frees, `lines@items` for a push, as when the caller writes it: a
view of another part, or of a plain field, stays. (D-0162, D-0185)

**Nor may a call free what it was given a view of.** What a function frees through its `Rc`s is
worked out by path, `names` or `actors@items`, and a call whose receiver, argument or captured
view is in what dies is `DZ0420`: inside the function the two are taken as separate, and it would
read freed memory. A function value may be any function or closure that the program makes into a value of its type, so
`f(x)`, of a parameter `f: view fn(&Unit)` and an `x` in an `Rc`, is refused where one of those frees it. (T-1368)

```dz error=DZ0420
struct Unit {
    pub name: String
}

fn rename(text: &str, other: &mut Rc<Unit>) {
    if let &mut m = other { m.name = String("z") }
    println!("{}", text)
}

on start() {
    let rc = Rc<Unit>(Unit{ name: String("a name") })
    let mut other = rc.clone()
    if let &n = rc { rename(n.name.as_str(), &mut other) }    // `text` is what `rename` frees
}
```

The same goes for a method that clears the list its own `self` is in, and for a `clone` that clears
the one its original is in. Copy what is read
afterwards first, `let name = self.name.clone()`. A function that frees another part of the
value is accepted, and views of the rest stay. (D-0185)

**Code that no line calls counts too.** Wherever a value is dropped, at a scope's end, by an
assignment, as a temporary, what its `drop` writes this way ends views there, and so do the
`drop`s of its fields and elements. `std`'s own functions write no `Rc`'s value, but they run what the
program wrote for a type they are given: `ds.clear()` its `drop`, `ks.contains(&k)` its `eq`, a map
its `hash`, a copy its `clone`, `println!` its `format`. A method that runs none of these on it,
`ds.len()`, ends nothing.

```dz error=DZ0413
struct Unit {
    pub name: String
}

fn rename(other: &mut Rc<Unit>) {
    if let &mut m = other {
        m.name = String::from("z")
    }
}

on start() {
    let rc = Rc<Unit>(Unit{ name: String::from("a name too long to be kept in place") })
    let mut other = rc.clone()
    if let &n = rc {
        let text = n.name.as_str()
        rename(&mut other)             // `other` is `rc`: it frees what `text` views
        println!("{}", text)           // error[DZ0413]
    }
}
```

It costs nothing at run time. The price is a rare refusal: a view into one `Rc<Texture>`'s
value kept across a kill through a different `Rc<Texture>` that may share its birthplace,
fixed by copying out what is kept. Handles of different types, an `Rc<List<String>>` and an
`Rc<List<i32>>`, are apart. (D-0094)

**`Nullable`** is the trait behind this, and any type may implement it. It has `is_null`;
`guard`, what `or` and `if let` hold for the duration, itself `Nullable`; and `ptr`, the
value's address or `null`. `Rc` and `Weak` guard with an `Rc`, and `Box` with an
`Unguarded`, a view of its value that keeps nothing alive.

**A handle to a derived struct converts to a handle to its base**, as a reference does
(§7.3): an `Rc<Button>` is accepted where an `Rc<UiElement>` is wanted, sharing the same
count, and likewise `Weak`. (D-0064)

**A `Box` is one word**, its value's address, as C++'s `unique_ptr` is. The allocator the
value came from is in the allocation, in the word before the value. The box drops and frees
the type it holds, or, when that type has a `virtual` method (§7.3), the type the value was
made as, which its vtable names. So **a `Box<Button>` converts to a `Box<UiElement>` only
when `UiElement` has a `virtual` method**, its own or a base's (`DZ0588`): with none,
dropping it would free only a `UiElement`. An `Rc` keeps the type its value was made as in
its allocation, and converts to any base. (D-0104)

**A handle to a trait object is not built yet** (D-0062): `Box<Shape>`, `Rc<Shape>` and `Weak<Shape>`, for a
trait `Shape`, are `DZ0801`. Own the values as one type, a `union` of them or a base with `virtual`
methods, and lend them as `&Shape`.

**A cycle of `Rc`s leaks, and that is safe.** Two values whose `Rc`s point at each other keep
each other's count above zero, so neither is dropped. That is a leak, not undefined
behaviour: nothing is read after it was freed, and nothing is freed twice. A back link, such
as a parent or a `prev`, is a `Weak`, which keeps nothing alive. A build with `track_memory`
names a leaked cycle at exit: each value on it, by the line that made it, and which link to
make a `Weak`. Release builds pay nothing. The language could refuse the writes that close a
cycle, but only by also refusing correct code that links a shared node in place, so it does
not, as Rust does not. (D-0122)

## 14.6 Placement by the compiler

**The compiler puts each value in the most efficient place it can prove safe, the heap
last.** No constructor takes an allocator, no function passes one on, and the allocators
are `std`'s own (§14). (D-0091)

| The value | Its memory |
|---|---|
| never leaves its scope | that scope's **region**, released in one step when the scope ends |
| is returned | **wherever the caller wants the result**, passed to the function out of sight |
| is the contents of a container emptied only all at once | an **arena that container owns**, reset when it is cleared (so far a private `List` field, below) |
| never leaves its scope, but another thread may grow it | that scope's **shared region**, which any thread may grow, released with the scope (§22.6) |
| is a local's, replaced whole on every pass of a loop | one of the local's **two regions used in turn**: the new value is built in one while the old is in the other, which is then emptied |
| anything else | **the heap** |

```dz
fn total(n: i32) -> i32 {
    let mut xs = List<i32>()        // never leaves `total`: in its region
    for i in 0..n { xs.push(i) }
    let mut sum = 0
    for &x in xs { sum += x }
    return sum
}                                   // the region, and `xs` with it, released in one step

fn evens(n: i32) -> List<i32> {
    let mut xs = List<i32>()        // returned: where the caller keeps the result
    for i in 0..n { if i % 2 == 0 { xs.push(i) } }
    return xs
}

on start() {
    let e = evens(10)               // in `on start`'s region
    println!("{} {}", total(4), e.len())
}
```

**No placement changes what a program does when it runs**: with every value on the heap,
a program prints the same (below). `#[no_heap]` is the one place where placement can
decide whether a program compiles.

### The rules

- **A placement is checked like a reference** (§6.7). A region is a tie that dies when its
  scope ends, so a placement that would leave a value in memory that dies too soon fails the
  check, and the value goes to the heap.
- **What code running at the same time receives** is never in a region another thread may
  be growing (§22.6). What it is lent `&mut` is in a shared region. What it is given by
  value is on the heap. A pass of a `parallel for` places what dies with it in a region of
  the worker that runs it, and a function the pass calls places what it makes in that
  worker's regions too, as on any thread. (D-0096, D-0161)
- **A value's owned parts live where the value lives.** A constructor and `clone` build into
  wherever `self` is placed.
- **A clone is a value of its own**, placed like any other, never where the value it copies
  lives: `let names = other.names.clone()` builds its copy in a region when it outlives
  none, and `names = other.names.clone()` builds it where `names` lives, as any value
  assigned to a local is. One made by C or C++ code the compiler does not see is on the heap.
  (D-0091)
- **A value stored into a container lives where the container lives**: what `names.push(…)`
  or `map.insert(…)` is given, when the container is a local of the function. It goes to the
  heap instead when it is taken back out (`pop`, `remove`) and kept somewhere the region
  cannot follow, or lent with the container to a call whose clauses hand it on. Or it goes,
  with the container, to a home that outlives where it goes (D-0097).
- **A function lent a container builds into its home.** What it hands a container it was
  lent, by a call whose `sends` puts it there, is built with the allocator the container
  keeps, read from the container at run time. So it lives wherever the caller put the
  container: `names.push(String::from("x"))`, in a function given
  `names: &mut List<String>`, builds the string where `names` is. So does `u.pack.push(…)`, for a `u` that
  `for &mut u in units` gives, or a `let`, or `units[i].pack.push(…)`, where `units` was lent. The same goes for a list lent through
  a view struct: `m.push(String::from("x"))`, for an `m` made of `&mut names`, whose `push` `sends s to self@into`. A caller that lends a
  container to a function of the program's own then takes it to hold values in its own
  region. It places the container so that what leaves it, by a `sends` or an `in x@home`
  result, outlives nothing: in the region of the outermost block it goes into, or on the
  heap. (D-0097)
- **A value built on every pass of a loop and stored into a container** goes where the
  container lives, a region the loop does not end, only when the container keeps everything
  it is given, so the region grows no faster than the container.
  A map does when each insert follows a lookup of the same key that found nothing, which
  replaces nothing. (D-0091)
- **A value assigned to a local lives where the local lives**, as a `let`'s does, and so
  does each part of a tuple `let`. Built on every pass of a loop the local outlives, it goes
  there only when the local grows from itself: every assignment holds the value it replaces,
  as `lhs = Expr::Binary{ lhs: Box(lhs), rhs: Box(rhs) }` does, and nothing else drops or
  gives away what the local holds. Nothing a pass makes then dies before the region does, so
  a parser's nodes go into the region of the statement they belong to. (D-0091)
- **A local replaced whole on every pass has two regions, used in turn**: `level = next(level.depth)`,
  or a `let mut next = …` that is filled and then moved, `grid = next`. Each new value is built in
  the one the value it replaces is not in, and that one is emptied at once when the old value has
  been dropped. So the loop never holds more than two values' memory. It is for a local that
  stays in its function and is lent to no other thread. What is
  taken out of the old value and still held as the local is assigned, as `page.lines.pop()` may be,
  sends the value it was in to the heap.
- **A value assigned to a field of a local lives where the local lives**, through fields and
  tuple parts the local holds by value: `node.left = Box(tree(…))` builds the box, and the
  tree in it, where `node` is, which for a `node` the function returns is where its caller
  keeps it. Outside a loop the local outlives, a field is assigned at most once in the
  local's life, so a value it replaces stays in the region only as long as the local would
  have. Assigned on every pass of such a loop, or through a reference, it goes to the heap: only a
  whole local has two regions.
- **Every function that returns something owning memory** takes where its result goes, out
  of sight: free functions, methods, trait methods, `virtual` methods and their overrides,
  and function values alike. A `virtual` method's result is placed by the signature of the
  base that declares it, for every override alike. A function called from C or C++ returns
  on the heap.
- **Anything passing through code the compiler cannot see**, such as a C or C++ call or a
  pointer stored in a struct, goes to the heap, as do `Rc`, `Weak` and statics. A `Box`'s
  contents go where the `Box` goes.
- **A drop that only frees is not run** when the region frees everything the value owns.
  That needs three things: the type's drop, proven for each instance, does nothing but give
  memory back (`String`, `List<i32>`, `List<String>`; not `File`, which closes a handle, nor
  `Rc`); the value was built whole in the region, and everything put into it since was too;
  and nothing has replaced a part of it. No program can tell. (D-0091)
- **An owner arena** so far covers a private `List` field of owning values that its struct
  only reads, pushes to and clears, filled by a caller in the struct's own module through a
  local.
- **A memory budget, a module with no heap, or a target with none** is not expressible yet.

### The choice is shown, not written

Hovering an allocation, or the variable it initialises, names where it went and why ("heap:
popped elements leave `queue`"), and says when its drop is skipped. `dz placements` lists
every one. Hovering a function, or a by-value parameter of one, names each parameter that
stays in the call, so that what a caller passes keeps the caller's region.

### `#[no_heap]`

**`#[no_heap]` on a function or a method says that nothing it does, and nothing it calls,
allocates on the heap** (`DZ0437`). (D-0144)

- Each placement that would be the heap is an error at the allocation, with the reason the
  editor shows for it. So is a call that leads to one, pointing at both.
- A value the function builds and keeps is in its region and is fine. A default a literal is given
  goes where the literal does; one built for an array, or in a container, does not have a place,
  and is refused if it allocates.
- A container it is lent grows wherever its caller put it, which may be the heap, so growing
  one is refused.
- A function value it calls must be one known by name, followed through the functions that
  hand it on.
- What C and C++ code allocate inside themselves is not looked into, nor is a path that
  panics.

With `[build] regions = false` every value is the heap's, and every `#[no_heap]` function an
error. Placement may move a value back to the heap in a later release, so marked code may
need changing after an upgrade.

### `#placement`, in `std`

**A container of `std`'s reads where it was placed as `#placement`** (§12.7), in `unsafe`:

- in a constructor, where the value being made goes;
- in a `clone`, where the copy goes;
- in a function returning something that owns memory, where its result goes;
- anywhere else, the heap.

`std`'s containers store it and allocate from it. The compiler checks where the value goes.
What is done with the allocator is the container's to get right, as for anything `unsafe`:
memory taken from it is freed into it, and a copy is built from the copy's own
`#placement`, never the original's allocator, since it may outlive the region its original
is in. A parameter's default cannot be `#placement`, which would make it each caller's
(`DZ0579`). (D-0091)

**A program's own container holds `std`'s**, and is then placed as they are. `#placement`
outside `std` is `DZ0917`.

```dz
struct Pool {
    m_bytes: List<u8>

    pub Pool() {
        m_bytes = List<u8>(4096)     // in this pool's region, its caller's, or the heap
    }
}
```

A container that wants raw memory takes it from C, importing `stdlib.h` itself (§14,
D-0084), as `examples/ownership` does. That memory is C's heap, wherever the container is
placed, and the container frees it in its `drop`.

### Turning regions off

Regions and result placement are on in every build unless the root manifest says
`[build] regions = false` (§3.1). That builds the same program with every value on the
heap: it prints the same, and is there to compare against. `DZ_REGIONS=0` in the environment
does the same for one build, for test suites and benchmarks.
