# 15. C and C++ interoperability

Dazzle calls C and C++ libraries as they are, with no binding to write by hand. Dazzle
emits C (§16), so **a C header is included and called directly** by the generated source:
no wrappers, no shims, no marshalling, no overhead. **A C++ header is reached through C**
(D-0145, D-0146): `dz` writes an `extern "C"` wrapper over each of its functions, methods,
constructors and destructors, and the C output calls the wrappers (§15.6). Either way the
program is written the same. The importer's only job is to teach the type checker what the
header declares.

## 15.1 Importing a header

A C or C++ library is **vendored as source and built by `dz`**: there are no Makefiles, and
no binaries to find for each platform. A **recipe** in the `dazzle.toml` of the module that
uses the library says which files to compile and how, or names the library's own CMake
build:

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

The manifest's C and C++ tables are `[cpp]`, `[cpp.target.<os>]`, `[cpp.libs.<name>]`,
`[cpp.libs.<name>.target.<os>]` and `[cpp.instantiate]` (§15.4). Any other `[cpp.…]` table,
or a key a table does not have, is an error. `[cpp]` takes `include_dirs`, `defines`,
`lib_dirs`, `link_libs` and `frameworks`.

### Building a library

- **`sources`** are paths or globs. A glob skips every file that is not `.c`, `.cc`, `.cpp`
  or `.cxx`; a path written out must be one of these. A `.c` file is compiled as C, the
  others as C++.
- **Each source becomes one object** under `build/c/obj/<library>/`. It is rebuilt only when the source,
  a header it includes, or its flags change, judged by content, as generated C is (§16.6).
- **A library is compiled with its own `include_dirs` and `defines`**, and with those of its
  module's `[cpp]` and of the `[cpp]` of every module its module depends on, which say what
  the headers it includes mean, as they do for that module's own C (below). It is built at the build's optimisation level, with warnings off, and its
  headers warn of nothing where the program's C includes them: its warnings are not the project's to fix. A library whose source does not compile is
  `DZ0701`.
- **Every path is relative to the manifest**, or to the library's `root` when it has one.
- **`git`** fetches the library's source instead of keeping it in the repository:
  `git = "https://github.com/ocornut/imgui"`, with `version = "1.93.0"`, a release tag, or
  `rev`, a commit in full. The source is pinned in `dazzle.lock` and fetched into
  `build/deps/` exactly as a git dependency is (§3.2). Every path, `root` included, is then
  relative to the fetched repository. A `cmake` library (below) may be fetched too, and its
  CMake build runs as a vendored one's does, on the commit the lockfile pins. `version` or
  `rev` without `git` is an error. (D-0110)
- **`[cpp.target.<os>]`** and **`[cpp.libs.<name>.target.<os>]`** add to their base table
  when building for that target: `windows`, `linux`, `macos` or `web`. The target is the one
  `--target` names, else the host (§12.10), so a web build on Windows reads `target.web`.
  Every section is checked on every platform, so a recipe that is wrong for another platform
  says so here too, but for the folders of its `include_dirs` and `lib_dirs`: those of
  another target are looked for when that target is built, since they may hold what only its
  build makes. A library's target section takes `sources`, `include_dirs`, `defines`,
  `lib_dirs`, `link_libs`, `frameworks`, `language`, `flags`, `import` and `options`, and
  what a recipe vouches for (below): `keeps`, `thread_safe`, `frees`, `spans`,
  `same_thread`, `static_text`, `owns`, `send`, `tags` and `rename`. Lists add to the base
  table's, and an entry of `tags` replaces the base table's for the same tag.
  `thread_safe = true` or `false` replaces what the base table says.
- **A system library belongs in a target section**, never in the base table: `opengl32`
  exists only on Windows, and naming it at the top makes a recipe that cannot link anywhere
  else.
- **`link_libs`** are passed as `-l<name>`. **`frameworks`** is the macOS counterpart,
  passed as `-framework <name>`, because a macOS system library is a framework and `-l`
  does not find one. It belongs in a `target.macos` section, and is ignored elsewhere.
- **`language = "objective-c"`** says what this library's sources are written in where their
  names do not: raylib's `rglfw.c` includes GLFW's Cocoa backend, so on macOS that file is
  Objective-C despite its `.c` name. It belongs in a `target.macos` section. The other
  language it takes is `"objective-c++"`.
- **`flags`** are passed to the compiler for this library's sources, after the ones `dz`
  chooses, so a recipe can override one. It is for what a define cannot say, `flags =
  ["-mavx2"]`. `flags` reach a **library's** sources only: Dazzle's own output must compile
  under the fixed set of §16.5, and a manifest does not get to weaken that.
- **A package fetched with `git` may give no `flags`**, in any of its sections: a flag can run
  a program, load a plugin or write a file anywhere, and depending on a package is not
  agreeing to that. It is an error naming the package and the flag. A project's own recipes
  have them, and those of its `path` dependencies. The one flag packages did need is
  `language`; `flags = ["-x", "objective-c"]`, how they wrote it before, is read as that.
  (T-0957)
- **A module's include dirs**, its `[cpp]`'s and every vendored library's, and **the defines
  of its `[cpp]`**, apply to its own generated C, to the headers it imports, and to every
  module that depends on it. A header means what these shared defines say, so everything
  that includes it has to agree. It is also what lets a Dazzle module that wraps a library
  carry the recipe for its users. Two recipes for one library are an error.
- **A library's own `defines` build its sources and nothing else.** A single-header library
  puts its implementation behind a define, `RGFW_IMPLEMENTATION` or
  `STB_IMAGE_IMPLEMENTATION`. That define must reach exactly the source that compiles the
  implementation, or every symbol would be defined again in each file that includes the
  header. A define that has to hold on both sides, such as the `SHLDEF=` that gives a
  header-only library's declarations external linkage, goes in `[cpp]`.
