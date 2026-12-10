# 15. C++ interoperability

This is a headline feature, not an afterthought. Dazzle emits C (§16), so **a C header is
included and called directly** in the generated source: no wrappers, no shims, no ABI
marshalling, no overhead. **A C++ header is reached through C** (D-0145, D-0146): `dz` writes
an `extern "C"` wrapper over each of its functions, methods, constructors and destructors,
compiles them with the C compiler's C++ mode, and the C output calls the wrappers (§15.6).
Either way, a program writes the same thing: the importer's only job is to teach the type
checker what the header contains.

## 15.1 Importing a header

A C or C++ library is **vendored as source and built by `dz`** — no Makefiles, no binaries
to find for each platform. Its recipe says which files to compile and how, or names the
library's own CMake build (below), and lives in the `dazzle.toml` of the module that uses
it:

```toml
[cpp.libs.raylib]
root         = "vendor/raylib"          # the paths below are relative to this
sources      = ["src/rcore.c", "src/rshapes.c", "src/rtextures.c", "src/rtext.c",
                "src/rmodels.c", "src/raudio.c", "src/utils.c"]
include_dirs = ["src"]
defines      = ["GRAPHICS_API_OPENGL_33"]
import       = ["raylib.h"]              # what Dazzle code sees: see below

[cpp.libs.raylib.target.windows]        # added to the above when building for Windows
sources   = ["src/rglfw.c"]
defines   = ["PLATFORM_DESKTOP"]
link_libs = ["opengl32", "gdi32", "winmm"]

[cpp.libs.raylib.target.macos]          # a macOS system library is a framework
frameworks = ["Cocoa", "IOKit", "CoreVideo", "OpenGL"]

[cpp.libs.rgfw]                         # a single-header library: no source to write
root         = "vendor/rgfw"
header       = "RGFW.h"
include_dirs = ["."]
defines      = ["RGFW_IMPLEMENTATION"]

[cpp.libs.jolt]                         # a library that ships binaries instead
include_dirs = ["vendor/jolt/include"]
lib_dirs     = ["vendor/jolt/lib"]
link_libs    = ["Jolt"]
import       = ["Jolt/Physics/Body/Body.h"]

[cpp]                                   # for everything, not tied to one library
defines = ["JPH_PROFILE_ENABLED=0"]
```

- **`sources`** are paths or globs. A glob skips what is not `.c`, `.cc`, `.cpp` or `.cxx`;
  a path written out must be one. `.c` files are compiled as C. Each source becomes one
  object under `build/obj/`, rebuilt only when the source, a header it includes, or its
  flags change — judged by content, as generated C is (§16.6).
- A library is compiled with **its own** `include_dirs` and `defines`, and with its
  module's `[cpp]` ones, at the build's optimisation level, with warnings off: its warnings
  are not the project's to fix.
- **Every path is relative to the manifest**, or to the library's `root` when it has one.
- **`git`** fetches the library's source instead of keeping it in the repository:
  `git = "https://github.com/ocornut/imgui"` with `version = "1.93.0"`, a release tag, or
  `rev`, a commit in full. It is pinned in `dazzle.lock` and fetched into the per-user cache
  exactly as a git dependency is (§3.2), and every path, `root` included, is then relative
  to the fetched repository. A `cmake` library may be fetched too, and its CMake build runs
  as a vendored one's does: what it runs is the commit the lockfile pins. `[DECIDED — D-0110]`
- **`[cpp.target.<os>]`** and **`[cpp.libs.<name>.target.<os>]`** add to their base table
  when building for that target — `windows`, `linux`, `macos` or `web` — which is the one
  `--target` names, else the host (§12.10): a web build on Windows reads `target.web`. Every section is
  checked on every platform, so a recipe that is wrong for another platform says so here.
  A system library belongs in one of these and not in the base table: `opengl32` exists
  only on Windows, and naming it at the top makes a recipe that cannot link anywhere else.
- **`link_libs`** are passed as `-l<name>`. **`frameworks`** is the macOS counterpart,
  passed as `-framework <name>`, because a macOS system library is a framework and `-l`
  does not find one. It belongs in a `target.macos` section, and is ignored elsewhere.
- **`flags`** are passed to the compiler for this library's sources, after the ones `dz`
  chooses — so a recipe can override one, which is the point. It is the escape hatch for
  what a define cannot express: raylib's `rglfw.c` includes GLFW's Cocoa backend, so on
  macOS that translation unit is Objective-C despite its `.c` name and needs
  `flags = ["-x", "objective-c"]`. A **library's** sources only: Dazzle's own output must
  compile under the fixed set above, and a manifest does not get to weaken that.
- **A module's include dirs** — its `[cpp]`'s and every vendored library's — and **the
  defines of its `[cpp]`** apply to its own generated C, to the headers it imports, and to
  every module that depends on it. A header means what the shared defines say, so everything
  that includes it has to agree; it is also what lets a Dazzle module that wraps a library
  carry the recipe for its users. Two recipes for one library are an error.
- **A library's own `defines` build its sources and nothing else.** A single-header library
  puts its implementation behind one — `RGFW_IMPLEMENTATION`, `STB_IMAGE_IMPLEMENTATION` —
  and it must reach exactly the source that compiles it, or every symbol would be defined
  again in each translation unit that includes the header. A define that has to hold on both
  sides, such as the `SHLDEF=` that gives a header-only library's declarations external
  linkage, goes in `[cpp]`.
