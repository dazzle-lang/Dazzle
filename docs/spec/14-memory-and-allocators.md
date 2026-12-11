# 14. Memory and allocators

> **No program names an allocator (D-0091, §14.6, T-0159).** The compiler places memory, and
> no constructor in `std` takes an allocator (r104). What follows is the `Allocator` trait and
> the heap beneath it, which are the standard library's own: what `std`'s containers take
> their memory from, in `unsafe` code. A program that wants raw memory takes it from C.

Dazzle has no global allocator baked into the language. Allocation is a library concern
expressed through the `Allocator` trait (§7.6), and **which allocator a value's memory
comes from is the compiler's choice** (§14.6). A container stores the one it was placed
in, which it reads as `#placement` (§12.7). `[DECIDED — D-0091, superseding §18.10]`

```dz
pub trait Allocator {
    fn alloc(&mut self, size: usize, align: usize, loc: SourceLocation = #location) -> ^mut u8 in self@*
    fn realloc(&mut self, p: ^mut u8, old_size: usize, new_size: usize, align: usize,
               loc: SourceLocation = #location) -> ^mut u8 in (self@*, p@*)
    fn free(&mut self, p: ^mut u8, size: usize, align: usize, loc: SourceLocation = #location)
}

pub struct List<T> {
    m_allocator: ^mut Allocator = Allocators::Global

    pub List(capacity: usize = 0, loc: SourceLocation = #location) {
        m_allocator = unsafe { #placement }   // where the compiler put this list
        ...
    }
}
```

- **`&mut self`**: an arena changes on every allocation. `[DECIDED — §18.47]`
- **Sized free**: `free` is told the size and alignment the allocation was made with, so an
  allocator needs no header to remember them, and tracking can check them.
- **`loc`** is the caller's location (§12.7). A container forwards the one it was given, so a
  report names the line that built the container rather than the container's own code.
- `^mut Allocator` is a trait pointer (§7.6), which is what lets one `List<f32>` work
  with any allocator. Unlike other traits' it is **one word**, the allocator's address: each
  allocator keeps the table of its functions as a hidden first field, so a `String` or a
  `List` is 32 bytes, and only a plain struct of the implementation's own module may
  implement `Allocator` (`DZ0587`). `[DECIDED — D-0103]`

**The trait and every allocator are `std`'s alone.** A program that names `Allocator` or
`Allocators` is told they are not `pub` to it (`DZ0301`), and one that reads `#placement` is
refused (`DZ0917`): the compiler places a program's values, `std`'s containers among them,
and ties check every reference into them (§6.7), which an allocator a program held would get
around. `[DECIDED — T-0159, amending D-0047 and D-0091]`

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

`[DECIDED — D-0084, T-0159]`

## 14.1 Why the compiler chooses, rather than a parameter

Odin passes the allocator as a parameter: a procedure that allocates takes `allocator :=
context.allocator`, defaulting to the allocator in the implicit `context` every procedure
receives, which a scope can change for everything it calls. Dazzle first took the same
shape without the context: an explicit parameter defaulting to the heap, so `List(8)` read
cleanly and `List(8, &frame_arena)` was there when needed (§18.10). Either way the choice is
the caller's, and nothing checks it: a value built in a frame arena and kept past the
arena's `reset()` dangles.

D-0091 replaced the parameter in r104. The compiler chooses where memory comes from, ties
make every choice safe, and principle 1 (§1) is kept by showing the choice instead of
writing it: the editor marks each allocation with where it went, and `dz placements` lists
them.

## 14.2 Standard allocators