- **`uses`** names other recipes, of the same manifest or of a module it depends on, whose
  headers this library's sources include: `uses = ["sdl3"]`. Its sources are then compiled
  with those recipes' include dirs, after its own, and with the defines every user of their
  headers needs (a CMake install's, below). They do not get those recipes' `defines`, which build only their own sources. This
  is how one library is built against another: Dear ImGui's SDL3 backend includes
  `SDL3/SDL.h`, which only SDL's CMake build installs, at a path that depends on the build's
  configuration. raygui's binding builds raygui, whose header includes `raylib.h`, against
  the recipe of raylib's binding, which it depends on. A name that is no recipe of the
  manifest or of a module it reaches is an error, and so is a recipe naming itself.

### Single-header libraries: `header`

**`header`** names a single-header library, in place of `sources`. Such a library needs
exactly one file that includes its header with the implementation define in force. `dz`
writes that file, so the project does not keep a one-line `.c` beside the header. The file
holds `#include "<header>"` and nothing else, and is compiled with the recipe's `defines`
and `flags`: as C for a `.h` header, as C++ otherwise.

Why: forgetting to write that file by hand gives an unresolved symbol at link time, which
says nothing about what is missing.

A library of several single headers that depend on each other, as sokol's do, lists them
all, in the order they are included. The one file includes each in turn, so `sokol_gl.h`
finds `sokol_gfx.h` before it, and one define, `SOKOL_IMPL`, switches on every
implementation. The file is C++ if any of the headers is.

```toml
[cpp.libs.sokol]
header       = ["sokol_log.h", "sokol_gfx.h", "sokol_app.h", "sokol_glue.h", "util/sokol_gl.h"]
include_dirs = [".", "util"]
defines      = ["SOKOL_IMPL"]
import       = ["sokol_log.h", "sokol_gfx.h", "sokol_app.h", "sokol_glue.h", "sokol_gl.h"]
```

### Libraries with a CMake build: `cmake`

**`cmake`** names the folder of a library that has a CMake build. It replaces every key that
says how to compile the library: `root`, `sources`, `header`, `include_dirs`, `defines`,
`lib_dirs`, `language` and `flags`, any of which beside it is an error. (D-0090)

```toml
[cpp.libs.sdl3]
cmake   = "vendor/SDL"                     # a folder with a CMakeLists.txt
options = { SDL_TEST_LIBRARY = false }
import  = ["SDL3/SDL.h"]
```

- `dz` configures, builds and installs the library with CMake and its own C and C++
  compilers, as a static library, into `build/cmake/<name>/`. A failure there is `DZ0708`.
- `import` reads the headers the build installed.
- The link line comes from the pkg-config file it installed, `lib/pkgconfig/<name>.pc`. A
  library that installs none, as Jolt does, links every library it installed.
  `link_libs` and `frameworks` add to that.
- The defines its CMake package gives the code that uses it are given to every file that
  includes its headers, as CMake would give them; `dz` asks CMake for them once the library
  is installed. For example, Jolt's Debug build gives `JPH_DEBUG`, without which its headers
  and the library built from them disagree about a class's layout.
- **`options`** are its `-D` settings, `true` and `false` passed as `ON` and `OFF`. A target
  section may add `options`. `options` without `cmake` is an error.
- A debug build builds CMake's `Debug` configuration; release and shipping build `Release`.
- The library is configured and built again only when a file under `cmake`, an option, the
  compilers or the configuration changed, or the project is no longer where it was built.
  CMake writes absolute paths into its build and install, so a moved or copied checkout
  builds the library again.
- `dz check` builds it too, since it reads the headers a build would. `dz fetch` builds
  every library and nothing else, so a first build's minutes can be spent ahead of time.
- CMake is needed only by a project that has such a recipe.
- The editor never runs CMake, so a library's headers can be read only once a build has
  installed them in the project's folder. Until then its import is `DZ0709`.

A library that needs a configure step and has no CMake build can ship its binaries through
`lib_dirs` and `link_libs`, or have the configure step's output generated once and
vendored.

### What Dazzle code sees: `import`

**`import`** lists the headers of the library that Dazzle code sees. Their declarations
become a module of their own, which the manifest names like any dependency (§3.2):

```toml
[dependencies]
rl   = { cpp = "raylib" }
jolt = { cpp = "jolt" }
```

```dz
on start() {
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

- A header is found as `#include <raylib.h>` would find it, through the include dirs. The
  generated C includes it by that same name; a C++ header is included by its wrappers
  instead (§15.6). A header clang cannot find or read is `DZ0702`, and a machine where
  libclang could not be loaded is `DZ0703`.
- A library whose API is spread over several headers lists them all, `import =
  ["raylib.h", "raymath.h"]`, and they are read together, as one module under one key.
- A library with no `import` is built and linked, and nothing more.
- A recipe may import a header for one target only, as Emscripten's is, in that target's
  section with what it vouches for of it:

  ```toml
  [cpp.libs.em.target.web]
  import      = ["emscripten.h"]
  keeps       = []
  same_thread = ["emscripten_set_main_loop"]
  ```

  On any other target its key in `[dependencies]` names nothing, so what uses it goes under
  `#if OS_WEB` (§12.10). What the section vouches for is held to the headers when its target
  is built or checked.
- A system library needs no sources, only its link names and the header:
  `[cpp.libs.opengl]` with `import = ["GL/gl.h"]` under `target.linux`.
- There is no `import cpp` in a source file. A header is named once, beside the recipe that
  builds it, so renaming or replacing a library touches one table. (D-0057)

The compiler runs **libclang** over the header with the configured include paths and
defines, walks the resulting tree, and makes the declarations Dazzle can see. The generated
C for the program above contains `#include "raylib.h"` and calls `InitWindow(1280, 720,
"Dazzle")` directly. A C++ header's calls go through its wrappers instead (§15.6).

A header's module may be opened like any dependency (§3.2): `rl = { cpp = "raylib", open =
true }` lets the same program write `InitWindow(…)` and `RAYWHITE` bare, with `rl::` still
there where a name needs telling apart. A C library's names usually carry their own prefix,
which is what makes this reasonable. A header like `windows.h`, with its thousands of
macros, is better left behind a name.

What an import produces is cached, keyed on the header's content and the flags, so the
libclang pass runs once and not on every build.

**A system header is imported only when it is asked for.** `raylib.h` includes `stdlib.h`,
and importing raylib does not import the C library with it: declarations in a system header
are passed over. A recipe that names a system header itself, `[cpp.libs.libc]` with
`import = ["stdlib.h"]`, gets its declarations, and those of the system headers it
includes, since a C library spreads one header's API over several (`malloc` is in
`corecrt_malloc.h` on Windows). A system file belongs to the requested header that included
it first, so a system header is best requested in a recipe of its own. This is how the
standard library reaches the C heap (§14.2). (D-0084)

### What a recipe vouches for

Nothing in a C header says whether a function keeps a pointer, frees one, may run on
another thread, or returns text that lives forever. A recipe says so, once, where `grep`
finds it, and the compiler checks every call against it (§15.2). Each entry names a
function as Dazzle code calls it, `ma_device_init`, or a method or a constructor with its
type, `Body::SetUserData` or `Counter::Counter`. An entry naming something the headers do
not declare is an error.

- **`keeps`** vouches for the library's functions, and lists the ones that keep a pointer
  past the call, which stay `unsafe` to call. `keeps = []` says none do. Without `keeps`, a
  function that takes a pointer is `unsafe` to call; one that takes only values is safe
  either way (§15.2). A C string counts as a pointer unless its text lives as long as the
  program, so a function whose only pointer is text is checked argument by argument, listed
  or not: raylib's `InitWindow` keeps its title, and is given a literal. (D-0094, T-0615)
- **`thread_safe`** vouches that the library's functions may be called from any thread, at
  the same time. `thread_safe = true` says it of the whole library; `thread_safe = ["f",
  "g"]` of the functions listed. Without it, every function the library declares is
  `#[main_thread]` (§22.5), as raylib's and SDL's must be: they draw through a context only
  the main thread has. (D-0096)
- **`frees`** names the functions that free the pointer they are given. The handle is gone
  after the call, as a moved value is, so using it again is refused (`DZ0401`), and a new
  value assigned to it revives it. An entry names a free function, which frees its first
  pointer parameter, or names the parameter it frees too, `pool_free(obj)`.

  The place the handle was read from still holds it, so what may be given is what the function
  can answer for:

  | Read from | |
  |---|---|
  | a local, or a field of one whose type has no `drop` | gone from here on |
  | a field of `self` in a `&mut self` method, or what a `&mut` parameter refers to | somebody else's, who will read it: it takes another pointer before every way out, `self.o = null` (`DZ0402`), and is not read before that (`DZ0401`) |
  | a field of `self` in the type's own `drop`, or an element of one | freed there, once, and not read after (`DZ0401`) |
  | anywhere else: an element, a `static`, what a `&` refers to, a field of a type that has a `drop` | refused (`DZ0402`, `DZ0440`): take it out first, `c::obj_free(replace(&mut xs[i], null))` |

  ```dz
  impl Owned {
      pub fn renew(&mut self) {
          c::free_person(p)
          p = c::make_person("Grace", 45)     // without this, `DZ0402`: its `drop` frees `p` again
      }
  }
  ```

  A *copy* of the handle, `let q = p`, is not followed (T-0378).
- **`spans`** pairs a pointer parameter with the integer parameter that counts what it
  points at, `fill_n(out, n)`. The Dazzle function takes one slice in their place, `&mut
  []i32` for an `int *` and `&[]i32` for a `const int *`, and gives C the slice's address
  and its length, in the parameter's type. So `c::fill_n(&mut xs, 1)` cannot
  overrun `xs`. A slice longer than that type can count, 200 where C has an `int8_t`, is a
  panic at the call. The pointer must be to a type, not `void`, and one length counts one
  pointer. A function, a parameter or a pair the header does not have is an error. (D-0094)
- **`same_thread`** names the callbacks the library calls only on the thread that called
  it, during the call. An entry names the function that takes the callback,
  `glfwSetKeyCallback` or `hz::call_twice`, or the field or the global variable that holds it,
  `sapp_desc.frame_userdata_cb` or `on_tick`. Every other C function pointer is an `unsafe fn(…)`, which a
  library may call on a thread of its own, so a `#[main_thread]` function handed to it is
  refused where it is handed over or stored (`DZ0594`, §22.5). One `same_thread` names is a
  `#[main_thread] unsafe fn(…)`, which any function fits. A field that holds no callback is an
  error. (D-0151, D-0260)
- **`static_text`** names the functions whose text lives as long as the program and never
  changes, `glGetString` or `SDL_GetPlatform`. Each returns a `const &str` (§5.3), measured
  once where it is returned, which may be kept and returned with no copy and no `unsafe`.
  A function not named still returns `^cstr`: SDL overwrites `SDL_GetError`'s text on the
  next error, so that text is copied into a `String`, `String(e as &str)`. An entry must
  return `const char *` or a pointer to bytes, as OpenGL's `const GLubyte *` is; one
  returning anything else is an error.
- **`owns`** names the functions whose pointer result is the caller's, to free: a create
  function, `SDL_CreateWindow`, or `malloc`. An `own` field takes their result with no
  `unsafe` (§6.3). A function not named returns a pointer its library may still own, a
  getter such as `SDL_GetWindowSurface`, which is kept as a plain `^T`; stored in an `own`
  field it would be freed twice, so storing it there needs `unsafe`. A header cannot tell
  the two apart, which is why the recipe says. An entry must return a pointer; one
  returning anything else is an error. (T-0616)