- **`uses`** names other recipes of the same manifest whose headers this library's sources
  include: `uses = ["sdl3"]`. Its sources are then compiled with those recipes' include dirs,
  after its own, and the defines every user of their headers needs (a CMake install's), but
  not their `defines`, which build only their own sources. It is how a library is built
  against another one: Dear ImGui's SDL3 backend includes `SDL3/SDL.h`, which only SDL's
  CMake build installs, at a path that depends on the build's configuration. A name that is
  not another recipe of the manifest is an error.
- **`header`** names a single-header library, and replaces `sources` for one. Such a library
  needs exactly one translation unit that includes its header with the implementation define
  in force, and nothing else about that file is interesting, so `dz` writes it rather than
  making you keep a one-line `.c` beside the header. That unit is `#include "<header>"` and
  nothing else, compiled with the recipe's `defines` and `flags`: as C for a `.h` header and
  as C++ otherwise. Forgetting to write that file by hand produces an unresolved symbol at
  link time, which says nothing about what is actually missing — this is the same recipe
  without that trap. A library of several single headers that depend on each other, as
  sokol's do, names them all in a list, in the order they are included: the one unit includes
  each, so `sokol_gl.h` finds `sokol_gfx.h` before it, and one define, `SOKOL_IMPL`, switches
  on every implementation. It is C++ if any of them is. `[DECIDED — T-0093, the user's call,
  2026-12-06]`

  ```toml
  [cpp.libs.sokol]
  header       = ["sokol_log.h", "sokol_gfx.h", "sokol_app.h", "sokol_glue.h", "util/sokol_gl.h"]
  include_dirs = [".", "util"]
  defines      = ["SOKOL_IMPL"]
  import       = ["sokol_log.h", "sokol_gfx.h", "sokol_app.h", "sokol_glue.h", "sokol_gl.h"]
  ```
- **`cmake`** names a library that has a CMake build, in place of every key that says how to
  compile it: `root`, `sources`, `header`, `include_dirs`, `defines`, `lib_dirs` and
  `flags`. `dz` configures, builds and installs it with CMake and its own C and C++
  compilers, as a static library, into `build/cmake/<name>/`. The headers it installed are
  what `import` reads, and the pkg-config file it installed (`lib/pkgconfig/<name>.pc`)
  gives the link line; one that installs none, as Jolt does, links every library it
  installed. The defines its CMake package gives the code that uses it are given to every
  file that includes its headers, as CMake would give them: `dz` asks CMake for them once
  the library is installed. Jolt's Debug build gives `JPH_DEBUG`, without which its headers
  and the library built from them disagree about a class's layout. `options` are its `-D` settings, with `true` and `false` passed as
  `ON` and `OFF`. `link_libs` and `frameworks` add to what the pkg-config file says, and a
  target section may add `options`. Debug builds CMake's `Debug` configuration; release
  and shipping build `Release`. A library is reconfigured and rebuilt only when a file
  under `cmake`, an option, the compilers or the configuration changed, or the project is
  no longer where it was built: CMake writes absolute paths into its build and its install,
  so a moved or copied checkout builds the library again. `dz check` builds it too, since it
  reads the headers a build would; `dz fetch` builds every library and nothing else, so a
  first build's minutes can be spent ahead of it. CMake is needed only by a project
  that has such a recipe. The editor never runs it, so a library's headers can be read only
  once a build has installed them in the project's folder. `[DECIDED — D-0090]`

  ```toml
  [cpp.libs.sdl3]
  cmake   = "vendor/SDL"                     # a folder with a CMakeLists.txt
  options = { SDL_TEST_LIBRARY = false }
  import  = ["SDL3/SDL.h"]
  ```

- A library that needs a configure step and has no CMake build can ship its binaries
  through `lib_dirs` and `link_libs`, or have the configure step's output generated once
  and vendored. `[DECIDED]`

- **`import`** lists the headers Dazzle code sees of the library: their declarations become
  a module of their own, which the manifest names like any dependency, `rl = { cpp =
  "raylib" }` (§3.2). A header is found as `#include <raylib.h>` would find it, through the
  include dirs, and the generated C includes it by that same name (a C++ header, its
  wrappers do, §15.6). A library whose API
  is spread over several headers lists them all — `import = ["raylib.h", "raymath.h"]` —
  and they are read together, as one module under one key. A library with no `import` is
  built and linked and nothing more. A system library needs no sources, only its link names
  and the header: `[cpp.libs.opengl]` with `import = ["GL/gl.h"]` under `target.linux`.
  There is no `import cpp` in a source file: a header is named once, beside the recipe
  that builds it, so renaming or replacing a library touches one table. `[DECIDED —
  §18.57]`

- **`keeps`** vouches for the library's functions, and lists the ones that keep a pointer
  past the call, which stay `unsafe` to call (§15.2). `keeps = []` says none do. Without
  `keeps`, a function that takes a pointer is `unsafe` to call; one that takes only values
  is safe either way. An entry names a function as Dazzle code calls it,
  `ma_device_init`, and a method or a constructor with its type, `Body::SetUserData` or
  `Counter::Counter`; a name the headers do not declare is an error. `[DECIDED — D-0094]`

  ```toml
  [cpp.libs.miniaudio]
  header = "miniaudio.h"
  import = ["miniaudio.h"]
  keeps  = ["ma_device_init"]       # the audio thread keeps the device it is given
  ```

- **`thread_safe`** vouches that the library's functions may be called from any thread, at
  the same time. Without it, every function the library declares is `#[main_thread]`
  (§22.5), as raylib's and SDL's must be: they draw through a context only the main thread
  has. `thread_safe = true` for the whole library; `thread_safe = ["f", "g"]` for the
  functions listed, named as `keeps` names them. `[DECIDED — D-0096]`

- **`frees`** names the functions that free the pointer they are given: the handle is gone
  after the call, as a moved value is, and using it again is refused (`DZ0401`); a new
  value assigned to it revives it. An entry is a free function named as `keeps` names one,
  freeing its first pointer parameter, or with the one it frees named, `pool_free(obj)`.
- **`spans`** pairs a pointer parameter with the integer parameter that counts what it
  points at, `fill_n(out, n)`: Dazzle's function takes one slice in their place, `[]mut i32`
  for an `int *` and `[]i32` for a `const int *`, and gives C the slice's address and its
  length, converted to the parameter's type. `c::fill_n(&mut xs, 1)` cannot overrun `xs`.
  The pointer is to a type, not `void`, and one length counts one pointer. A function, a
  parameter or a pair a header does not have is an error. `[DECIDED — D-0094]`
- **`same_thread`** names the callbacks the library calls back only on the thread that
  called it, during the call: the function that takes one, `glfwSetKeyCallback` or
  `hz::call_twice`, or the field that holds one, `sapp_desc.frame_userdata_cb`. Every other
  C function pointer is a plain `fn(…)`, which a library may call on a thread of its own,
  so a `#[main_thread]` function handed to it is refused where it is handed over
  (`DZ0594`, §22.5); one `same_thread` names is a `#[main_thread] fn(…)`, which any
  function fits. A name the headers do not declare, or a field that holds no callback, is
  an error. `[DECIDED — D-0151]`
- **`static_text`** names the functions whose text lives as long as the program and never
  changes, `glGetString` or `SDL_GetPlatform`: each returns a `const &str` (§5.3), measured
  once where it is returned, which may be kept and returned with no copy and no `unsafe`.
  Nothing in a header says which text is static, and a function not named still returns
  `^cstr`: SDL overwrites `SDL_GetError`'s text on the next error, so it is copied into a
  `String`, `String(e as &str)`. An entry returns `const char *` or a pointer to bytes, as
  OpenGL's `const GLubyte *` is; a name the headers do not declare, or a function
  returning anything else, is an error. `[DECIDED — T-0421, the user's call, 2026-12-06]`

  ```toml
  [cpp.libs.people]
  import = ["people.h"]
  keeps  = []
  frees  = ["free_person"]          # Person* make_person(const char*); void free_person(Person*);
  spans  = ["fill_n(out, n)"]       # void fill_n(int* out, size_t n, int v);
  same_thread = ["sapp_desc.frame_userdata_cb"]   # sokol calls it from sapp_run's loop
  static_text = ["people_version"]   # const char* people_version(void);
  ```

- **A system header is imported only when it is asked for.** `raylib.h` includes
  `stdlib.h`, and importing raylib does not import the C library with it: declarations in
  a system header are passed over. A recipe that names a system header itself —
  `[cpp.libs.libc]` with `import = ["stdlib.h"]` — gets its declarations, and those of the
  system headers it includes, since a C library spreads one header's API over several
  (`malloc` is in `corecrt_malloc.h` on Windows). A system file belongs to the requested
  header that included it first, so a system header is best requested in a recipe of its
  own. This is how the standard library reaches the C heap (§14.2). `[DECIDED — D-0084]`

```toml
[dependencies]
rl   = { cpp = "raylib" }
jolt = { cpp = "jolt" }
```

```dz
fn main() {
    rl::InitWindow(1280, 720, "Dazzle")
    defer rl::CloseWindow()

    while !rl::WindowShouldClose() {
        rl::BeginDrawing()
        rl::ClearBackground(rl::RAYWHITE)
        rl::DrawText("hello", 16, 16, 20, rl::DARKGRAY)
        rl::EndDrawing()
    }
}
```

The compiler runs **libclang** over the header with the configured include paths and
defines, walks the resulting AST, and materialises Dazzle-visible declarations. The
generated C contains `#include "raylib.h"` and calls `InitWindow(1280, 720, "Dazzle")`
directly. A C++ header's calls go through its wrappers instead (§15.6).

A header's module opens like any dependency (§3.2): `rl = { cpp = "raylib", open = true }`
lets the same program write `InitWindow(…)` and `RAYWHITE` bare, with `rl::` still available
where a name needs telling apart. A C library's names usually carry their own prefix, which
is what makes this reasonable; a header like `windows.h`, with its thousands of macros, is
better left behind a name.

Import results are cached, keyed on the header's content hash plus the flags, so the
libclang pass runs once and not on every build.

## 15.2 What maps, and how

| C / C++ | Dazzle |
|---|---|
| `int`, `unsigned`, `float`, … | `i32`, `u32`, `f32`, … (exact width resolved by libclang) |
| `size_t`, `uintptr_t` / `ptrdiff_t`, `intptr_t` | `usize` / `isize` |
| `T*` | `^mut T` |
| `const T*` | `^T` — read-only, as in C (§18.37) |
| `T&` | `&mut T` |
| `const T&` | `&T` |
| `T&&` | not imported: `&&` is C++'s spelling of a move, and §6.4 has its own |
| `const char*` | `^cstr`: C's pointer, untied; a parameter takes a `&cstr` or a `const &cstr` too (T-0112) |
| `struct` / `class` | `struct`, public fields mapped, private and protected C++ members become opaque padding — they stay in the type, since Dazzle never redeclares it, but cannot be named. A field whose type Dazzle cannot name yet is left out the same way. A literal names only the fields it sets, and the rest hold what C++'s `T{}` gives them: zero, or a member's initialiser, so `hz::WithDefaults{ used: 1 }` of `struct WithDefaults { int cap = 16; int used = 0; }` has `cap` 16. A class with such an initialiser, its own or a member's, is value-initialised by its default constructor and the named fields are set over it; a C header's struct, and any C++ class whose default is all zero, is zero but for them. A class C++ makes only by a constructor is not built with a literal (see constructor, below). A `const` member, `const int k;`, is set by a literal, as C++'s aggregate initialisation sets it, and is read-only after: assigning it or taking `&mut` of it is refused (`DZ0711`), since writing a `const` object is undefined in C++. A reference member, `int& r;`, is no field: it stays in the type as bytes, as a private member does, is listed as left out, and makes the class one only a constructor makes. A class packed to one byte, `#pragma pack(1)` or `__attribute__((packed))`, is packed alike in C; a member of it may sit at any byte, so, as a bit-field, it has no address (`DZ0706`) and is read and assigned directly. A class packed otherwise, or packed with bit-fields, is a handle, left out as a value with the reason |
| `typedef` of a struct or enum | a second name for the same type |
| `typedef` of a function pointer, `typedef int (*AddProc)(int, int)` | a name for its type, `c::AddProc`, which is `(fn(i32, i32) -> i32)?` as any C function pointer is (D-0160). A variadic one has no `fn` type and is left out |
| a field of a struct with no name, `struct { ma_format format; … } playback;` | an ordinary field: `config.playback.format = …`. The struct is imported as `ma_device_config_playback` (the owner's name and the field's); one nested inside it takes the same rule one level down. An anonymous `struct { … };` with no field name is different, and its members belong to the enclosing struct |
| a `struct` the header only declares | a **handle**: used behind `^T` and `^mut T`, never by value (§18.40) |
| C `union` | a type whose members are the same memory, as in C; a literal sets one of them (§18.41). Any member may be written, and a number member read, since every bit pattern is a number. **Reading a member whose type has bit patterns that are no value is `unsafe`** (`DZ0528`): a `bool`, an enum, any pointer, `^cstr`, a function, or a struct or array holding one, since nothing records which member was written last, and a `bool` holding 2 or a pointer made of an integer is undefined behaviour. A number inside such a struct member, `ev.key.code`, is safe to read: only it is read. `unsafe { ev.key.down }` vouches that the member holds one `[DECIDED — D-0041]` |
| an array member, `float m[16]` | `[16]f32` — indexed, iterated, `.len`, `.ptr`, bounds-checked. A whole one is not a value: C cannot copy an array either (`DZ0707`) |
| an array parameter, `float col[3]` | `&mut [3]f32`, and `&[3]f32` for `const float col[3]`: C++ passes a pointer to the first element, and Dazzle passes the whole array by reference, so its length is checked at the call. One with no length, `float v[]`, is a pointer |
| a default argument, `int flags = 0` | the parameter may be left out, as a Dazzle default may (§7.2), and C++ supplies the header's value: `ImGui::Begin("Scene")` for `Begin(const char*, bool* = NULL, int = 0)` |
| a bit-field, `unsigned on : 1` | an ordinary member to read and assign. It has no address, so `&` on one is refused (`DZ0706`). A constant assigned to one, or given for it in a literal, must fit its width and signedness, as any constant must fit its type (`DZ0502`): `int s : 3` holds -4 to 3. A value known only as the program runs is truncated to the width, as C does |
| a function pointer, `void (*)(const RGFW_event *)` | `(fn(^RGFW_event))?` (§5.4, §9.2): a Dazzle function is handed to C as a callback, given where one is wanted as any value is where its optional is. It may be `none`, since C's may be null: a literal or a declaration with no value leaves a field of one `none`, which C sees as null, and one C hands back is called through `or` or `if let`, `(cfg.on_tick or return)(3)`; calling it directly is refused (`DZ0503`). It is C's pointer itself, null for `none`, so a struct holding one keeps the header's layout. A function pointer held in a global variable or named by a macro, as a loader such as glad declares every OpenGL function, `#define glClear glad_glClear`, is a plain `fn(…)`, called as a function is (T-0381) |
| member function | method — `const` takes `&self`, any other `&mut self`. A class with both, `face()` and `face() const`, has one method of each, and the receiver chooses (§15.3) |
| `static` member function | an associated function (§7.3), called through the class: `shapes::Buffer::alive()`. A class's own `operator new` and `operator delete` are neither imported nor listed as left out: they are how C++ allocates the class, and the C++ that makes and frees one for Dazzle calls them |
| an operator, a member or a free one whose first operand is the class | the operator trait it stands for (§11.2), so `a + b` is written as on a Dazzle type: `+ - * / %` are `Add`, `Sub`, `Mul`, `Div`, `Rem` at the right operand's type, unary `-` is `Neg`, `+= -= *= /= %=` are `AddAssign` and its siblings, `==` with the class itself is `Eq`, `<` with `==` is `Ord`, `operator[]` returning `T&` is `IndexMut` and returning `const T&` is `Index`. **A non-`const` `operator[]` may end its object**, as C++'s may grow it (`std::map` inserts what it is asked for): `g[i]`, read or written, on a `let mut` or through a `&mut`, ends every view into `g`, so `let r = &mut g[0]` is dead at the next `g[100] = 1` (`DZ0413`). A `const` one ends nothing, and through a `&g` it is the one called, so several elements are read at once that way. A Dazzle type's `IndexMut` ends nothing, as §11.2 says. `!=`, `<=`, `>` and `>=` are made from `Eq` and `Ord`, as for every type. The rest, `operator()`, `operator=`, a conversion, `<<` and the like, are left out with the reason. An operator is a method like any other to the recipe: from a header without `keeps` it is `unsafe`, and one not `thread_safe` runs on the main thread |
| `static constexpr` or `static const` data member of a number, `bool` or enum type | an associated constant (§7.3) of the member's own type, with the value C++ gives it: `shapes::Buffer::MAX`. A static data member that is not constant is left out, with the reason |
| constructor | a constructor call, `Counter(10)`. **A class with a virtual function, its own or a base's, a `virtual` base, a constructor it or a base declares, a private or protected data member, or a member or base that is such a class or has no default constructor, is made only by a constructor**, as C++ makes it: it is no aggregate, or one whose members C++ makes by running code, and a literal of it is refused (`DZ0710`), since writing its fields would leave out a vtable, and a virtual call on it would crash, or step around what a constructor does. One that declares no constructor has the default one C++ gives it, `pr::Poly()`, where C++ gives one: not for an abstract class, nor for one with a member that cannot be made with no arguments. A class whose constructors all take arguments has no default, so what builds an element at its default, `List::resize`, is refused for it (`DZ0590`); a `List` of it is otherwise like any other. **A class C++ does not make by zeroing it** (no C++ POD: one with a vtable, a constructor, or a member's initialiser, `int cap = 16;`, or holding such a class) **is made at its default by its default constructor**, as `T()` makes it: a declaration with no value, `let p: pr::Poly`, a field left to its default, and an element `List::resize` builds hold what that constructor made, vtable and initialisers included. One that has no default constructor, an abstract class or one with a member that cannot be made with no arguments, has no default, and a declaration with no value of it is refused (`DZ0590`). A POD is all zero at its default, as C makes it |
| destructor | **C++ runs it**, through its wrapper, where Dazzle drops the value, as it runs a Dazzle type's `drop`. The type is move-only, so it is never destroyed twice. An exception it throws is a panic naming it, ``C++ exception from `hz::Owner::~Owner` `` (§15.6) |
| C++ copy constructor | not called: a class with a destructor, or that is not trivially copyable, is move-only whether or not it has one (D-0146). A trivially copyable class is plain data, and copies as C copies it |
| `namespace A::B` | nested scope: `ns::A::B::thing`. An `inline` namespace adds no segment, as in C++ |
| a `struct`, `class`, `union` or `enum` declared inside a C++ class | a type of its own, named through the class as through a namespace: `shapes::Buffer::Stats`, `shapes::Buffer::Mode::Write`. An unscoped one's enumerators are the class's, `shapes::Buffer::Dirty`. A private or protected one is not imported, and a public member using it is left out, saying so. A struct declared inside a C struct is C's, at file scope, and keeps its own name |
| `enum` | `enum`, and each enumerator also an untyped integer constant at the header's scope (§18.38). Its variants are a closed set to `switch`, as a Dazzle enum's are, and reflection lists them with the values the header gave them (§13; D-0111). C and C++ let an enum hold a value none of its variants has: one that reaches a `switch` panics there, naming the value and the enum, `` `9` is none of `Color`'s variants ``, rather than running no arm |
| `enum class` | `enum`, its enumerators reached only through it, and a value none of its variants has panics at a `switch` as an `enum`'s does |
| overload set | see §15.3 |
| a public base, `class Square : public Shape` | the derived class has the base's public methods and fields, and its bases' in turn, as its own: `sq.doubled()` calls `Shape::doubled`, `sq.tag` is `Shape`'s field. Its own hide the base's of the same name, and a name two bases both give is left out, as C++ cannot say which is meant. A `&Square` is a `&Shape` (§7.3), the pointer moved to wherever C++ put the base, so a second base of several is reached correctly. A field of a `virtual` base is left out with the reason, since C++ places it as the program runs; its methods are inherited. A private or protected base gives nothing. A base that is a template's instance, Jolt's `class ShapeSettings : public RefTarget<ShapeSettings>`, gives its members as any base does, with the template's parameters as the instance binds them: `settings.SetEmbedded()` is `RefTarget`'s. A class kept on the heap (§15.6) is passed as its base as any other is. A `&Shape` is not converted back to a `&Square` |
| `virtual` method | callable normally, through the class's own vtable: `Shape::doubled` calling `area()` reaches `Square::area`. A Dazzle struct cannot inherit from an imported class (`DZ0541`) |
| template, of a class or a function | not imported unless explicitly instantiated (§15.4) |
| a C++ standard library type, `std::string`, `std::vector<T>`, `std::function`, `std::unique_ptr<T>` | **not imported**: a declaration whose type uses one by value or by reference is left out, with its reason shown, and a program reaches it through a shim of its own (§15.6). Three forms cross, since none carries ownership: `std::string_view` as a parameter takes a `str`; `std::span<T>` and `std::span<const T>` as parameters take `&mut []T` and `&[]T`; and a pointer to one, `std::string*`, is a handle (§18.40), named through the import's key, `lib::std::string`. A pointer to a template's instance is a handle named with the arguments the header writes, `std::vector<int>*` as `^mut lib::std::vector<i32>`, each instance a type of its own; an argument that is a standard library type is named as a handle is, `lib::std::vector<lib::std::string>`. Two instances Dazzle would name alike, `std::vector<long>` and `std::vector<long long>` where both are `i64`, are not both the type: what uses the second is left out, saying why. A view returned or held in a field is left out, since what it points at lives as long as C++ says `[DECIDED — D-0147, D-0150]` |
| macro `#define X 1` | constant, emitted by its own name: an integer is untyped, a float `f32` when written with `f` and untyped otherwise (§18.38). A macro whose value is another expression clang can type keeps that type — raylib's `RAYWHITE` is a `Color` |
| a `const` or `constexpr` variable of a number, `bool` or enum type, at a namespace's or the file's scope | a constant of the type it is declared with, as a Dazzle `const` is (§7.7), with the value the header gives it: `shapes::LIMIT` is an `i32`, `shapes::RATIO` an `f64`. One whose value the header does not give, or that is a pointer or a string, is left out with the reason |
| a global variable, `extern int counter;` | a `static` of its type (§7.7): `shapes::counter += 1`. The library owns it, so Dazzle neither builds nor drops it, and its value is what C or C++ gave it. A function touching one is `#[main_thread]`, unless it touches it inside `unsafe` (§22.5). One whose type does not cross, a reference or a C++ standard library type, is left out with the reason. One a header keeps to itself, `static int n;`, is not mentioned |
| function-like macro | not imported |
| variadic `...` | **printf's kind** — declared `format(printf, N, N+1)`, its format the last fixed parameter, as `ImGui::Text(const char* fmt, ...)` and `SDL_Log` are — takes one text where the format was: `ImGui::Text(format!("{} fps", fps))`. The call passes it after a `"%s"` format, so a `%` in it is printed, never read as a specifier, and nothing unchecked crosses. Any other variadic function is not imported; use a fixed-arity one (D-0111) |

