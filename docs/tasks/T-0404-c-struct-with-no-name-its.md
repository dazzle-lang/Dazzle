---
id: T-0404
title: A C struct with no name of its own, typedef struct { … } Event, is spelled struct Event in the C output
milestone: M7b
status: done
kind: bug
area: interop
---

**Needs no input.** Found 2026-12-06 triaging the report of an agent that built an SDL2 + OpenGL 3.3 game with `dz` on Windows (clang 21 at `C:/LLVM`, MSYS gcc also on the path); the agent never reached it, since SDL2's structs all have a
tag, but a scratch header did at once.

**What it is.** A C struct with no tag, named only by its typedef, is spelled with a tag
that does not exist in the C output:

```c
typedef struct { uint32_t type; int32_t key; } Event;   // the header
```
```dz
fn item6(ev: &t::Event) -> bool { return ev.type == t::EV_QUIT }
```
```c
bool tri__item6(struct Event* ev);   // generated: `struct Event` is undefined in C
```

clang and gcc both reject it ("incomplete definition of type 'struct Event'"), so the
program does not build. A C error in generated code is a compiler bug (invariant 7).

**Why it matters.** `typedef struct { … } Name;` is one of the commonest ways C headers
declare a type: cJSON's helpers, many embedded and single-header libraries, Win32 in
places. Every such type is unusable from Dazzle on this toolchain.

**Why it is this way.** `dz_c` already knows the rule: a struct in `Header::typedef_named`
is spelled by its typedef's name, any other as `struct Name` (`c_struct_name` in
`crates/dz_c/src/types.rs`, around line 176). The list is empty here. It is filled from
`Walker::anon_names`, which `scope` fills for a typedef whose struct `is_anonymous`
(`crates/dz_cppimport/src/clang.rs`). `is_anonymous` asks for an empty spelling, one with a
space (`struct (unnamed at …)`), or `clang_Cursor_isAnonymous`. **The header is parsed as
C++** ([T-0405](T-0405-c-header-read-as-c-so.md)), and in C++ a struct a typedef names
takes that name for linkage, so recent libclang (21 here) spells it `Event` and does not call
it anonymous. Probably libclang versions differ: `crates/dz/tests/api.rs` imports
`typedef struct { int x; int y; } Point;`, but only lists the API, never builds C from it.
Not yet confirmed which of the two changed; reading the cursor's spelling in a test on this
machine settles it.

**What it would take.** Compiler work only (`docs/log/`).

1. Find what libclang 21 reports for the struct cursor (spelling, `clang_Cursor_isAnonymous`,
   `clang_Cursor_isAnonymousRecordDecl`), parsed as C++ and as C.
2. Recognise a typedef-named struct whatever the version says: a struct whose declaration
   has no tag token in the source is anonymous. Reading the C header as C (T-0405) may be
   enough by itself; do not rely on it alone.
3. A `tests/run` program over a header with `typedef struct { … } Name;` and
   `typedef union { … } Name;` that takes one by pointer, by value, and builds one with a
   literal, so the C output is compiled and not only the import listed.

**Done (2026-12-06).** Not the C++ parse: libclang 19 here spells the struct `Event` and
says it is not anonymous **read as C too** (`c-index-test -test-load-source all -x c`), so
T-0405 alone would not have fixed it. `Walker::scope` now also takes a struct as
typedef-named when it has no tag token, which `untagged` reads from where it stands: a
declaration's location is its tag, and with none it is the `struct` keyword that begins its
extent. A tagged struct a macro writes may look untagged, since both places are the
macro's; that is harmless, as only the typedef's name joins the list and the struct is
still named, and spelled, by its tag. `tests/run/c_untagged` takes a struct
and a union with no tag by reference, by value and as a return, builds both with literals,
and keeps a tagged struct beside them spelled `struct Tagged`.

## Where the code is

| What | Where |
|---|---|
| Which structs a typedef names | `Walker::scope`, `is_anonymous` and `untagged` (no tag: the location is the extent's start), `crates/dz_cppimport/src/clang.rs`; `typedef_named` filled after `w.finish()` |
| How C spells the struct | `crates/dz_c/src/types.rs`, the `typedef_named` check |
| The test that missed it | `crates/dz/tests/api.rs`, `vendor/mini.h` (lists the API only); `tests/run/c_untagged` now builds and runs one |