- **`send`** names the library's types that may be given to another thread, `send =
  ["SDL_AudioStream"]`. A struct that owns one behind a pointer, `own ^mut
  sdl::SDL_AudioStream`, is then `Send` where the rest of it is (§22.2), so it may be handed to
  `spawn` or lent to a pass of a `parallel for`. One held any other way, by value, in a list or in
  a `Box`, may be a copy, whose pointers are the first one's too, so it crosses only as its
  fields do (§22.2). It says that one thread at a time may use the
  value, whichever it is, and not that two may at once: the type is no more `Share` for it. The
  functions called there are `thread_safe`'s to vouch for. An entry names a struct, a union or
  a handle, or a typedef of one; anything else is an error. (D-0236)
- **`tags`** says which member of a C union is there, by the value of its tag, so that a
  `switch` reads it with no `unsafe` (§15.2). An entry is a type and the field that is its
  tag, `"SDL_Event.type"`, or a path to one inside it, `"Msg.head.kind"`, with each member and
  the values that say it is there: a constant of the header's, an enumerator or a macro, by
  the name Dazzle gives it, an integer, or a list of them. A member inside another, as in a
  struct whose union has a name, is written by its path, `"u.circle"`, and its last name is
  its `case`'s. A member no value is given is not named, and no `case` reads it. The type and
  the members are held to the header; a tag must be an integer or an enum, each value one it
  can hold, 0 to 7 for `unsigned kind : 3`, and no value may be given to two members. What the recipe says of them the
  library must keep to: a value given the wrong member has a `switch` read bytes that are
  something else. (D-0237)
- **`rename`** gives a name of the header's another in Dazzle, `rename = { match = "match_",
  "Style.in" = "in_" }`, where the header's is a word Dazzle keeps (§2.7), which no Dazzle
  source can write, or one a program would rather not. An entry names a function, a type, a
  constant or a global as the header does, by its namespaces, `"n::match"`; a namespace; a
  struct's or union's field with its type, `"Style.in"`; or a method or an enumerator,
  `"Type::name"`. Where C has a type and a function or a variable of one name (§15.2), the
  plain name is the other's, `info = "get_info"`, and the type is named with C's word for it,
  `"struct info" = "Info"`. C keeps its own name for each, so nothing changes there. The new name is
  what every program and the recipe's other keys use, `keeps = ["match_"]`. A name the header
  does not have is an error, and so is a new one that it has already, or that is a keyword.
  (D-0217)

```toml
[cpp.libs.people]
root         = "vendor/people"
sources      = ["people.c"]
include_dirs = ["."]
import       = ["people.h"]
keeps        = ["people_watch"]           # void people_watch(Person*); keeps it
owns         = ["make_person"]            # Person* make_person(const char*, int);
frees        = ["free_person"]            # void free_person(Person*);
spans        = ["fill_n(out, n)"]         # void fill_n(int* out, size_t n, int v);
same_thread  = ["people_desc.on_tick"]    # people_run calls it before it returns
static_text  = ["people_version"]         # const char* people_version(void);
send         = ["Person"]                 # a Person may go to another thread
tags         = {                          # which member of a Change its `kind` means
    "Change.kind" = { age = "CHANGE_AGE", name = ["CHANGE_NAME", "CHANGE_NICK"] },
}
```

```dz
struct Owned {
    p: own ^mut c::Person = null
}

impl Drop for Owned {
    fn drop(&mut self) {
        if p != null {
            c::free_person(p)
        }
    }
}

#[main_thread]
fn demo() -> const &str {
    let p = c::make_person("Ada", 36)
    c::free_person(p)                     // `frees`: `p` is gone from here on
    let kept = Owned{ p: c::make_person("Grace", 45) }  // `owns`: `kept` frees it

    let mut xs: [4]i32
    c::fill_n(&mut xs, 1)                 // `spans`: one slice, its length checked
    println!("{}", xs[0])
    return c::people_version()            // `static_text`: kept with no copy
}
```

`demo` is `#[main_thread]` because the recipe does not mark the library `thread_safe`.

## 15.2 What maps, and how

The importer turns each declaration of a header into the Dazzle declaration that means the
same. The tables say what each kind becomes; the paragraphs after them hold the rules that
need more than a line. What Dazzle cannot name yet is **left out** of the import rather than
guessed at, and kept with its reason: a program that names it is told why, not only that
the name does not exist, and `dz api` lists it after what was imported.

### Types

| C / C++ | Dazzle |
|---|---|
| `int`, `unsigned`, `float`, … | `i32`, `u32`, `f32`, …, the exact width resolved by libclang |
| `char` | `i8` on every system. C gives it no sign on some, ARM Linux among them, so `dz` tells each C compiler it runs there that it has one, for the C libraries it builds too (D-0286) |
| `size_t`, `uintptr_t` / `ptrdiff_t`, `intptr_t` | `usize` / `isize` |
| `T*` | `^mut T` |
| `const T*` | `^T`, read-only as in C (D-0037) |
| `T&` | `&mut T` |
| `const T&` | `&T` |
| `T&&` | not imported: `&&` is C++'s spelling of a move, and Dazzle has its own (§6.4) |
| `const char*` | `^cstr`, C's pointer, untied. A parameter of it takes a `&cstr` or a `const &cstr` too |
| `struct` / `class` | `struct`: see "Structs and classes" below |
| a `struct` the header only declares | a **handle**, used behind `^T` and `^mut T` and never by value (D-0040): nothing outside the library knows its size, so a local, field or parameter of it is `DZ0704` |
| `typedef` of a struct or enum | a second name for the same type |
| a type and a function, a variable or a constant of one name, `struct stat` and `stat` | the name is the type's, whichever the header has first. The recipe's `rename` gives either another (§15.1), and a program that calls the type is told so |
| `typedef` of a number, `typedef ptrdiff_t GLsizeiptr` | a name for the type it is on the target, `gl::GLsizeiptr`: `isize` here, and `i32` or `i64` for a `long`, so `n as gl::GLsizeiptr` is right on each. The same type and no new one, as C's is, so an `impl` for it is one for the number. Its name answers what the number's does, `gl::GLint::MAX`. Where a `struct`, `union` or `enum` has the same tag, the name is that type's (D-0239) |
| `typedef` of anything else, a pointer, an array, `void` | no name: what uses it has the type itself, `^mut i32` for `typedef int *IntP`. A program that writes the name is told what it stands for |
| `wchar_t` | left out, with what takes, returns or holds one: it is 16 bits on Windows and 32 elsewhere, and in C++ a type of its own. A header only C reads has it as the integer it is there |
| `typedef` of a function pointer, `typedef int (*AddProc)(int, int)` | a name for its type, `c::AddProc`, which is `(unsafe fn(i32, i32) -> i32)?` as any C function pointer is (D-0160). A variadic one has no `fn` type and is left out |
| a function pointer, `void (*)(const RGFW_event *)` | `(unsafe fn(^RGFW_event))?`: see "Function pointers" below |
| a field whose struct has no name, `struct { ma_format format; … } playback;` | an ordinary field, `config.playback.format = …`. Its struct is imported as `ma_device_config_playback`, the owner's name and the field's, and one nested inside it takes the same rule one level down. An anonymous `struct { … };` with no field name is different: its members belong to the enclosing struct |
| C `union` | a type whose members are the same memory: see "Unions" below |
| an array member, `float m[16]` | `[16]f32`: indexed, iterated, `.len`, `.ptr`, bounds-checked, and copied, assigned, compared and lent as a slice whole, as any `[16]f32` is (D-0230). Not whole in a packed struct, or inside a member of one, where it may start at any byte (`DZ0707`) |
| an array parameter, `float col[3]` | `&mut [3]f32`, and `&[3]f32` for `const float col[3]`. C passes a pointer to the first element; Dazzle passes the whole array by reference, so its length is checked at the call. One with no length, `float v[]`, is a pointer |
| a flexible array member, `int data[];` | left out: its length is C's to know. It takes no room in the struct, and is reached through a function of C's |
| a bit-field, `unsigned on : 1` | an ordinary member to read and assign. It has no address, so `&` on one is refused (`DZ0706`). A constant assigned to one, or given for it in a literal, must fit its width and signedness, as any constant must fit its type (`DZ0502`): `int s : 3` holds -4 to 3. A value known only as the program runs is truncated to the width, as C does |
| `enum` | `enum`, and each enumerator is also an untyped integer constant at the header's scope (D-0038), which is all an `enum` with no name gives: see "Enums" below |
| a member of an enum with no name, `enum { ON, OFF } state;` | left out, as there is no type to give it. The enumerators are constants, and the member keeps its place |
| `enum class` | `enum`, its enumerators reached only through it |
| a C++ standard library type, `std::string`, `std::vector<T>`, `std::function`, `std::unique_ptr<T>` | **not imported**: see "C++'s standard library" below |

### Declarations