**A namespace may be named bare.** A header's namespace is reached through its dependency's
key, `imgui::ImGui::Begin`. When most of a library sits in one namespace, as `ImGui::`,
`b2::` and `JPH::` do, the dependency lists it, and every file of the module writes it as
C++ does:

```toml
[dependencies]
imgui = { cpp = "imgui", namespaces = ["ImGui"] }
```

```dz
ImGui::Begin("Scene")                          // what `imgui::ImGui::Begin` is, which still works
ImGui::SetNextWindowPos(&imgui::ImVec2(16, 16), imgui::ImGuiCond_FirstUseEver)
imgui::ImGui_ImplOpenGL3_Init("#version 330 core")   // the header's globals keep the key
```

A nested namespace is written as C++ writes it and named by its last segment:
`namespaces = ["b2::detail"]` gives `detail::`. The name is the module's, as a `[names]`
choice is (§3.2), and not passed on to modules depending on it. **It must be free**: a
dependency key, a declaration of the module, a `[names]` choice or another namespace named
so that already has the name is `DZ0318` on the manifest's line, never shadowed, since
`ImGui::` would then mean one thing to the compiler and maybe another to its reader. A
name the header does not declare as a namespace is `DZ0301`, and `namespaces` on a
dependency that is not a header is refused: a Dazzle module's own dependencies are reached
with `via`. `[DECIDED — D-0109]`