`std` has two kinds of allocator, both its own: the **heap**, where the compiler puts what it
cannot put elsewhere (§14.6's last row), and the **regions and arenas** it places the rest in
(§14.6). No program names either.

- **The heap** is `malloc` and `free`, with nothing of its own in front of them: the C heap is
  already a good general-purpose allocator, and the platform's tools understand it. An
  alignment stricter than the C heap guarantees is over-allocated, with the heap's own
  pointer kept just before the one handed out.
- **A region** is a pointer bump inside chunks the thread keeps for reuse, released in one
  step when its scope ends (§14.6; `docs/memory.md` has where its memory comes from).

Until r251 `std` also offered programs `Allocators::Global`, the heap, and `Allocators::Temp`,
a per-thread scratch arena a program reset itself; both went with T-0159.

What a frame builds and drops needs no arena of the program's own: the compiler puts it in
the region of the function that builds it, released when that function returns (§14.6).

```dz
fn update(&mut self, dt: f32) {
    let visible = self.cull(&camera)    // in `update`'s region: freed at its end, no bookkeeping
    for &e in visible { e.draw(&mut self.batch) }
}
```

**Memory tracking** is off unless a build turns it on — `dz run --track-memory`, or
`[build] track_memory = true` in the root manifest — and costs nothing when off: it is the
standard library's `TRACK_MEMORY` flag (§12.10), and the tracker does not exist without it. With it:

- every allocation from the heap is recorded with its size, alignment and `loc`;
- **a leak** — still live when the program ends — is reported with the line that allocated it;
- **a double free** panics, naming where it was allocated and where it was first freed;
- **a free the allocator never handed out**, including a region's pointer freed into the
  heap, panics;
- **a free whose size or alignment differs** from the allocation panics;
- **what is freed is poisoned** with `0xDD`, a region's chunks when the region ends among it,
  so a stale read shows.

The last three are mistakes only `std`'s own `unsafe` code can make, since no program frees
into an allocator; a program's mistakes with C's `malloc` are the sanitizers' to find.

**Checking std's trusted clauses.** `std`'s containers write their `kills` clauses by hand
over `unsafe` code, and §6.7's checker trusts them. A debug build tests the half that costs
nothing: a function whose clause leaves a `&mut` input's pointer tie out (`@items`) traps if
the pointer changed by the time it returns — `` `List::push` killed `self@items`, which its
clause does not name ``. `[build] check_trusted = true` adds the other half, for test runs:
on entry it finds every tracked block the input's elements own, by following the words that
point at a live block's start, and on return it traps if one of them was freed or handed out
again, unless the clause kills `[*]`. Each allocation is numbered, so a block freed and
reused at the same address is not taken for the same one. It walks every element on every
call and turns tracking on, so it is for tests, not for builds a person plays.

**`List<T>`** is the growable array, in `std`. Its parameter is `view T`, so a list of
words split from a line, `List<&str>`, is a list too, and a view itself, kept in a local
(§6.7); so are `Deque`, `HashMap`, `HashSet` and `SlotMap`. `List<i32>()` is empty and
allocates nothing; `List<T>(capacity)` has room for `capacity` elements. It doubles when it grows;
`push`, `pop` (a `T?`), `insert`, `remove`, `swap_remove`, `remove_range(from, to)`, `clear`,
`truncate`, `resize` (new elements at their defaults), `reserve`, `shrink_to_fit`, `len`,
`capacity`, `is_empty`; `retain(keep)` keeps the elements a `fn(&T) -> bool` says yes to,
in order, and drops the rest; `append(&mut other)` moves `other`'s elements onto the end;
`reverse`; `b[i]` reads and writes, checked against the length, and `get(i)` and
`get_mut(i)` are a `(&T)?` and a `(&mut T)?`, `none` past the end; `b[a..b]` views a part,
checked, and `slice(a, b)` and `slice_mut(a, b)` are a `(&[]T)?`, `none` where it would
panic (§5.3);
`as_slice()` and `as_mut_slice()` view the elements; `first()`, `last()`, `first_mut()` and
`last_mut()` are a `(&T)?`, `none` when the list is empty, as a map's lookup is (§9.1). It is move-only
unless `T` is copyable, and then a copy copies into a new allocation, wherever the copy is
placed (§14.6).
Every call that may allocate takes `loc = #location`, so tracking names the line that
pushed.

What needs more of the element than the list does is a trait implemented for `List<T>`
with that bound, since a method cannot require more of `T` than its type does — as `sort`
is (§14.4). **`Search<T>`**, for an `Eq` element: `contains(&v)`, and `index_of(&v)`, a
`usize?`. **`Extend<T>`**, for a `Clone` one: `extend(xs)` and `insert_slice(i, xs)` copy a
slice in, and `fill(v)` overwrites every element. The first two grow the list, `kills
self@items` as `push` does, so a view of an element ends there and a slice of the list
itself is refused (`DZ0413`), which growing would free mid-copy; `fill` `kills self[*]`,
ending a view into what an element owned (§6.7, T-0386). A list of `Eq` elements is `Eq`, and of `Hash`
elements `Hash`, so a list can key a map. `[DECIDED — D-0081]`

**`String`** is owned UTF-8 text, in `std`: `String("x")` or `String::from("x")` copy a
`&str`. `push_str`, `push` (a `char`, encoded),
`insert(at, c)`, `insert_str(at, s)`, `remove(at)` (the character there), `clear`,
`reserve`, `byte_len` and `len()` (bytes and characters, §5.3), `capacity`, `is_empty`; `as_str()` borrows the text and
`as_cstr()` borrows it as a C string, since the bytes are always followed by a zero. `==`
compares text, and a copy copies it. `format!("…", args)` builds one from a format string
(§12.9). **Text of up to 15 bytes is kept inside the `String`**, allocating nothing, as
`std::string` keeps it; longer text is where the compiler places the string (§14.6). Short
text moves with its `String`, so a view of it dies when the string moves, and when a list
holding it grows, sorts or swaps (§6.7). `[DECIDED — D-0095]`

**`HashMap<K: Hash + Eq, V>`** maps keys to values, in `std`. `HashMap<K, V>()` is
empty and allocates nothing; `HashMap<K, V>(capacity)` has room for `capacity` entries.
`insert(k, v)` adds or replaces, dropping a replaced value; `replace(k, v)` returns it as a
`V?` instead. A lookup takes the key by reference and follows §9.1 — `get(&k)` is a `(&V)?`
and `get_mut(&k)` a `(&mut V)?`, `none` when the key is absent, so
`let hp = health.get(&id) or return`.
`remove(&k)` returns the value as a `V?`; `contains`, `len`, `is_empty`, `capacity`,
`clear`, `reserve`. `get_or_insert(k, default)` is the value for `k` as a `&mut V`, after
adding `default` when `k` was not there — counting in one lookup. `retain(keep)` drops the
entries a `fn(&K, &mut V) -> bool` says no to, asking each once. A loop visits every entry:
`for k, &v in m`, or `for k, &mut v in m` to change the values (§10.4) — keys stay
read-only — and `keys()`, `values()` and `values_mut()` visit one side. By slot works too:
`for s in 0..m.slot_count()` with `m.key_at(s)`, `m.value_at(s)` or `m.value_at_mut(s)`,
each `null` for an empty slot. The order is the table's, which is no particular one. It is
move-only unless `K` and `V` are both copyable. It is a SwissTable: a control byte per slot
holds seven bits of the hash of the entry there, a lookup compares eight of them at once
and a key only where they match, and the table doubles at seven eighths full. Removal may
leave a marker that later probes pass, cleared when the table is next rebuilt.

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
there), `retain`, `clear`, `reserve`, `len`, `is_empty`, `capacity`, and `for &v in set`. A
`HashSet<String>` also answers `contains_str` and `remove_str` (**`StrSet`**). It is
move-only unless `T` is copyable. `[DECIDED — D-0081]`