| C / C++ | Dazzle |
|---|---|
| a function | a function, called as it is written: `rl::DrawText(…)` |
| a default argument, `int flags = 0` | the parameter may be left out, as a Dazzle default may (§7.2), and C++ supplies the header's value: `ImGui::Begin("Scene")` for `Begin(const char*, bool* = NULL, int = 0)` |
| an overload set | every overload is imported, and a call is resolved by exact types (§15.3) |
| a variadic `...` function | callable when it is **printf's kind**, and otherwise not imported: see "Variadic functions" below (D-0111) |
| member function | a method. A `const` one takes `&self`, any other `&mut self`. A class with both, `face()` and `face() const`, has one method of each, and the receiver chooses (§15.3) |
| `static` member function | an associated function (§7.3), called through the class: `shapes::Buffer::alive()` |
| a class's own `operator new` and `operator delete` | neither imported nor listed as left out: they are how C++ allocates the class, and the C++ that makes and frees one for Dazzle calls them |
| an operator | the operator trait it stands for (§11.2): see "Operators" below |
| constructor | a constructor call, `Counter(10)`: see "Constructors and defaults" below |
| destructor | run by C++, through its wrapper, where Dazzle drops the value: see "Destructors and copies" below |
| C++ copy constructor | not called: see "Destructors and copies" below |
| `static constexpr` or `static const` data member of a number, `bool` or enum type | an associated constant (§7.3) of the member's own type, with the value C++ gives it: `shapes::Buffer::MAX`. A static data member that is not constant is left out, with the reason |
| `namespace A::B` | a nested scope, `ns::A::B::thing`. An `inline` namespace adds no segment, as in C++. One may be named without the key: see "A namespace named bare" below |
| a `struct`, `class`, `union` or `enum` declared inside a C++ class | a type of its own, named through the class as through a namespace: `shapes::Buffer::Stats`, `shapes::Buffer::Mode::Write`. An unscoped enum's enumerators are the class's, `shapes::Buffer::Dirty`. A private or protected one is not imported, and a public member using it is left out, saying so. A struct declared inside a C struct is C's, at file scope, and keeps its own name |
| a public base, `class Square : public Shape` | its members are the derived class's: see "Bases and virtual functions" below |
| `virtual` method | callable normally, through the class's own vtable |
| template, of a class or a function | not imported unless an instance is named (§15.4) |
| macro `#define X 1` | a constant, emitted by its own name. An integer is untyped, so it behaves as a literal of its value does (§2.5) and one that does not fit its type is `DZ0502`: `#define MASK 0xFFFFFFFF` needs a type wider than `i32`; a float is `f32` when written with `f` and untyped otherwise (D-0038). A macro whose value is another expression clang can type keeps that type: raylib's `RAYWHITE` is a `Color` |
| function-like macro | not imported, since it is text and no function: a program that names one is told so |
| a `const` or `constexpr` variable of a number, `bool` or enum type, at a namespace's or the file's scope | a constant of the type it is declared with, as a Dazzle `const` is (§7.7), with the value the header gives it: `shapes::LIMIT` is an `i32`, `shapes::RATIO` an `f64`. One whose value the header does not give, or that is a pointer or a string, is left out with the reason |
| a global variable, `extern int counter;` | a `static` of its type (§7.7): `shapes::counter += 1`. The library owns it, so Dazzle neither builds nor drops it, and its value is what C or C++ gave it. A function touching one is `#[main_thread]`, unless it touches it inside `unsafe` (§22.5). One whose type does not cross, a reference or a C++ standard library type, is left out with the reason. One a header keeps to itself, `static int n;`, is not mentioned |

### Structs and classes

A C `struct` and a C++ `struct` or `class` become a Dazzle `struct`. What follows holds of a
member however it is named: `kind` in a method on the type is `self.kind` (§7.3), in a
closure there too.

- **Its public fields are fields.** Private and protected C++ members become padding that
  cannot be named: they stay in the type, since Dazzle never redeclares it. A field whose
  type Dazzle cannot name yet is left out the same way.
- **A literal names only the fields it sets.** The rest hold what C++'s `T{}` gives them:
  zero, or a member's initialiser. So `hz::WithDefaults{ used: 1 }` of `struct WithDefaults
  { int cap = 16; int used = 0; };` has `cap` 16. A class with such an initialiser, its own
  or a member's, is value-initialised by its default constructor, and the named fields are
  set over it. A C struct, and any C++ class whose default is all zero, is zero but for the
  named fields.
- **A class that only a constructor makes is not built with a literal** (`DZ0710`): see
  "Constructors and defaults" below.
- **A `const` member**, `const int k;`, is set by a literal, as C++'s aggregate
  initialisation sets it, and is read-only after. Assigning it or taking `&mut` of it is
  refused (`DZ0711`), since writing a `const` object is undefined in C++.
- **A reference member**, `int& r;`, is no field. It stays in the type as bytes, as a
  private member does, is listed as left out, and makes the class one only a constructor
  makes.
- **A packed struct or class**, by `#pragma pack` or `__attribute__((packed))`: a member of it
  may sit at any byte, so, like a bit-field, it has no address (`DZ0706`) and is read and
  assigned directly. This is every member of one some member of which is, or may be, where
  its type's alignment would not put it. A C struct may be packed to any number of bytes; a
  C++ class packed to more than one is a handle, and so is a struct or a class packed with
  bit-fields: its value is left out, with the reason.
- **A member with no address, a bit-field's or a packed one's, is copied for what only reads
  its value**: a `let`, an operator on numbers, a `for x` over an array in one, a `case` that
  binds with no `&`, printing it. **What needs the place itself is refused** (`DZ0706`), whether
  or not `&` is written: a method, whose `self` is a reference, `for &x` and a `parallel for`, an
  array's `.ptr` or a slice of it, `if let &x`, a `case` that binds with `&`. Copy it into a local first, and assign it back if it changed.

**One C++ type is one Dazzle type, whichever import reads it.** C++ has one type per
qualified name in a program, so when two imports declare the same one, both names lead to
it. ImGui's SDL3 backend header only declares `struct SDL_Window;`, and SDL's header defines
it, so an `^mut sdl::SDL_Window` passes where `imgui::ImGui_ImplSDL3_InitForOpenGL` wants
`imgui`'s, with no cast. The import that defines the type describes it; one that only
declares it adds a name for it.

### Constructors and defaults

A C++ constructor is a constructor call, `Counter(10)`.

- **Some classes are made only by a constructor**, as C++ makes them: a class with a
  virtual function, its own or a base's; with a `virtual` base; with a constructor it or a
  base declares; with a private or protected data member; or with a member or base that is
  such a class or has no default constructor. A literal of one is refused (`DZ0710`), and
  its help names the constructor to call. Why: such a class is no C++ aggregate, or its
  members are made by running code. Writing its fields would leave out the vtable, so a
  virtual call on it would crash, or would step around what a constructor does.
- **A class that declares no constructor has the default one C++ gives it**, `pr::Poly()`,
  where C++ gives one. An abstract class has none, and neither does one with a member that
  cannot be made with no arguments.
- **A class that C++ does not make by zeroing it** is made at its default by its default
  constructor, as `T()` makes it. That is any class that is not a C++ POD: one with a
  vtable, a constructor, or a member's initialiser (`int cap = 16;`), or one holding such a
  class. A declaration with no value, `let p: pr::Poly`, a field left to its default, and an
  element `List::resize` builds all hold what that constructor made, vtable and
  initialisers included.
- **A class with no default constructor has no default**: one whose constructors all take
  arguments, an abstract class, or one with a member that cannot be made with no arguments.
  A declaration of it with no value is refused, and so is what builds an element at its
  default, `List::resize` (`DZ0590`). A `List` of it is otherwise like any other.
- **A POD is all zero at its default**, as C makes it.

### Destructors and copies

- **A destructor is run by C++**, through its wrapper, where Dazzle drops the value, as
  Dazzle runs a type's own `drop`. An exception it throws is a panic naming it, ``C++
  exception from `hz::Owner::~Owner` `` (§15.6).
- **A class with a non-trivial destructor, or that C++ does not say is trivially
  copyable, is move-only in Dazzle**, whether or not it has a copy constructor, which is
  never called. So Dazzle drops it once, and C++ runs its destructor once: C++'s RAII types
  obey Dazzle's rules with nothing to write. Why: through C, a copy would copy its bytes,
  and the destructor would then run twice on one resource (D-0146).
- **A trivially copyable class is plain data**, and copies as C copies it.

A C handle held by value, such as raylib's `Texture2D`, is plain data too: Dazzle copies it,
as C does. A struct that holds one and frees it declares a `drop`, and the `drop` makes it
move-only (§6.3), so the handle is freed once. A struct holding C's allocation by pointer
writes `own ^T` instead (§6.3).

```dz
struct Texture {
    handle: rl::Texture2D
}

impl Drop for Texture {
    #[main_thread]                      // raylib is not `thread_safe` (§15.1)
    fn drop(&mut self) { rl::UnloadTexture(handle) }
}
```

### Operators

An operator, a member one or a free one whose first operand is the class, is the operator
trait it stands for (§11.2), so `a + b` is written as on a Dazzle type.

- `+ - * / %` are `Add`, `Sub`, `Mul`, `Div` and `Rem`, at the right operand's type.
  Unary `-` is `Neg`, and `+= -= *= /= %=` are `AddAssign` and its siblings.
- `==` with the class itself is `Eq`, and `<` with `==` is `Ord`. `!=`, `<=`, `>` and `>=`
  are made from `Eq` and `Ord`, as for every type.