The full path stays valid, and is a hint (`DZ0319`) whose fix, which `dz fix` applies, drops
the key: `imgui::ImGui::Begin` becomes `ImGui::Begin`.

The importer only teaches the compiler what exists. A call into a C header is emitted as the
call it names (`InitWindow(1280, 720, "Dazzle")`), and one into a C++ header as a call to its
wrapper (§15.6). **Whether it is safe to call depends on
what it can be handed, and on what its recipe vouches for** (§15.1). `[DECIDED — D-0094]`

- **A function that takes only values is safe to call.** Numbers, enums, a C string, a
  callback, a handle, and a struct by value with no pointer inside it, checked through every
  field, cannot carry a pointer to Dazzle memory for C to keep. Most of raylib is like this:
  `InitWindow(1280, 720, "Dazzle")`, `DrawText(…, DARKGRAY)`.
- **A function that takes a pointer, a reference, or a struct with one inside it is
  `unsafe` to call**, and so is a C++ method or constructor, which C++ hands `this`, until
  the recipe vouches for the library with `keeps`. C could keep the pointer after the call,
  and nothing in Dazzle would notice when what it points at drops.
- **With `keeps`, every such function is safe to call except the ones it lists**, which
  keep a pointer past the call and stay `unsafe`. The recipe holds the claim, once, where
  `grep` finds it, rather than an `unsafe` at every call.