**`BinaryHeap<T: Ord>`** is a priority queue, in `std`: `pop()` takes out the **largest**
element as a `T?`, as C++'s `priority_queue` and Rust's `BinaryHeap` do, and `peek()` is a
`(&T)?` to it, `none` when the heap is empty. `BinaryHeap<T>(capacity)`, or
`BinaryHeap<T>(items)` to build one from a `List<T>` in place; `push(v)`, `len`,
`is_empty`, `capacity`, `clear`, `reserve`, and `as_slice()`, the elements in the heap's
own order. Equal elements come out in no particular order. It is move-only unless `T` is
copyable. For the smallest first, each element goes in a **`Reverse<T: Ord>`**, whose one
field, `value`, it orders the other way round: `BinaryHeap<Reverse<Node>>`, with
`Reverse<Node>{ value: n }` pushed and `.value` read from what `pop` gives. A `Reverse` is
copyable when `T` is. `[DECIDED — D-0098]`

```dz
let mut open = BinaryHeap<Reverse<Node>>()
open.push(Reverse<Node>{ value: start })
let node = (open.pop() or return).value      // the smallest
```

**`Deque<T>`** is a double-ended queue, in `std`: a growable ring buffer, so taking from
the front costs what taking from the back does, where a `List` moves every element.
`Deque<T>(capacity)`; `push_back(v)` and `push_front(v)`; `pop_back()` and `pop_front()`,
each a `T?`; `front()` and `back()`, each a `(&T)?`, and `front_mut()` and `back_mut()`, a
`(&mut T)?`, `none` when the queue is empty (§9.1); `d[i]`, the `i`th element from the front,
checked against the length; `len`, `is_empty`, `capacity`, `clear`, `reserve`, and `for &v
in d`, front to back. Its elements wrap round its buffer, which `tie [*] = m_data[*]`
already covers, since `[*]` on a pointer field names the whole array (§6.7). It is
move-only unless `T` is copyable; a copy's elements start at the front of its own buffer.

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
`BitSet(capacity)`; `insert(n)` (whether `n` was new), `remove(n)` (whether it was there),
`contains(n)`, all taking a `usize`; `len` (a population count), `is_empty`, `capacity`,
`clear`, `reserve`; `union_with(&other)`, `intersect_with(&other)` and
`difference_with(&other)`, on sets of any two lengths; `==`, which compares the integers
held, not how far each set has grown; and `for n in set`, the integers in increasing order.
It is copyable. Its counts come from three methods every **integer** has, with Rust's names:
`count_ones()`, `trailing_zeros()` and `leading_zeros()`, each a `u32`, counted on the bits
of the type's own width, so `(-1 as i8).count_ones()` is 8 and the two counts of zeros of
`0` are the width.

```dz
let mut visited = BitSet(width * height)
visited.insert(cell)
if !visited.contains(next) { ... }
```

**`SlotMap<T>`** holds values that are added and removed in any order and named by a
**`Key<T>`**, in `std`. It is what to use where a struct would keep a reference to
something it does not own — an entity, a node, a connection — which a field cannot be
(D-0003). `insert(v)` returns the value's key. `get(k)` is a `(&T)?` and `get_mut(k)` a
`(&mut T)?`, `none` once the value is removed (§9.1), so `let e = enemies.get(target) or
return`; `remove(k)` returns the value as a `T?`; `contains`, `len`, `is_empty`,
`capacity`, `clear`, `reserve`. `retain(keep)` drops the values a `fn(Key<T>, &mut T) ->
bool` says no to, asking each once. `for k, &v in m` and `for k, &mut v in m` visit every
value with its key; `values()` and `values_mut()` are the values alone as a slice, and
`key_at(i)` is the key of `values()[i]`. The values sit together in one array in no
particular order — removing one moves the last into its place, which no key notices. It is
move-only unless `T` is copyable; a copy's keys are the original's.

A `Key<T>` is a slot index and that slot's version: eight bytes, copyable, `Eq`, `Hash` and
`Format` (`3v1`), so it can be kept in a field, key a `HashMap` and be written to a file.
It owns nothing. Removing a value moves its slot's version on, so every key to it reads as
absent from then on — also after the slot holds a new value, until the version comes round
again, after 2³¹ reuses of that one slot. `T` is checked: a `Key<Enemy>` is not a
`Key<Bullet>`. `Key<T>()` is the null key, which no map holds, and `is_null()` asks for it;
`Key<T>(index, version)` rebuilds a key from what `index()` and `version()` read.
`[DECIDED — D-0083]`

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
Floats do not implement `Hash`, since `NaN != NaN` would break that promise. `String`
hashes as its text. A struct combines its fields' hashes with `hash_combine(seed, h)`.

A reference to a value that is not a place — `m.get(&7)`, `&make()` — refers to a
temporary holding the value until the end of the enclosing block, and the literal takes its
type from what the reference is wanted to point at.

**A container's elements live in its home** (§6.7): what `push` or `insert` is given is
built where the container is, and what `pop` or `remove` hands back is still there, which
their `sends` and `in self@home` say. A container keeps the allocator it was placed in, which
is how a function lent one builds into it (§14.6). `[DECIDED — D-0097]`

Other allocators — an arena, a pool, a free list — are ordinary Dazzle structs implementing
the trait, which a program's own container can take memory from in `unsafe` code. Asking the
compiler to place values in one, under a memory budget or with no heap, is open (T-0143).
An allocator that can grow or shrink a block without moving it says so with
`resize_in_place(p, old_size, new_size, align) -> bool`, `false` by default: an arena can
for its last allocation, by moving its bump. It is how a `List` of values that cannot move as
bytes grows in a region without copying them.

## 14.3 Placement primitives

Container authors need to construct, destroy and move values in raw memory. Three
intrinsics:

```dz
construct(dst, args...)   // in-place construct dst from args (or copy-construct from a value)
destroy(dst)              // run dst's drop, leave the storage raw
move_out(dst)             // the value, moved out; the storage is left raw, as after destroy
```