- `operator[]` returning `T&` is `IndexMut`, and returning `const T&` is `Index`.
- **A non-`const` `operator[]` may end its object's views**, as C++'s may grow the object
  (`std::map` inserts what it is asked for). `g[i]`, read or written, on a `let mut` or
  through a `&mut`, ends every view into `g`, so `let r = &mut g[0]` is dead at the next
  `g[100] = 1` (`DZ0413`). A `const` one ends nothing, and through a `&g` it is the one
  called, so several elements can be read at once that way. A Dazzle type's `IndexMut` ends
  nothing (§11.2).
- The rest, `operator()`, `operator=`, a conversion, `<<` and the like, are left out with
  the reason.
- An operator is a method like any other to the recipe: from a header without `keeps` it is
  `unsafe` to call, and one not `thread_safe` runs on the main thread (§15.1).

### Bases and virtual functions

A class with a public base, `class Square : public Shape`, has the base's public methods
and fields as its own, and its bases' in turn: `sq.doubled()` calls `Shape::doubled`, and
`sq.tag` is `Shape`'s field.

- Its own members hide the base's of the same name. A name two bases both give is left out,
  since C++ cannot say which is meant either.
- A `&Square` is a `&Shape` where one is wanted (§7.3). The pointer is moved to wherever C++
  put the base, so a second base of several is reached correctly. A `&Shape` is not
  converted back to a `&Square`.
- A field of a `virtual` base is left out with the reason, since C++ places it as the
  program runs; its methods are inherited.
- A private or protected base gives nothing.
- A base that is a template's instance, as in Jolt's `class ShapeSettings : public
  RefTarget<ShapeSettings>`, gives its members as any base does, with the template's
  parameters as the instance binds them: `settings.SetEmbedded()` is `RefTarget`'s.
- A class kept on the heap (§15.6) is passed as its base as any other is.
- **A `virtual` method is called through the class's own vtable**: `Shape::doubled`
  calling `area()` reaches `Square::area`.
- **A Dazzle struct cannot inherit from an imported class** (`DZ0541`); §15.6 says how to
  implement one in C++.

### Unions

A C `union` is a type whose members are the same memory, as in C. It is not a Dazzle
`union`, which is tagged (§7.5). (D-0041)

- A literal sets one member; setting more is `DZ0705`, since all but the last would be
  overwritten.
- Any member may be written, and a number member read, since every bit pattern is a number,
  but for what a tag vouches for (below).
- **Reading a member whose type has bit patterns that are no value is `unsafe`**
  (`DZ0528`): a `bool`, an enum, any pointer, `^cstr`, a function, or a struct or array
  holding one. Nothing records which member was written last, and a `bool` holding 2, or a
  pointer made of an integer, is undefined behaviour. `unsafe { ev.key.down }` vouches that
  the member holds one. A type with a tag, below, is such a type wherever a member of it is, so
  a `switch` on one inside a union without a tag takes `unsafe` too: nothing says its tag is
  there.
- A number inside such a struct member, `ev.key.code`, is safe to read, since only it is
  read.
- The members of an anonymous `union { … };` in a C struct are the struct's own, and share
  their bytes: each is read as a union's member is.

**One with a tag is read by `switch`**, as a Dazzle union is (§10.3), where its recipe names the
tag, `tags` (§15.1): a union whose first member is the tag, as SDL's events are, a struct with a
tag beside an anonymous union, or one beside a union with a name. (D-0237)

```dz
// tags = { "SDL_Event.type" = { key    = ["SDL_EVENT_KEY_DOWN", "SDL_EVENT_KEY_UP"],
//                               motion = "SDL_EVENT_MOUSE_MOTION" } }
let mut ev = sdl::SDL_Event{}
while sdl::SDL_PollEvent(&mut ev) {
    switch ev {
        case key(&k)   { press(k.scancode, k.down) }    // a `bool`, with no `unsafe`
        case motion(m) { look(m.xrel, m.yrel) }         // a copy
        case other(t)  { ignored(t) }                   // `t` is the tag
    }
}
```

- **It is C's type still**: the same bytes, passed to C and back, kept in a list or a struct as
  any other. A `case` refers to the member where it is, or copies it, and converts nothing.
- **`case other(t)` is every value the recipe gives no member**, which C may add to at any
  time, and `t` is the tag, a number: an enum's as the integer it is held in, since it may be
  none of the enum's names. A `switch` with no `default` names every member and `other`.
- **Writing the tag, or what shares its bytes or its members', is `unsafe`** (`DZ0528`), in a
  literal too, since the two go together: after `ev.type = SDL_EVENT_KEY_DOWN` a `switch`
  reads a `key` nothing wrote. Assigning a whole value is safe, and so is C's writing one, `&mut
  ev`. `case real(&mut r)` writes the member its tag says is there, so it is safe where the tag
  is beside the union, and `unsafe` where the tag is among the member's own bytes, as in SDL's.
  Where every member the recipe names is made of numbers alone, any bits are one, and nothing
  asks for `unsafe`.
- **A reference to a member ends when the whole is written**, as one to a union's payload does
  (§6.7): `k`, above, is not used after a call given `&mut ev`. So a function that writes one
  behind a `&mut` says `kills`.
- **A C++ object owns memory no field of it shows**, and a reference a method returned may be into it, so assigning over the
  object ends the reference, as a call of a method that may change it does (`DZ0413`, T-1147). It ends one to a
  field of the object too, `&t.n`: the object is kept where C++ made it, and the new one is somewhere else.
  A reference to the object whole, `&t`, finds the new one. A function that does either to a
  `&mut` parameter says so, `fn reset(t: &mut c::Node) kills t` (§6.7). So for a class with a
  destructor, and for one with none that has a pointer in it, public or private, its base's or a
  member's, since a method may free what that points at (T-1453). A class of numbers alone has
  nothing to free, and nothing is said of it.
- **A call into C may write any of the library's globals**, so it ends a reference into one that has a tag, or that
  is a C++ object: `switch c::g_val { case flag(&b) { … } }` reads `b` before the next call into C, by this function or
  by one it calls, a callback C runs included (`DZ0413`, T-1146). So for what a `&c::Val` parameter refers to, which may
  be the global. No clause says it, as none says what is written through an `Rc` (§14.5): the bodies of the whole program do. Take the
  member by value, `case flag(b)`, or copy the global, `let v = c::g_val`, to hold it longer. A member of a global
  with no tag stays where it is whatever C writes there.
- The `switch`'s subject is a place with a name, `ev`, `self.last`, `events[i]` or `p^`, since
  its arms refer into it. What a call returns is given a `let` first. The place is found once,
  whatever finding it runs: a type's `Index`, or `events[next()]`.
- Outside a `switch` its members are read as any C union's are.

### Function pointers

A C function pointer, `void (*)(const RGFW_event *)`, is an optional function,
`(unsafe fn(^RGFW_event))?` (§5.4, §9.2), since C's may be null. It is C's pointer itself, null
for `none`, so a struct holding one keeps the header's layout.

**One C gave is called in `unsafe`** (`DZ0528`). Nothing says that the function is of the type its
declaration has: a loader, `dlsym` or `SDL_GL_GetProcAddress`, returns the same type for every
function it finds. The type says so, `unsafe fn(…)` (§5.4), and so it holds for what a C function
returns, for a C struct's field, whoever filled it, for a C global, and for what C passes to a
Dazzle callback, wherever Dazzle keeps it after. (D-0235)

- A Dazzle function is handed to C as a callback by giving it where one is wanted, as any
  value is given where its optional is.
- A literal or a declaration with no value leaves a field of one `none`, which C sees as
  null.
- One C hands back is called through `or` or `if let`, `unsafe { (cfg.on_tick or return)(3) }`.
  Calling it directly is refused (`DZ0503`).
- A function pointer held in a global variable or named by a macro, as a loader such as
  glad declares every OpenGL function (`#define glClear glad_glClear`), is an `unsafe fn(…)`
  and no optional: `unsafe { gl::glClear(mask) }`.
- A Dazzle callback that C hands a function pointer takes it as C's type, `(unsafe fn(i32))?`.
- A loader's result is given its real type once, `unsafe { p as ^void as (fn(f32) -> void)? }`,
  or `p as (fn(f32) -> void)?` of a `void *` (§10.6), and is a plain function after.
- **A C function named as a value** is a plain `fn(…)` where calling it is safe with no more
  asked of each call. One `unsafe` to call, or whose text, whose `frees` or whose `nonnull` is
  checked where it is called, is an `unsafe fn(…)`.
- **A function whose `kills` names a static is not given to C** (`DZ0568`, §6.7). C may run it in
  that call or in any later one, and no clause of a call into C says so, so a view of the static
  would not be known to have ended. An event handler writes a static, or adds to an array of a
  fixed length, which moves nothing; the program does the rest when C has returned:

  ```dz
  static EVENTS: [4]i32 = [0, 0, 0, 0]
  static HAVE: usize = 0

  #[main_thread]
  fn on_event(n: i32) {
      if HAVE < 4 {
          EVENTS[HAVE] = n
          HAVE += 1
      }
  }
  ```
- Which thread a callback may run on is the recipe's `same_thread` (§15.1).