- **A result in nothing but the raw pointers a call was given has no tie** (§6.7): the
  pointer says nothing of how long what it points at lives, and a handle may be freed while
  the result is held. `int* first_score(Person*)` and `const char* person_name(Person*)`
  return untied pointers, which `or` and `if let` turn into references only in `unsafe`,
  `unsafe { c::first_score(p) or return }` (`DZ0418`); `int& first_score(Person*)` is
  called in `unsafe` (`DZ0418`). A result in a reference, a receiver or a slice `spans`
  made keeps its tie.
- **A pointer the header says is never null takes no `null`**: one named by
  `__attribute__((nonnull))`, or by `nonnull` with no list, and one typed `T * _Nonnull`.
  The function reads it without looking, so `c::name_len(null)` is refused (`DZ0712`).

A pointer a library keeps that is typed `void*`, such as a callback's user data, needs no
entry: making a `^mut void` from a Dazzle pointer is a cast, which is `unsafe` already
(§5.2). Forming any other pointer is safe as always. A wrapper is
seldom needed to make a call pleasant: a `String` or a `Path` is passed where the header wants
a `const char*` (§7.2), and the module carrying the recipe may give the header's types the
language's traits, such as `+` on a vector struct (§7.6). A Dazzle module wrapping the header
is for what a header cannot say, such as which call frees what it returned.
What cannot be named in Dazzle yet is left out of the import rather than guessed at, and
kept with its reason: a program that names it is told why rather than only that the name
does not exist, and `dz api` lists it after what was brought.