They compile to C++ placement `new`, an explicit destructor call, and a move followed by
one. They are the only place in the language where a value can be observed in a
not-yet-constructed state, so all three are `unsafe` (§5.2), as are `memcpy` and `memmove`.
`move_out` is how `List::pop` returns an element, and how growing a list of move-only
elements carries them to the new memory. `[DECIDED — §18.16, §18.50]`

Beside them, two that copy bytes: `memcpy(dst, src, n)` copies `n` bytes between places
that do not overlap, and `memmove(dst, src, n)` between places that may — what shifts a
list's tail along by a slot. Both are `unsafe`, and `dst` must be a pointer that may be
written through. Copying bytes is a copy only for a type `T::is_trivially_copyable` says
yes to. **It is a move for any type `T::is_relocatable` says yes to**, when the source is
then forgotten, never dropped or read: every type Dazzle defines, since a Dazzle move is its
fields' moves and a reset of the source, never code of the program's own. Not an imported C++
class with a destructor, whose move constructor is C++ code, nor an opaque C handle. `List`
grows, shifts and appends with one `realloc`, `memmove` or `memcpy` for a relocatable
element, `Deque` grows with two copies of its ring, and `HashMap` moves each entry into
its new table with one; any other element moves with `construct` and `move_out`, one at a
time. Moved as bytes, a
value leaves no reset source behind, so no `drop` runs on one. `[DECIDED — D-0105, revising
D-0081]`

## 14.4 The standard library: `std`

The standard library is **one module, `std`**, carried by the compiler as Dazzle source:
the language's traits (`Drop`, `Clone`, `Eq`, `Ord`, the operators, `Iterate`, `Format`,
`ImplicitAs`), the allocators, the containers and the math below. Its names are flat — `std::String`,
`std::List`, `std::Vec2` — with one declaration to a file, as any project may organise
itself (§3.1). A module names it in its manifest like any dependency, and usually opens it
(§3.2):

```toml
[dependencies]
std = { open = true }       # String, Vec2, Allocators — and std::Vec2 where needed
```

Every declaration the language itself relies on lives here, and the compiler reaches those
without the program naming them: a `for` over a `List` or a `println!` of a `Vec2` works in a
module that does not list `std`, which simply cannot write `List` or `Vec2` itself. Only what
a program uses is instantiated and emitted, so a flat, always-present library costs a
program nothing it does not call.

The name `std` is reserved: a project named `std`, or a dependency key `std` with a `path`,
is an error. `[DECIDED — §18.57, superseding §18.23 and §18.55]`

**`take(&mut x)` and `replace(&mut x, v)`** move a value out of a place the caller lends,
leaving its defaults or `v` (§6.4, D-0141). A module's own declaration of either name is
the one its bare name means, as for any opened dependency; `std::take` names `std`'s.

**The math** holds:

- **Constants** `PI`, `TAU`, `E` (`f32`) and `PI_F64`.
- **`Float`**, implemented by `f32` and `f64`, and **`Integer`**, implemented by every integer
  type, both without an `impl`. Their methods are called on the number: `x.sqrt()`,
  `angle.sin()`, `t.lerp(to, 0.5)`, `hp.clamp(0, max)`, `seed.wrapping_mul(31)`,
  `a.checked_add(b)` (a `T?`), `n.saturating_sub(1)`, `mask.count_ones()`,
  `bits.trailing_zeros()`, `bits.leading_zeros()` (each a `u32`). Plain integer arithmetic wraps on
  overflow (§5.1) — `hash_combine` relies on it; these methods are how a program asks for
  anything else. A method
  of the wrong kind of number is an error that says which kind has it.
- **`Number`**, implemented by every integer and float type, and required by both `Integer`
  and `Float`: the bound for code that works on either kind. `x.to_f64()`, and
  `lo.uniform(hi, bits)`, a value in `[lo, hi)` chosen by 64 random bits — what `Random`
  is built on, and what any other generator can use.
- **Vectors** `Vec2`, `Vec3`, `Vec4` of `f32`, and **`Vec2i`**, **`Vec3i`** of `i32`, with
  `+`, `-`, unary `-`, `==`, `* scalar` and `/ scalar` (component-wise `*` for the float
  ones), and methods: `dot`, `length`, `normalized`, `distance`, `lerp`, `min`, `max`,
  `cross` and `reflect` on `Vec3`, `perp`, `angle` and `rotated` on `Vec2`. The integer
  vectors are `Hash`, so a grid position keys a `HashMap`.
- **`Quat`**, a rotation, identity at its defaults: `Quat::from_axis_angle`,
  `Quat::from_euler`, `rotate` (also `q * v`), `q * q`, `normalized`, `conjugate`, `slerp`,
  `to_mat4`.
- **`Mat4`**, **column-major** and acting on column vectors: `m * v`, `projection * view *
  model`, `cols[3]` the translation — the OpenGL, GLSL and glm convention, right-handed.
  `Mat4::identity`, `translation`, `scaling`, `rotation`, `perspective` and `orthographic`,
  `look_at`, `transform_point`, `transform_vector`, `transpose`, `determinant`, and
  `inverse` (a `Mat4?`, `none` when singular). Its layout is what OpenGL, Vulkan, Direct3D,
  Metal and SDL3's GPU API read as it is. raylib's `Matrix` is the same matrix stored in
  the transposed order, so converting to it is a copy field by field, never a cast.
- **`DepthRange`**, the last argument of `perspective` and `orthographic`, with no default:
  `.MinusOneToOne` for OpenGL and raylib, `.ZeroToOne` for Vulkan, Direct3D, Metal and
  SDL3's GPU API. The wrong one still draws, with geometry near the camera clipped away, so
  it is written at every call; a program fixed to one API names it once in a `const` or
  picks it with `#if` (§12.10). `[DECIDED — D-0086]`