### Enums

A C or C++ enum's variants are a closed set to `switch`, as a Dazzle enum's are, and
reflection lists them with the values the header gave them (§13; D-0111). C and C++ let an
enum hold a value none of its variants has. One that reaches a `switch` panics there, naming
the value and the enum, `` `9` is none of `Color`'s variants ``, rather than running no arm.
This holds for an `enum` and an `enum class` alike.

### Variadic functions

A variadic function of **printf's kind**, declared `format(printf, N, N+1)` with its format
as the last fixed parameter, as `ImGui::Text(const char* fmt, ...)` and `SDL_Log` are, takes
one text where the format was: `ImGui::Text(format!("{} fps", fps))`. The call passes it
after a `"%s"` format, so a `%` in it is printed, never read as a specifier, and nothing
unchecked crosses. Any other variadic function is not imported; use a fixed-arity one. (D-0111)

### C++'s standard library

**A C++ standard library type does not cross**: `std::string`, `std::vector<T>`,
`std::function`, `std::unique_ptr<T>` and the rest. A declaration whose type uses one by
value or by reference is left out, with its reason shown, and a program reaches it through
a shim of its own (§15.6). (D-0147, D-0150)

Three forms cross, since none of them carries ownership:

- `std::string_view` as a parameter takes a `&str`.
- `std::span<T>` and `std::span<const T>` as parameters take `&mut []T` and `&[]T`.
- A pointer to one, `std::string*`, is a handle (D-0040), named through the import's key,
  `lib::std::string`. A pointer to a template's instance is a handle named with the
  arguments the header writes, `std::vector<int>*` as `^mut lib::std::vector<i32>`, each
  instance a type of its own. An argument that is a standard library type is named as a
  handle is, `lib::std::vector<lib::std::string>`. Two instances Dazzle would name alike,
  `std::vector<long>` and `std::vector<long long>` where both are `i64`, are not both that
  type: what uses the second is left out, saying why.

A view returned or held in a field is left out, since what it points at lives as long as
C++ says.

### A namespace named bare

A header's namespace is reached through its dependency's key, `imgui::ImGui::Begin`. When
most of a library sits in one namespace, as `ImGui::`, `b2::` and `JPH::` do, the dependency
may list it, and every file of the module then writes it as C++ does:

```toml
[dependencies]
imgui = { cpp = "imgui", namespaces = ["ImGui"] }
```

```dz
ImGui::Begin("Scene")                          // what `imgui::ImGui::Begin` is, which still works
ImGui::SetNextWindowPos(&imgui::ImVec2(16, 16), imgui::ImGuiCond_FirstUseEver)
imgui::ImGui_ImplOpenGL3_Init("#version 330 core")   // the header's globals keep the key
```

- A nested namespace is written as C++ writes it and named by its last segment:
  `namespaces = ["b2::detail"]` gives `detail::`.
- The name is the module's, as a `[names]` choice is (§3.2), and is not passed on to
  modules depending on it.
- **It must be free.** A dependency key, a declaration of the module, a `[names]` choice or
  another listed namespace that already has the name is `DZ0318`, on the manifest's line,
  and is never shadowed: `ImGui::` would then mean one thing to the compiler and maybe
  another to its reader.
- A name the header does not declare as a namespace is `DZ0301`. `namespaces` on a
  dependency that is not a header is refused: a Dazzle module's own dependencies are reached
  with `via`.
- The full path stays valid, and is a hint (`DZ0319`) whose fix, which `dz fix` applies,
  drops the key: `imgui::ImGui::Begin` becomes `ImGui::Begin`.

See D-0109.

### Which calls are safe

The importer only teaches the compiler what exists. A call into a C header is emitted as the
call it names, `InitWindow(1280, 720, "Dazzle")`, and one into a C++ header as a call to its
wrapper (§15.6). **Whether it is safe to call depends on what it can be handed, and on what
its recipe vouches for** (§15.1). (D-0094)

- **A function that takes only values is safe to call.** Numbers, enums, a callback, a
  handle, and a struct by value with no pointer inside it, checked through every field,
  cannot carry a pointer to Dazzle memory for C to keep: `InitWindow(1280, 720, "Dazzle")`,
  `DrawText("Ready", …, DARKGRAY)`.
- **A C string is a pointer to the text, checked where it is passed.** Text that lives as long
  as the program is safe to give C, which may keep it: a literal, a `const &cstr`, or what a
  recipe's `static_text` returns. Text that dies sooner, a `String`'s or a `&cstr` taken from
  one, needs `unsafe` where it is passed (`DZ0528`), until the recipe vouches for the
  library with `keeps`; and a function `keeps` lists takes only text that lives as long as
  the program. So `DrawText(format!("Score {}", s), …)` is safe once raylib's recipe has
  `keeps`. A struct passed by value with a C string inside counts as a pointer, since its
  text cannot be told apart where it is passed. (T-0615)
- **A function that takes a pointer, a reference, or a struct with one inside it is
  `unsafe` to call** (`DZ0528`), until the recipe vouches for the library with `keeps`. So
  is a C++ method or constructor, which C++ hands `this`. Why: C could keep the pointer
  after the call, and nothing in Dazzle would notice when what it points at drops.
- **With `keeps`, every such function is safe to call except the ones it lists**, which keep
  a pointer past the call and stay `unsafe`. The recipe holds the claim once, rather than
  an `unsafe` at every call.
- **A result that is nothing but the raw pointers a call was given has no tie** (§6.7). The
  pointer says nothing of how long what it points at lives, and a handle may be freed while
  the result is held. `int* first_score(Person*)` and `const char* person_name(Person*)`
  return untied pointers, which `or` and `if let` turn into references only in `unsafe`,
  `unsafe { c::first_score(p) or return }` (`DZ0418`). `int& first_score(Person*)` is
  called in `unsafe` (`DZ0418`). A result in a reference, a receiver, or a slice `spans`
  made keeps its tie.
- **A pointer the header says is never null takes no `null`.** That is one named by
  `__attribute__((nonnull))`, or by `nonnull` with no list, and one typed `T * _Nonnull`.
  The function reads it without looking, so `c::name_len(null)` is refused (`DZ0712`).

A pointer a library keeps that is typed `void*`, such as a callback's user data, needs no
entry: making a `^mut void` from a Dazzle pointer is a cast, which is `unsafe` already
(§5.2). Forming any other pointer is safe as always.

A wrapper is seldom needed to make a call pleasant. A `String` or a `Path` is passed where
the header wants a `const char*` (§7.2), and the module carrying the recipe may give the
header's types the language's traits, such as `+` on a vector struct (§7.6). A library that
hands out handles and takes them back is another matter, which its binding settles (below).

### A binding for a library with handles

A library that hands out handles and takes them back, such as SDL's windows, ImGui's
contexts or a physics world's bodies, is wrapped once in a Dazzle module, its **binding**.
Programs use the binding, not the library. Each handle's life is the library's own: which
call makes it, which frees it, and what may be done with it in between. That differs from
one library to the next, so the binding is where it is written down, in Dazzle, next to the
calls, and not in the recipe.

The binding holds each handle in a struct that owns it: an `own ^T` field, freed in the
struct's `drop` (§6.3). Storing a pointer in an `own` field is `unsafe` unless the recipe
lists its function in `owns`, so the binding writes that `unsafe` where it takes ownership,
vouching for the library there. Everything else is safe:

- the struct is move-only, so the handle has one owner, is freed once, and cannot be used
  after it is freed;
- the binding's methods call C with the handle, so the program passes the struct by `&mut`,
  and no function of the program needs a `kills` clause for the library's sake.

```dz
pub struct Window {
    handle: own ^mut sdl::SDL_Window = null
}

impl Window {
    pub fn new(title: String, width: i32, height: i32) -> Window {
        return Window{ handle: unsafe { sdl::SDL_CreateWindow(title, width, height, 0) } }
    }

    pub fn show(&mut self) {
        sdl::SDL_ShowWindow(handle)
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        sdl::SDL_DestroyWindow(handle)
    }
}
```

**What the binding lends and must not lose is a `view struct`.** A `&mut Window` given to the program
is one it may write a whole new `Window` over, or hand to `replace`, which takes yours out. Where the
library or the binding still needs the handle, a frame's command list or a body that belongs to its
world, lend a `view struct` over the raw pointer instead, with methods of its own and a `tie` that says
what it is lent from:

```dz sketch
pub view struct Commands {
    raw: ^mut gpu::CommandList    // not `own`: the frame's, which frees it
    tie @list = raw

    pub(module) Commands(list: &mut gpu::CommandList into @list) {
        raw = list
    }
}

impl Commands {
    pub fn draw(&mut self, vertices: u32) {
        gpu::cmd_draw(raw, vertices)
    }
}

impl Frame {
    pub fn commands(&mut self) -> Commands in self {
        return unsafe { Commands(&mut gpu::frame_commands(handle)^) }
    }
}
```