**One C++ type is one Dazzle type, whichever import reads it.** C++ has one type per
qualified name in a program, so when two imports declare the same one, both names lead to
it: ImGui's SDL3 backend header only declares `struct SDL_Window;`, SDL's header defines it,
and an `^mut sdl::SDL_Window` passes where `imgui::ImGui_ImplSDL3_InitForOpenGL` wants
`imgui`'s, with no cast. The import that defines the type describes it; one that only
declares it adds a name for it.

An imported type with a non-trivial C++ destructor, or that C++ does not say is trivially
copyable, is **move-only in Dazzle**, which makes C++ RAII types obey Dazzle's rules
automatically: Dazzle drops it once, and C++ runs the destructor. A copy constructor does not
make it copyable, as it did before r188: through C, a copy would copy its bytes, and the
destructor would then run on one resource twice (D-0146).

A C handle held by value, such as raylib's `Texture2D`, is plain data: Dazzle copies it, as
C does. A struct that holds one and frees it declares a `drop`, and the `drop` makes it
move-only (§6.3), so the handle is freed once. `own` is for a pointer, `own ^T` (§6.3), which
a struct holding C's allocation by pointer writes instead:

```dz
struct Texture {
    handle: rl::Texture2D
}

impl Drop for Texture {
    fn drop(&mut self) { rl::UnloadTexture(handle) }
}
```