Methods rather than free functions throughout, since there is no overloading (§18.5) and
one name must work across `f32`, `f64` and every vector: `a.lerp(b, t)` is the same call on
each. There is no generic `Vec3<T>`; the associated-type projection one would need now
exists (§8.5).
`[DECIDED — §18.55]`

**Time** holds:

- **`Duration`**, a span to the nanosecond that is never negative: `Duration::from_secs`,
  `from_millis`, `from_micros`, `from_nanos`, `from_secs_f32`/`f64`; `as_secs`, `as_millis`,
  `as_micros`, `as_nanos`, `as_secs_f32`/`f64`, `is_zero`; `+`, `-` (stopping at zero), `==`,
  the comparisons, and `Hash`.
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
operations, literals included: `is_empty`, `starts_with`, `ends_with`, `find` and `rfind` (a byte
offset, `usize?`), `contains`, `trim`, `trim_start`, `trim_end`, `strip_prefix` and
`strip_suffix` (a `(&str)?`, `none` when the text does not start or end so), `split_once(sep)`
(the text before and after the first `sep`, a `(&str, &str)?`), `split(separator)`,
`split_whitespace()` and `lines()` (iterators of `&str` views), `eq_ignore_ascii_case`,
`replace(from, to)`, `to_ascii_lowercase`, `to_ascii_uppercase`, `repeat(n)` (new
`String`s), and `parse_i64`, `parse_u64`, `parse_f64`, `parse_f32` — the whole text as a
number, or `none` for anything else, including surrounding spaces and a value that does not
fit. Pieces are views of the text they came from, never copies. **`Join`** writes pieces
with a separator between them into a new `String`: `names.join(", ")` on a `&[]&str`, a
`List<const &str>` or a `List<String>`.

```dz
let text = File::read_text(&config) or return
for line in text.lines() {
    if line.trim().starts_with("#") { continue }
    for field in line.split("=") { … }
}
let volume = setting.trim().parse_f32() or 1.0
```

`[DECIDED — §18.71, D-0081]`