`replace` and `take` refuse it (`DZ0517`), since it is a view, and one assigned over another frees
nothing: only which list the name refers to changes. Its pointer is private, so a program reaches the
handle through the methods alone. (T-1124)

**The `tie` is what keeps it from outliving the frame.** A raw pointer says nothing of what it points
into, so a view struct that holds only one, and no `tie`, may be kept past what lent it and nothing is
checked. With the tie it holds a view as a `&mut` does: a function that returns one says what it is
`in`, `commands` above, and one used after the frame is gone is `DZ0413`. The `unsafe` is where the
binding vouches that the pointer the library gave is into the frame. (T-1137)

A binding for a library that is not `thread_safe` marks these `#[main_thread]` (§15.1), as
SDL's must be. A raw handle passed through the program's own functions instead, `fn
start(window: ^mut sdl::SDL_Window) kills window`, points at memory the check cannot see,
so it cannot tell what a call through it ends. That call is `DZ0436`, and its help names
the binding. (T-0678)

### A binding written from the header

**`dz bind <key>` writes the first draft of a library's binding**, from the header the
project imports as `<key>`, into `bindings/<key>` (`--out` for elsewhere). It is a module
of its own: its manifest carries the library's recipe and depends on the library privately,
as `native`, and programs depend on the binding in place of the library. A binding is
published as any module is, in a repository of its own that programs fetch with `git`
(§3.2): raylib's is `rl = { git = "https://github.com/dazzle-lang/raylib", version =
"0.5.1" }`. (D-0173)

- **Every function of the header gets one of the binding's**, under the name Dazzle spells
  it, `DrawText` as `draw_text`, with the header's comment. Its doc comment ends with the
  declaration it calls, ``The library's `DrawText`: `void DrawText(const char *text, …)`.``
- **What the types show is safe is a plain call.** That is a function taking and returning
  numbers, `bool`, enums, structs of those, and text the library does not keep, `&cstr`.
  Text it keeps (the recipe's `keeps`) is a `const &cstr`, which never dies. A struct that
  is only a vector, two to four numbers of one type, is `std`'s (§14.4): `SDL_FPoint` is a
  `Vec2`, `SDL_Point` a `Vec2i`, converted at each call, and a slice of them is handed to
  C as it is where the layouts agree; a matrix or a quaternion is `std`'s `Mat4` or `Quat`
  the same way. So a program has one vector type, whatever libraries it uses. Another
  struct of numbers, `Color`, `Rectangle`, is the binding's own, converted at each call, so
  the binding can give it methods and operators; a header's constant of one, `RAYWHITE`, is
  the binding's too. (D-0173)
- **Anything else is set apart under `#[review("…")]`** (§12.8): a pointer, which may be to
  one value or to many and may be kept, a struct holding one, a callback, and text the
  library returns. Its body is the call commented out, and the text says what is to be
  decided. A program cannot call it, and `dz check` on the binding lists every one, so a
  draft never passes for a finished binding. Names never decide: they group what is set
  apart, by the type it touches, and suggest, `UnloadTexture` as a `drop`.
- The library's other declarations, its enums, constants and structs that hold a pointer,
  are exported as they are (§3.2). A review may write them as the binding's own instead, as
  raylib's and raygui's do, so a program reaches the library through the binding alone: an
  enum of the binding's has `name()` and `from_value` (§7.4), and its variants need not
  repeat its name, `rl::KeyboardKey::LEFT`.
- **What Dazzle spells one way is bound one way.** A C++ overload set is one function of the
  binding's, the first overload the types show safe. Two functions Dazzle would spell
  alike, `SDL_Log` and `SDL_log`, keep their C names. A function taking a `va_list`, which
  Dazzle cannot make, is not bound. What the header calls by a word Dazzle keeps is given
  another name by the draft's recipe, `rename = { match = "match_" }` (§15.1).
  `--strip-prefix Gui` leaves a prefix every function has off their names, since the
  binding's own name says it: `GuiButton` is `gui::button`.
- **A binding is written over the bindings it depends on.** raygui's header includes
  `raylib.h`, which the raylib binding reads: those declarations are that binding's, so this
  one binds none of them, and depends on it, `pub = true`, since its signatures name its
  types. Each is spelt as that binding spells it: its own copy, `rl::Rectangle`, converted
  field by field; what it exports as the library's, as it is; and a type
  it owns, whose library value is its own, `rl::Font`, sets the function apart.
- **Run again, as the library changes, it keeps what a person wrote.** A function is found by
  the declaration its doc comment names, whatever the review renamed it or wherever it moved
  it. What the header has and the binding does not is written to `src/added.dz`, by the same
  rules, and its new types and constants are exported. A function whose declaration changed,
  or that the header no longer has, is marked `#[review("…")]` with what it was and is, so
  no program calls it until a person has looked. What the binding leaves out on purpose it
  says, in the form the draft writes for a `va_list`'s, ``// Not bound: `rlglInit`,
  `rlglClose`: why.``, and a run leaves it out again; a struct the review copies under a name
  of its own keeps the draft's ``/// The library's `rlDrawCall`.`` over it.

The review makes each function safe the way the section above says, then removes the marker.

## 15.3 Overloads

Dazzle has no function overloading (§7.2), but C++ headers are full of it. Every overload of
an imported name is imported, and a call is resolved by the types of its arguments, using
exact matches only: no implicit conversions, no promotion, no SFINAE. A type's
`ImplicitAs` (§7.2) is not tried either: it converts an argument once the function is
known, and never chooses one.

This holds for a free function and a member function, `static` or not. The call reaches the
overload that takes as many arguments as it gives, counting those its defaults supply, and
whose parameters its arguments fit. Each argument is typed as that parameter would type it,
so a literal takes the type its context gives. When several fit, exact types settle it, as
for a constructor (§7.2).

- ImGui's `Combo` has three overloads, and `Combo("Preset", &mut current, "A\0B\0")`
  reaches the one whose items are a single string.
- `counter.add(5)` and `counter.add(point)` reach the two `add`s of one C++ class, and
  `Buffer::widest(a, b)` and `Buffer::widest(a, b, c)` its two `widest`s.

**A method with a `const` and a non-`const` overload taking the same parameters**, as Jolt's
`PhysicsSystem::GetBodyInterface()` has, is chosen by its receiver, as C++ chooses by the
object's constness. A receiver that can be written, a `let mut` or a `&mut`, calls the
non-`const` one; one that can only be read, a `let` or a `&`, calls the `const` one.

When two overloads both match exactly, or none does, the error lists the candidates with
their parameter types and asks you to disambiguate:

```dz sketch
rl::DrawTextureEx@(Texture2D, Vector2, f32, f32, Color)(tex, pos, 0, 1, tint)
```

The `@(...)` suffix names a specific signature. It is rarely needed, and exists so that no
header is ever uncallable. **It is not built yet** (`DZ0223`), and will be when a library
needs it: until then, arguments whose types pick one overload choose it, and a C++ wrapper
can give the one meant a name of its own.

## 15.4 Templates

Templates are not mapped onto Dazzle generics. Instead, a project names the instances it
wants under `[cpp.instantiate]`, and each is imported as an ordinary concrete type:

```toml
[cpp.instantiate]
"JPH::Array<JPH::BodyID>"      = "BodyIdArray"
"JPH::Ref<JPH::Shape>"         = "ShapeRef"
```

```dz
let bodies: jolt::BodyIdArray
```

- The Dazzle name is a name of the header's module, whatever namespaces the C++ type sits
  in. Its wrappers write the instance itself (§15.6).
- The type's members are the template's, with its parameters bound to the arguments named
  here, so `Pair<int>`'s `sum()` returns `i32`. A member whose type does not follow from that
  binding (`typename T::value_type`) is left out with its reason, like any other declaration
  that cannot be mapped.
- A field, parameter or result whose type is an instance of the library's own template is
  the type named here for that instance: `Pair<int> ends;` in a class is an `IntPair`. One
  whose instance is not named here is left out, with the reason saying so.
- A template of the C++ standard library, `std::vector<float>`, is refused on the
  manifest's line: its types do not cross (§15.2, D-0147).

A function template's instance is named the same way, and is a function of the header's
module, its parameters and result the template's with its arguments bound:

```toml
"shapes::biggest<int>"    = "biggest_i32"
"shapes::biggest<double>" = "biggest_f64"
```

```dz
let most = shapes::biggest_i32(3, 9)
```

A member function template's instance is named through its class. It is a method of the
class's type, by the receiver rules of §15.2, or an associated function when the template is
`static`:

```toml
"shapes::Scaler::scaled<int>" = "scaled_i32"
"shapes::Scaler::twice<int>"  = "twice_i32"
```

```dz
let big = scaler.scaled_i32(5)
let two = shapes::Scaler::twice_i32(21)
```

A member function template with no instance named is left out, with the reason, and a
class's own instance does not take its base's.

Why: this covers the real cases, a handful of instances per project, without the enormous
complexity of unifying two different generic systems.

## 15.5 Exporting Dazzle to C

A module whose `[build] output` (§3.1) is `"static-lib"` or `"shared-lib"` builds a library a
C program links, with the C header that declares it. It is the path for adopting Dazzle inside
a codebase you already have.