## 15.3 Overloads

Dazzle has no function overloading (§7.2), but C++ headers are full of it. Imported
overload sets are resolved by argument types at the call site, using exact matches only —
no implicit conversions, no promotion, no SFINAE. A type's `ImplicitAs` (§7.2) is not tried
either: it converts an argument once the function is known, and never chooses one.

An overloaded **free function** or **member function**, `static` or not, resolves this
way: every overload of a name is imported, and the call reaches the one that takes
as many arguments as it gives, counting those its defaults supply, and whose parameters its
arguments fit, each argument typed as that parameter would type it, so a literal takes the
type its context gives. Several fitting is settled by exact types, as for a constructor
(§7.2). ImGui's `Combo` has three overloads, and `Combo("Preset", &mut current, "A\0B\0")`
reaches the one whose items are a single string; `counter.add(5)` and `counter.add(point)`
reach the two `add`s of one C++ class, and `Buffer::widest(a, b)` and
`Buffer::widest(a, b, c)` its two `widest`s.

A method with a `const` and a non-`const` overload taking the same parameters, as Jolt's
`PhysicsSystem::GetBodyInterface()` has, is chosen by its receiver, as C++ chooses by the
object's constness: a receiver that can be written, a `let mut` or a `&mut`, calls the
non-`const` one, and one that can only be read, a `let` or a `&`, the `const` one.

When two overloads both match exactly, or none does, the error lists the candidates with
their parameter types and asks you to disambiguate:

```dz sketch
rl::DrawTextureEx@(Texture2D, Vector2, f32, f32, Color)(tex, pos, 0, 1, tint)
```

The `@(...)` suffix names a specific signature. It is rarely needed and exists so that no
header is ever un-callable. `[PROPOSED]`

## 15.4 Templates

Templates are not mapped onto Dazzle generics. Instead, you name the instantiations you
want, and they are imported as ordinary concrete types:

```toml
[cpp.instantiate]
"JPH::Array<JPH::BodyID>"      = "BodyIdArray"
"JPH::Ref<JPH::Shape>"         = "ShapeRef"
```

```dz
let bodies: jolt::BodyIdArray
```

A template of the C++ standard library, `std::vector<float>`, is refused on the manifest's
line: its types do not cross (§15.2, D-0147).

The Dazzle name is a name of the header's module, whatever namespaces the C++ type sits in;
its wrappers write the instantiation itself (§15.6). The type's members are the template's,
with its parameters bound to the arguments named here — so `Pair<int>`'s `sum()` returns
`i32`. A member whose type does not follow from that binding (`typename T::value_type`) is
left out with its reason, like any other unmappable declaration.

A field, parameter or result whose type is an instance of the library's own template is the
type named here for that instance: `Pair<int> ends;` in a class is an `IntPair`. One whose
instance is not named here is left out, with the reason saying so.

A function template's instance is named the same way, and is a function of the header's
module:

```toml
"shapes::biggest<int>"    = "biggest_i32"
"shapes::biggest<double>" = "biggest_f64"
```

```dz
let most = shapes::biggest_i32(3, 9)
```

Its parameters and result are the template's, with its arguments bound. A member function
template's instance is named through its class, and is a method of the class's type, by
the receiver rules of §15.2, or an associated function when the template is `static`:

```toml
"shapes::Scaler::scaled<int>" = "scaled_i32"
"shapes::Scaler::twice<int>"  = "twice_i32"
```

```dz
let big = scaler.scaled_i32(5)
let two = shapes::Scaler::twice_i32(21)
```

A member function template no instance of which is named is left out, with the reason, and
a class's own instance does not take its base's.

This covers the real cases (a handful of instantiations per project) without the enormous
complexity of unifying two different generic systems. `[DECIDED]`

## 15.5 Exporting Dazzle to C++