**Sorting.** `xs.sort()` orders a `List` of anything `Ord` by `<` — through the `Sort`
trait — and `xs.sort_by(before)` by any strict order, a `fn(&T, &T) -> bool`; `xs.swap(i,
j)` exchanges two elements. The sort is an introsort, as `std::sort` is: quicksort, with
insertion sort for short runs and a heapsort once quicksort splits badly. It allocates
nothing, is `n log n` at worst, and is not stable. `String`, `&str` and `Path` are `Ord` by
their bytes, which for UTF-8 is code-point order, not a language's alphabetical one. `[DECIDED —
§18.70]`

**`Random`** is one generator per thread, called through its type with no value to hold:
`Random::next_u32()`, `next_u64()`, `next_f32()` and `next_f64()` (the floats in `[0, 1)`),
`Random::range(lo, hi)` for any `Number` in `[lo, hi)` — `Random::range(1, 7)` is a die,
`Random::range<f32>(-1.0, 1.0)` a float — `Random::chance(p)`, and `Random::unit_vec2()` and
`unit_vec3()`, directions spread evenly. It seeds itself from the clocks on first use, so
runs differ; `Random::seed(n)` makes this thread's numbers repeat exactly. The generator is
SplitMix64: fast and well distributed, and not for cryptography. `[DECIDED — §18.67]`

**Text is UTF-8.** A `&str` views UTF-8 bytes and a `String` owns them; a character outside
ASCII takes two to four bytes, so every length and position says its unit (§5.3):
`byte_len` and `len()`, `byte(i)` and `char(n)`, `cut_bytes(a, b)` and `cut_chars(a, b)`,
each with a `get_` or `slice_` twin that gives `none` where it would panic.
Characters are decoded as they are read:

- `s.chars()` — or `for c in s` on a `String`, or `Chars(text)` on any `&str` — steps
  through the characters as `char`s. A byte that is not valid UTF-8, which only the
  unchecked `bytes as &str` can produce, reads as U+FFFD.
- `pop()` (the last character, a `char?`), `is_char_boundary(i)`, the cuts by bytes (a
  panic, or `null`, when an end falls inside a character) and `truncate(len)` (a panic
  inside one), so text is never cut into invalid bytes.
- `insert(at, c)`, `insert_str(at, s)` and `remove(at)` (the character starting there)
  change a `String` in place, and panic when `at` is not where a character starts.
- `String::from_utf8(bytes)` copies bytes that are valid UTF-8, `none` otherwise.
- A `char` formatted with `{}` is written as UTF-8, as a `&str` is.

Positions that `find`, `split` and the rest hand back are bytes, which is a step to reach.
Reaching a character by its number, `len()` and the `_chars` methods read the text from the
start, so they take time in proportion to the position: they are methods that say so, never
`s[i]`. `[DECIDED — §18.69, D-0100]`

**A C string from text.** A `&str` has no zero after it, so it is not a `&cstr`; a literal
is, as a `const &cstr` (§5.3). A `String` keeps a zero after its bytes, and `as_cstr()`
borrows the text as a `&cstr` tied to the `String`, with no copy — so text from anywhere
reaches a C function through one. Passed as an argument, a `String` or a `Path` *is* one,
through `std`'s `ImplicitAs<&cstr>` (§7.2):

```dz
let owned = String(name)
rl::LoadFileText(owned)                        // the same as owned.as_cstr()
rl::DrawText(format!("hp {}", hp), 8, 8, 20, rl::RED)
```

`rl::LoadFileText(String(name).as_cstr())` is the same, since a temporary lives to the
end of its statement; binding that `&cstr` with `let` keeps a view of a temporary, which is an
error (`DZ0407`, §6.5). `[DECIDED — D-0039, D-0081, D-0089]`

**Files** are reached through three types, and no free functions:

- **`Path`**, a place in the file system, owning its text. `Path("assets") / "hero.png"`
  and `join` build one; a `\` becomes `/` and a trailing `/` is dropped, so the same text
  works on every platform, and an absolute part (`/…`, `C:/…`) replaces what it is joined
  to. `file_name`, `stem`, `extension`, `parent`, `with_extension`, `is_absolute`, `as_str`
  and `as_cstr` (for a C API) read it without touching the disk; `exists`, `is_file`,
  `is_dir` and `modified` (the last write, as a `Duration` since the Unix epoch) ask the
  disk. `==`, `<` and `Hash` compare the text.
- **`File`**, an open file: move-only, closed when dropped. `File::open(&path, mode)` with a
  `FileMode` of `.Read`, `.Write` (created or emptied), `.Append` or `.ReadWrite`; then
  `read(buf)` (0 at the end), `write(data)`, `seek(position)`, `position()`, `size()`,
  `flush()`. The whole-file functions are what most code wants: `File::read_bytes`,
  `File::read_text` (UTF-8, checked), `File::write_bytes`, `File::write_text`, and
  `File::remove`.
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

Every call that touches the disk is fallible (§9), and its error's `code` is an `IoError`:
`NotFound`, `PermissionDenied`, `AlreadyExists`, `InvalidData` or `Other`. Paths are UTF-8
everywhere, including on Windows. `[DECIDED — §18.68]`

**The process**: `Process::args()`, the command line as a `List<String>` with the program
first, in UTF-8 on every platform; `Process::env(name)`, a variable as a `String?`; and
`Process::exit(code)`, which flushes output and ends the program at once, without dropping
what is still alive — returning from `main` is the normal way to end.

## 14.5 Handles: `Rc`, `Weak` and `Box`

Game code shares things — a texture drawn by many sprites, an entity several systems
track — and a raw pointer is the wrong tool for it (§5.2). The standard library has three
**handles**, each holding a value in an allocation of its own, as `List` holds its elements:

| Handle | Owns | Copying it | The value is dropped |
|---|---|---|---|
| `Rc<T>` | a share | shares the value, counting one more owner | with the last `Rc` |
| `Weak<T>` | nothing | refers to the same value | never by a `Weak` |
| `Box<T>` | all of it | not allowed: move-only | with the `Box` |

Many values of one kind, made and removed by one owner and referred to from everywhere —
the entities of a level, the nodes of a graph — are better kept in a `SlotMap` (§14.4).
Its `Key` is a plain eight-byte value with no count to keep, the values sit together, and
one dies when its owner removes it rather than when the last `Rc` to it goes.

```dz
let tex = Rc<Texture>(load("hero.png"))       // on the heap: a Weak can outlive any scope
let other = tex                                // tex.count() is now 2
let watch = Weak<Texture>(&tex)                // does not keep it alive
let node = Box<Node>(Node{ value: 1 })
```

**A handle may be `null`**, referring to nothing, exactly as a pointer may. `null` is every
handle's default and what a moved-from one is left as, so a field of a handle type is
written `texture: Rc<Texture> = null`. `h = null` releases this handle — for an `Rc`, one
share, and the value only if it was the last. A `Weak` is also `null` once no `Rc` owns
its value: dropping the last `Rc` makes every `Weak` to it read as `null` at once, which is
how an asset owner unloads something others still refer to.

**Its value is reached as a pointer's is**, and never with a bare `.`: `h == null` and
`h != null` test it, `h or …` gives a reference to the value (§9.4), and `if let` binds it
with `v`, `&v` or `&mut v`. `&mut` needs the handle itself in a writable place.

```dz
if let &mut t = sprite.texture { t.width = 64 } else { use_placeholder() }
let target = self.target or return             // a Weak: `return` if the entity is gone
```

**While the value is used, it cannot be freed.** `or` and `if let` on an `Rc` or a `Weak`
first take a strong `Rc` of their own, held until the `if let` block ends, or for `or` until
the enclosing block does. Whatever the code does meanwhile — sets the handle to `null`, or
removes the last other `Rc` from a map — the value outlives the reference:

```dz
if let &mut t = self.texture {
    self.texture = null        // releases this handle; the value is still held
    t.width += 1               // fine
}                              // dropped here, if that was the last owner
```

That costs one count up and one down per `or` or `if let`: plain integers, not atomics, in
a program that runs nothing at the same time; in one that does, atomics, and there is no
`Arc`: an `Rc` crosses into parallel code and is checked by type (§22.4).

**A `Box`'s value is in the box**, its `@value` (`tie @value = m_ptr[*]`). A `Box` has no
second owner to take, so a reference `or` or `if let` takes to its value is a view in
`self.node@value`, and emptying, replacing or moving the box ends it, as assigning a
`String` ends a view of its text (§6.7). The mistake is a compile-time error, not freed
memory:

```dz
if let &n = self.node {
    self.node = null           // error DZ0413 below: this write kills `self.node`
    println!("{}", n.name)     // `n` points into `self.node@value`
}
```

A clause names what is inside the value through the tie: a function changing the boxed
node's name declares `kills self.node@value.name@text`. `[DECIDED — D-0094, revising
§18.62]`

**Two `Rc<T>`s hold one value only if they may come from one `Rc<T>(…)`.** Each
`Rc<T>(…)` written in the program is a *birthplace*, and the compiler works out, over the
whole program, which birthplaces each handle may come from. It follows a handle through
locals, through fields of the program's structs (one field is one set, whatever value holds
it), through the parameters and results of functions, constructors and non-virtual methods
called by name, and through `clone`, `guard` and `Weak`. A handle put anywhere else (a `List`
or other container, a tuple, a static, a type parameter, a function value, a closure, a
`virtual` or trait method) may afterwards be any handle put in such a place, or one made
where the compiler cannot see. Nothing is written for it, and nothing runs.

The ties check (§6.7) takes the value every `Rc<T>` and `Weak<T>` of one birthplace holds as
one place. A view through one is ended by a kill through another that may share a
birthplace with it, and a call given two such, one to change, is refused as a call given one
list twice is:

```dz
let mut a = Rc<List<String>>(List<String>())
let mut b = a.clone()
if let &mut dst = a {
    if let &src = b {
        append_copy(&mut dst, &src)    // error: `src` may be the list `dst` grows
    }
}
```

Made by two `Rc<List<String>>(…)`s and never put in one place, `a` and `b` hold two lists,
and the same call is accepted. Two elements of one `List<Rc<T>>`, or two handles one helper
made, may still hold one value. `[DECIDED — D-0164, the user's call, 2026-12-11]`

**A call may write that value too**, and no `kills` says so, since in the callee's body the
value is no parameter's either. So a call ends a view into the value of every `Rc<T>` that
may share a birthplace with one it may write: given a handle through `&mut` or by value, or something holding one so; given
a closure that captures one other than through `&`; calling a `view fn` whose captures it
does not know; or **running a function that writes through any `Rc<T>`**, however it came by
the handle. A function lent an `Rc` through `&` may clone it and write through the clone, or
write through one it keeps in a `#[thread_local]` static, so the compiler works out from the
bodies, over the whole program, which `Rc` values each function writes, itself or through
what it calls, drops or is given to call. Nothing is written for it. `std`'s own functions
write none. What dies is what the value owns, as when one field is written: a view of a plain
field stays. `[DECIDED — D-0162]`

```dz error=DZ0413
struct Unit {
    pub name: String
}

fn rename(other: &mut Rc<Unit>) {
    if let &mut m = other {
        m.name = String::from("z")
    }
}

fn main() {
    let rc = Rc<Unit>(Unit{ name: String::from("a name too long to be kept in place") })
    let mut other = rc.clone()
    if let &n = rc {
        let text = n.name.as_str()
        rename(&mut other)             // `other` is `rc`: it frees what `text` views
        println!("{}", text)           // error
    }
}
```

It costs nothing at run time. The price is a rare refusal: a view into one `Rc<Texture>`'s
value kept across a kill through a different `Rc<Texture>`, fixed by copying out what is
kept. Handles of different types, an `Rc<List<String>>` and an `Rc<List<i32>>`, are apart.
`[DECIDED — D-0094]`

**`Nullable`** is the trait behind this, and any type may implement it: `is_null`,
`guard` — what `or` and `if let` hold for the duration, itself `Nullable` — and `ptr`, the
value's address or `null`. `Rc` and `Weak` guard with an `Rc`; `Box` with an `Unguarded`,
which holds nothing.

**A handle to a derived struct converts to a handle to its base**, as a reference does
(§7.3): an `Rc<Button>` is accepted where an `Rc<UiElement>` is wanted, sharing the same
count, and likewise `Weak`. `[DECIDED — §18.64]`

**A `Box` is one word**, its value's address, as C++'s `unique_ptr` is. The allocator the
value came from is in the allocation, in the word before the value, and the box drops and
frees the type it holds, or, when that type has a `virtual` method (§7.3), the type the
value was made as, which its vtable names. So **a `Box<Button>` converts to a
`Box<UiElement>` only when `UiElement` has a `virtual` method**, its own or a base's
(`DZ0588`): with none, dropping it would free only a `UiElement`. An `Rc` keeps the type
its value was made as in its allocation, and converts to any base. `[DECIDED — D-0104,
amending §18.64]`

Not yet: a handle to a trait object. `[DECIDED — §18.62]`

There is no `Arc<T>`: an `Rc` crosses into parallel code itself, with atomic counts (§22.4).

**A cycle of `Rc`s leaks, and that is safe.** Two values whose `Rc`s point at each other keep
each other's count above zero, so neither is dropped. That is a leak, not undefined
behaviour: nothing is read after it was freed, and nothing is freed twice. A back link, such
as a parent or a `prev`, is a `Weak`, which keeps nothing alive. A build with `track_memory`
names a leaked cycle at exit: each value on it, by the line that made it, and which link to
make a `Weak`. Release builds pay nothing. The language could refuse the writes that close a
cycle, but only by also refusing correct code that links a shared node in place, so it does
not, as Rust does not. `[DECIDED — D-0122]`

## 14.6 Placement by the compiler

**No program names an allocator.** No constructor takes one, no function passes one on,
and the allocators are `std`'s own (§14, T-0159). The compiler puts each value in the most
efficient place it can prove safe, the heap last. `[DECIDED — D-0091]`, superseding the
explicit allocator parameter (D-0010, §14.1) and `Allocators::Temp` in user code (D-0047).

| The value | Its memory |
|---|---|
| never leaves its scope | that scope's **region**, released in one step when the scope ends |
| is returned | **wherever the caller wants the result**, passed to the function out of sight |
| is the contents of a container emptied only all at once | an **arena that container owns**, reset when it is cleared (so far a private `List` field: T-0120) |
| never leaves its scope, but another thread may grow it | that scope's **shared region**, which any thread may grow, released with the scope (§22.6) |
| anything else | **the heap** |

- **A placement is checked like a reference** (§6.7): a region is a tie that dies when its
  scope ends, so a placement that would leave a value in memory that dies too soon fails the
  check, and the value goes to the heap. No placement changes what a program does when it
  runs; `#[no_heap]`, below, is the one place it can decide whether a program compiles.
- **What code running at the same time receives** is never in a region another thread may
  be growing (§22.6): what it is lent `&mut` is in a shared region, what it is given by
  value on the heap, and what it makes in the worker's own region pool.
  `[DECIDED — D-0096, D-0161]`
- **A value's owned parts live where the value lives.** A constructor and `clone` build into
  wherever `self` is placed.
- **A copy is a value of its own**, placed like any other, never where the value it copies
  lives: `let names = other.names` or `counts.insert(word, 1)` builds its copy in a region
  when it outlives none. A copy made by assignment, or by C++ code the compiler does not see,
  is on the heap. `[DECIDED — D-0091, T-0140]`
- **A value stored into a container lives where the container lives**: what
  `names.push(…)` or `map.insert(…)` is given, when the container is a local of the
  function. Taken back out (`pop`, `remove`) and kept somewhere the region cannot follow, or
  lent with the container to a call whose clauses hand it on, it goes to the heap instead,
  or with the container to a home that outlives where it goes (D-0097).
- **A function lent a container builds into its home**: what it hands a container it was
  lent, by a call whose `sends` puts it there (`names.push(String::from("x"))` in a function
  given `names: &mut List<String>`), is built with the allocator the container keeps, read
  from the container at run time, so it lives wherever the caller put the container. A
  caller that lends a container to a function of the program's own then takes it to hold
  values in its own region, and places it so that what leaves it, by a `sends` or an
  `in x@home` result, outlives nothing: in the region of the outermost block it goes into,
  or the heap. `[DECIDED — D-0097, T-0150]` Built on every pass of a
  loop, it goes there only when the container keeps everything it is given, so the region
  grows no faster than the container: a map does when each insert follows a lookup of the
  same key that found nothing, which replaces nothing. `[DECIDED — D-0091, T-0145, T-0149]`
- **A value assigned to a local lives where the local lives**, as a `let`'s does, and so
  does each part of a tuple `let`. Built on every pass of a loop the local outlives, it goes
  there only when the local grows from itself: every assignment holds the value it
  replaces, as `lhs = Expr::Binary{ lhs: Box(lhs), rhs: Box(rhs) }` does, and
  nothing else drops or gives away what the local holds. Nothing a pass makes then dies
  before the region does, so a parser's nodes go into the region of the statement they
  belong to. `[DECIDED — D-0091, T-0146]`
- **Every function that returns something owning memory** takes where its result goes,
  out of sight: free functions, methods, trait methods, `virtual` methods and their
  overrides, and function values alike. A function called from C or C++ returns on the
  heap.
- **Anything passing through code the compiler cannot see** — a C or C++ call, a pointer
  stored in a struct — goes to the heap, as do `Rc`, `Weak` and statics. A `Box`'s
  contents go where the `Box` goes.
- **A drop that only frees is not run** when the region frees everything the value owns:
  the type's drop, proven for each instance, does nothing but give memory back (`String`,
  `List<i32>`, `List<String>`; not `File`, which closes a handle, nor `Rc`), the value was
  built whole in the region, everything put into it since was too, and nothing has replaced
  a part of it. No program can tell. `[DECIDED — D-0091, T-0118]`