```toml
[build]
output   = "static-lib"         # or "shared-lib"
init     = "Engine_Start"       # optional: the names of the setup, below
shutdown = "Engine_Stop"
```

```dz
#[export]
fn engine_update(w: &mut World, dt: f32) -> i32 { ... }

#[export(c)]
fn engine_name() -> const &cstr { ... }     // the same: `(c)` changes nothing
```

`dz build` writes the library and `<module>.h` into `build/`: `libengine.a`, or `engine.lib`
where the C compiler is MSVC or a clang that targets it; `libengine.so`, `libengine.dylib`, or
`engine.dll` with the import library beside it. A C++ program includes the same header, whose
declarations are `extern "C"`. (D-0146)

**Only `#[export]` functions are the library's C surface.** The library's other functions, and
those its dependencies mark, are not in the header, and a shared library does not export them.
The attribute goes on a function at module level of a module that builds a library; anywhere
else, a program included, it is an error (`DZ0315`). Marking a function changes nothing for the
Dazzle code that calls it, and does not make it `pub`.

**An exported function keeps its name.** So the name must be one C and C++ leave free: not a
keyword of either, a function of the C library, or a name that starts with `dz_`, holds `__`, or
starts with `_` and a capital. Every library in a program shares one space of names, so start
yours with the library's own.

**Its signature holds only types C has a spelling for** (`DZ0713`):

| Dazzle | In the header |
|---|---|
| `i8` … `u64`, `usize`, `isize`, `f32`, `f64`, `bool` | `int8_t` … `uint64_t`, `size_t`, `intptr_t`, `float`, `double`, `bool` |
| `char` | `uint32_t` |
| an enum `Kind` of module `engine` | `engine_Kind`, its integer type, and `engine_Kind_Idle` for each variant |
| `&cstr`, `const &cstr` | `const char*` |
| `&T`, `^T`, `&mut T`, `^mut T`, `^void` | `const T*`, `T*`, `const void*` |
| `(&T)?`, `(&cstr)?`, `(fn(…))?` | the same pointer, null for `none` |
| `fn(A) -> B` | `B (*)(A)` |
| a struct `World` | `engine_World`, by value or through a pointer |

There is none for a `&str`, a slice, an array, any other optional, a tuple, a union, a generic
type or one instance of it, a closure (`view fn`), a trait used as a type, a view struct, or an
owning type of `std` such as `String`; nor may the function be generic or fail (`!->`). Pass the
parts, or a pointer to a struct that holds them. A type of an imported C library is refused for
now too, since the header would have to include that library's.

**A struct that crosses is written out in the header**, every field, private ones too, so that C
gives it the size Dazzle does and can hold one by value. It may hold what could not cross alone:
an optional field is a `struct { bool has; T value; }` (its flag a `uint32_t` before most structs, §9.3), a `List<Unit>` its pointer, length and
capacity. What C does with those is its own business; the fields are Dazzle's to change. Its
layout is §7.3's, and it holds no pointer to an owner arena. A struct that owns memory is dropped
by Dazzle alone: C passes one it was given by value to an exported function that takes it, once,
and does not copy it. C checks none of Dazzle's rules, so a reference it passes must point at a
live value, and at one nothing else is using while it is `&mut`.

**The library's setup is two functions the build writes**, named `<module>_init` and
`<module>_shutdown` unless the manifest says otherwise. The init makes the library's statics, and
those of every module it uses, then runs its **`on start`**, if it has one. The shutdown stops the
workers of the pool (§22.3) and drops the statics (§7.7). C calls the init once, before anything
else, and the shutdown once, after everything else; there is no second init. In a debug build an
exported function called before the init, or after the shutdown, panics and says which; an
optimised build does not check.

- **The thread that calls the init is the library's main thread** (§22.5): call every function
  marked `#[main_thread]` there. The header's comments do not say which they are, and nothing
  checks C's calls.
- **A panic ends the process**, the caller's too, as it ends a Dazzle program. The library
  installs no signal handlers, which are the program's, so an access violation in it is reported
  as the program reports its own.
- **A static library leaves the C libraries it uses to the program's link.** `dz build` prints
  what to add. A shared library links them itself.
- A shared library is not made to be unloaded, and a program links one Dazzle static library:
  two would each bring the runtime. Any number of shared ones may be in a program.

`dz test` tests a library as any module (§17.3). There is no program in one, so `dz run` says so,
and it is built neither for the web nor with `--profile`, and takes no `[build] files`. TCC does
not build one.

## 15.6 How a C++ header is reached

A header is **C++** when it declares something only C++ has, and does not parse as C. That
is a namespace, a class with methods, an `enum class`, a reference or a default argument, a
function with C++ linkage, or a template named in `[cpp.instantiate]`. A header that is C,
or that parses as C whatever its extension, is included by the generated C and called
directly. A C++ one never is, since C cannot read it. (D-0146)

- **The whole header is wrapped.** `dz` writes an `extern "C"` function over each of its
  functions, methods and constructors, one for each arity when there are default arguments,
  and over each class's destructor and default constructor. Each is a file of its own,
  compiled by the project's C++ compiler (§16.5) with the recipe's include dirs and defines,
  at the build's optimisation level.
- **They are compiled once for each project.** The objects are kept in its `build/wrap/`, in
  a folder for the header's module, the compiler and its flags. The first build of ImGui
  compiles every wrapper, in parallel, and calling `ImGui::Button` for the first time later
  compiles nothing. The program, its tests and its profiled build use the same ones. A
  wrapper is compiled again only when its text, or a header it reads, has changed. The link
  takes only the wrappers the program calls, so a declaration whose definition the recipe
  leaves out costs nothing until it is called.
- **What crosses is what C has**: numbers, enums, pointers, and references as pointers. A
  class passed by value is passed as a pointer to it and moved from, and one returned is
  built in the caller's place. A printf-like variadic is passed its text after a `"%s"`
  (§15.2).
- **A class is a C struct of the same layout**: the same size and alignment, its public
  fields at their offsets, and the rest padding Dazzle cannot name. The layout is checked
  against C++'s when its wrappers compile. So a class is a value like any other, held in a
  field or a `List`, and its fields are read without a call.
- **A class is moved as its bytes only when C++ says it is trivially copyable.** Any other
  is kept on the heap and held by pointer, and moving it moves the pointer. That is a class
  with a copy or move constructor or assignment, a destructor or a vtable, its own or a
  member's or base's, or whose copy and move constructors are all deleted. Its object stays
  where its constructor built it, which builds it there, with no temporary. One C++ hands
  out by reference or pointer is reached as one Dazzle made is, through a pointer to it the
  runtime keeps for its address. A program sees no difference but the allocation.
- **A program that wraps a header is linked by the C++ compiler**, so the C++ runtime the
  library needs is there.

Some declarations are not reached yet, and are left out of the import with their reason, as
anything §15.2 cannot map is: a member that holds a class kept on the heap or points to one,
a function pointer taking or giving one, and a pointer to a pointer to one.

A C++ class's bit-fields are placed in its C struct as a C header's are (§15.2). C and C++
lay out the same bit-field declarations alike on each ABI Dazzle targets, and the layout
check holds the two to it.

A wrapper over a declaration that does not compile is an error only for a program that calls
it, and it is a bug in `dz`, not in the program.

**A C++ exception that reaches Dazzle is a panic** at the call, naming the C++ function and
the exception's `what()`: ``panic: C++ exception from `thrower::Gauge::read`: over the
limit``. One that is not a `std::exception` says so. A destructor's exception, and that of a
default constructor run for a value built at its default (§15.2), are panics too, with no
location, since no call is written where they run. Each wrapper puts its call in a `try`,
which costs nothing where nothing throws, and which is left out where the compiler has
exceptions off. (D-0149)

**A Dazzle struct does not inherit a C++ class** (`DZ0541`). A library's virtual functions,
Jolt's `ContactListener` or a renderer's backend, are implemented in C++ the program writes,
in a file the recipe's `sources` build. That class forwards each virtual function to a
Dazzle function, through a function pointer and the state the program gives it. The error
that refuses `struct Printer : pr::Listener` writes that class to start from (D-0148):

```cpp
class DzListener final : public pr::Listener {
public:
    void* state = nullptr;
    void (*on_event_fn)(void* state, int) = nullptr;
    void on_event(int code) override { return on_event_fn(state, code); }
};
```

**A shim reaches what does not cross.** A declaration that uses a C++ standard library type
is left out (§15.2), and a program calls it through a C++ file of its own, listed in the
recipe's `sources`, whose header holds plain functions, views and handles. The conversion,
and any copy it makes, is then in code the programmer wrote. The help of a declaration left
out for that reason prints a shim to start from. (D-0147)

```cpp
// shim.hpp, imported by the recipe: what the program sees
namespace shim {
struct Meshes;                                   // a handle: Dazzle never sees inside
Meshes* load(std::string_view path);             // a view takes a `&str`, uncopied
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