```dz
#[export]
pub fn dazzle_update(dt: f32) { ... }

#[export(c)]
pub fn dz_init() -> i32 { ... }     // the same: a C function, no mangling
```

`#[export]` emits the declaration into the module's generated header as a C function with a
stable, documented name, so an existing C or C++ codebase can call into Dazzle: the path for
adopting Dazzle inside an engine you already have. `#[export]` and `#[export(c)]` mean the
same, since Dazzle's output is C and a C++ caller reaches it as it reaches any C library
(D-0146). Neither is built yet (`DZ0316`).

## 15.6 How a C++ header is reached

A header is **C++** when it declares something only C++ has (a namespace, a class with
methods, an `enum class`, a reference or a default argument, a function with C++ linkage, a
template named in `[cpp.instantiate]`) and does not parse as C. A header that is C, or that
parses as C whatever its extension, is included by the generated C and called directly. A
C++ one never is: the C cannot read it. `[DECIDED — D-0146]`

- **The whole header is wrapped.** `dz` writes an `extern "C"` function over each of its
  functions, methods and constructors, one for each arity when there are default arguments,
  and over each class's destructor and default constructor. Each is a file of its own,
  compiled by the C compiler's C++ driver (`clang++` for `clang`; a C compiler with none,
  such as TCC, leaves it to the C++ compiler `dz` would choose), with the recipe's include
  dirs and defines, at the build's optimisation level.
- **They are compiled once.** The objects are kept in the per-user cache, in a folder for the
  compiler, its flags and the header's module. Another project importing the same library
  reuses them, and so does this one when it calls a function it never called before: the
  first build of ImGui compiles every wrapper, in parallel, and calling `ImGui::Button` for
  the first time later compiles nothing. One is compiled again only when its text or a
  header it reads has changed. The link takes only the wrappers the program calls, so a
  declaration whose definition the recipe leaves out costs nothing until it is called.
- **What crosses is what C has.** Numbers, enums, pointers, and references as pointers. A
  class passed by value is passed as a pointer to it and moved from, and one returned is
  built in the caller's place. A printf-like variadic is passed its text after a `"%s"`
  (§15.2).
- **A class is a C struct of the same layout**: the same size and alignment, its public
  fields at their offsets, and the rest padding Dazzle cannot name, checked against C++'s
  layout when its wrappers compile. So it is a value like any other, held in a field or a
  `List`, and its fields are read without a call. **A class is moved as its bytes only when
  C++ says it is trivially copyable.** Any other, one with a copy or move constructor or
  assignment, a destructor or a vtable, its own or a member's or base's, or whose copy and
  move constructors are all deleted, is kept on the heap and held by pointer instead, and
  moving it moves the pointer: the object stays where its constructor built it, which
  builds it there, with no temporary. One C++ hands out by reference or pointer is reached
  as one Dazzle made is, through a pointer to it the runtime keeps for its address. A
  program sees no difference but the allocation (T-0377).
- **A program that wraps a header is linked by the C++ driver**, so the C++ runtime the
  library needs is there.

Not reached yet, left out of the import with its reason, as anything §15.2 cannot map: a
member that holds a class kept on the heap or points to one, a function pointer taking or
giving one, and a pointer to a pointer to one. A C++ class's bit-fields are
placed in its C struct as a C header's are (§15.2): C and C++ lay out the same bit-field
declarations alike on each ABI Dazzle targets, and the layout check holds the two to it. A
wrapper over a declaration that does not
compile is an error only for a program that calls it, and it is a bug in `dz`, not in the
program.

**A C++ exception that reaches Dazzle is a panic** at the call, naming the C++ function and
the exception's `what()`: ``panic: C++ exception from `thrower::Gauge::read`: over the limit``.
One that is not a `std::exception` says so. A destructor's exception, and a default
constructor's run for a value built at its default (§15.2), are panics too, with no location,
since no call is written where they run. Each wrapper puts its call in a `try`,
which costs nothing where nothing throws, and which is left out where the compiler has
exceptions off. `[DECIDED — D-0149]`

**A Dazzle struct does not inherit a C++ class.** A library's virtual functions, Jolt's
`ContactListener` or a renderer's backend, are implemented in C++ the program writes, in a
file the recipe's `sources` build, which forwards each to a Dazzle function through a
function pointer and the state the program gives it. The error that refuses
`struct Printer : pr::Listener` writes that class to start from:
`[DECIDED — D-0148]`

```cpp
class DzListener final : public pr::Listener {
public:
    void* state = nullptr;
    void (*on_event_fn)(void* state, int) = nullptr;
    void on_event(int code) override { return on_event_fn(state, code); }
};
```

**A shim reaches what does not cross.** A declaration that uses a C++ standard library
type is left out (§15.2), and a program calls it through a C++ file of its own, listed in the
recipe's `sources`, whose header holds plain functions, views and handles. The conversion,
and any copy it makes, is then in code the programmer wrote. The help of a declaration left
out for that reason prints its shim to start from. `[DECIDED — D-0147]`

```cpp
// shim.hpp, imported by the recipe: what the program sees
namespace shim {
struct Meshes;                                   // a handle: Dazzle never sees inside
Meshes* load(std::string_view path);             // a view takes a `str`, uncopied
size_t count(const Meshes* m);
const Mesh* at(const Meshes* m, size_t i);
void destroy(Meshes* m);
}

// shim.cpp, in the recipe's sources: where the library's std::vector stays
struct shim::Meshes { std::vector<Mesh> list; };
shim::Meshes* shim::load(std::string_view path) {
    return new Meshes{ Importer::load(std::string(path)) };
}
```