- **The choice is shown, not written**: hovering an allocation, or the variable it
  initialises, names where it went and why ("heap: popped elements leave `queue`"), and
  says when its drop is skipped; `dz placements` lists every one. Hovering a function, or a
  by-value parameter of one, names each parameter that stays in the call, so that what a
  caller passes keeps the caller's region.
- **`#[no_heap]` on a function or a method: nothing it does, and nothing it calls, allocates
  on the heap** (DZ0437). Each placement that would be the heap is an error at the
  allocation, with the reason the editor shows for it, and so is a call that leads to one,
  pointing at both. A value the function builds and keeps is in its region and is fine; a
  container it is lent grows wherever its caller put it, which may be the heap, so growing
  one is refused; a function value it calls must be one known by name, followed through
  the functions that hand it on. What C and C++ code allocate inside themselves is not
  looked into, nor is a path that panics. With `[build] regions = false` every value is the
  heap's, and every `#[no_heap]` function an error. Placement may move a value back to the
  heap in a later release, so marked code may need changing after an upgrade.
  `[DECIDED — D-0144]`
- **A memory budget, a module with no heap, or a target with none** is not expressible yet.

**A container of `std`'s reads where it was placed as `#placement`** (§12.7), in `unsafe`:
in a constructor, where the value being made goes; in a `clone`, where the copy goes; in a
function returning something that owns memory, where its result goes; anywhere else, the
heap. `std`'s containers store it and allocate from it. The compiler checks where the value
goes; what is done with the allocator is the container's to get right, as for anything
`unsafe`: memory taken from it is freed into it, and a copy is built from the copy's own
`#placement`, never the original's allocator, since it may outlive the region its original
is in. A parameter's default cannot be `#placement`, which would make it each caller's
(`DZ0579`). `[DECIDED — D-0091, r104, r105]`

**A program's own container holds `std`'s**, and is then placed as they are:

```dz
struct Pool {
    m_bytes: List<u8>

    pub Pool() {
        m_bytes = List<u8>(4096)     // in this pool's region, its caller's, or the heap
    }
}
```

`#placement` outside `std` is `DZ0917` (T-0159). A container that wants raw memory takes it
from C, importing `stdlib.h` itself (§14, D-0084), as `examples/ownership` does; that memory
is C's heap, wherever the container is placed, and the container frees it in its `drop`.

Regions and result placement are on in every build unless the root manifest says
`[build] regions = false` (§3.1), which builds the same program with every value on the
heap: it prints the same, and is there to compare against. `DZ_REGIONS=0` in the
environment does the same for one build, for test suites and benchmarks. Owner arenas cover so far a private `List` of owning values that its struct only
reads, pushes to and clears, filled by a caller in the struct's own module through a local
(T-0120). A `virtual` method's result is placed by the signature of the base that declares
it, for every override alike (T-0141).
