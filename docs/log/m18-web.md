# M18: the web

The 0.5 plan's headline (set by the user on 2026-12-09): `dz build --target web`, breakout
and then the roguelike in a browser, through Emscripten. Newest first.

## A program's files go with it, on every target (T-0716, r292)

`[build] files` replaces `preload` in `[build.target.web]`, so the desktop gets what the web
had: a desktop build copies the files beside the program after every build, an up-to-date
one too, since the stamp records what to copy, and only what changed, by length and time,
which the copy is given. What the last copy put there and the project no longer names is
taken away, by a record under `obj/dz`, so a save the program wrote beside itself stays. A
program that names `files` starts in its own folder, which the runtime finds from the system
(`GetModuleFileNameW`, `/proc/self/exe`, `_NSGetExecutablePath`), so `assets/` is found
however it is started; without `files` the working folder is left alone, for tools. The page
now shows a bar while its package downloads, which it did not: a game of 30 MB was a black
canvas for its first seconds. Files downloaded while the program runs were set aside by the
user (T-0717).

## A region's first chunk is 32 KiB on the web (T-0673)

On the web regions cost the roguelike's frame loop 2.6 MiB of peak, 15%, and bought no
speed: measured with the memory growing 64 KiB at a time, since Emscripten grows it in steps
of a fifth and the 20% first seen was one step. With no region stack there, a region's first
chunk is a `malloc` of at least 64 KiB, which a region of a few hundred bytes holds whole.
It is 32 KiB on the web now: the roguelike 0.9 MiB lower and `server`'s median 5.9 MiB, at
the same speed. Giving every chunk back to the heap would have saved more and cost `server`
three times its time, a threaded page's `malloc` taking a lock; 16 KiB cost `short_threads`
12%. The desktop's code is unchanged.

## The Mac's release carries LLVM's libclang too, for the web (T-0672)

The macOS archive now carries LLVM 23.1.5's `libclang.dylib`, which needs nothing outside
`/usr/lib`. On a Mac it reads only another machine's headers, a web build's. The Mac's own
headers are still read by Xcode's libclang, since Apple writes the SDK for that clang and
that clang compiles the program; whether LLVM's would do for both was not checked, with no
Mac here. So one process may load two libclangs, and `dz_cppimport` keeps one per `Reader`,
the host or another machine, loaded once, the two shared wherever they are the same library.
The release workflow's macOS job builds `tests/run/cppinterop` for the web with the archive
and runs it under Node. That job runs only on a tag or by hand, so on a Mac this is unproven
until it does.

## A web build is a folder to upload as it is (T-0674)

`dz build --target web` writes `build/web/index.html`, a page of `dz`'s own, beside the
program's `<name>.js` and `.wasm`; it was Emscripten's test page, `<name>.html`, with a logo
and a log box, and a host such as itch.io opens `index.html`. The page is the canvas alone,
centred and scaled to the window; a panic's last lines show over it when the program stops.
`dz run --target web` opens `/`. Checked in Firefox with breakout, the roguelike and a
panicking program.

## The roguelike in a browser (T-0506)

The ten-thousand-line game builds for the web with breakout's raylib recipe and plays there:
saves, the hall of fame and the eight games side by side included. Two things it found. A
browser keeps the function keys, so F5, the game's save, reloaded the page: the user chose
that the game use letters, the same on every system, rather than `dz` taking keys from the
browser. And a file written by a thread was not kept, since `web_saves.js` ran in the thread's
Web Worker: it now runs on the main thread. Measured on the web, regions added a fifth to
the frame loop's peak, filed as T-0673 (which found the time unchanged, not halved).

## C++ headers for the web, with the libclang a release bundles (T-0661)

Emscripten's libc++ is LLVM 24's, which LLVM 19's libclang cannot read. The user chose a newer
libclang over reading the headers with the host's C++ library. Checked: 23.1.5, the one a
release of `dz` already bundles on Linux and Windows, reads it, so CI's web job now loads that
one and a release's user installs nothing; DZ0702 names the version needed when an older one
is loaded. macOS, whose archive used Xcode's libclang, could not until T-0672.

## Threads on the web, for a program that starts one (T-0503, r284)

A program whose generated C calls the runtime's thread start or parallel run is built with
Emscripten's threads and a pool of Web Workers made before `main`; one that does not is built
as before and runs on any host (the user's call). A threaded page served without the isolation
headers stops before `main` and says what its host must send, which the user asked for: the
alternative was a failure deep in Emscripten's start-up naming neither. Firefox found what Node
did not: a detached thread's worker comes back only when `main` yields, so on the web a dropped
thread is now joined by the next thread start once it has ended.

## A page carries its files and keeps what it writes (T-0505, r283)

`preload` in `[build.target.web]` packs folders into the page at the paths the program uses;
everything the program writes is kept in IndexedDB and put back before the next `main`. The
keeping is `dz`'s own small JavaScript library, called from the runtime's file natives, not
Emscripten's IDBFS, whose mount over the working folder would hide the preloaded files, and
whose `syncfs` copies a whole mount. Tested under Node through a stand-in for IndexedDB kept
in a file, and once by hand in Firefox.

## Asyncify can be turned off (T-0500, r282)

`asyncify = false` in `[build.target.web]` links a web build without Asyncify, for a game that
hands the browser its frame itself; on by default, as the user decided on 2026-12-09. A small
debug program's WebAssembly is 870 KB with it and 691 KB without. `[build.target.<os>]` was
read only when the manifest also had a `[build]`, so a recipe that named a web compiler there
and nothing else had it ignored; the base table now defaults to empty.

## Every test program on the web, in CI (T-0502)

`run.rs`'s `every_program_runs_on_the_web` builds each `tests/run` program with `--target
web` and runs its `.js` under Node, against `expected.web.txt` where the program prints what
is the target's (`hazards_arith`'s pointer-sized edges, `optional_refs`' sizes) and the host's
`expected.txt` otherwise. `flags` had a mistake in the branch of a platform no flag names,
and the web was a platform it did not list; it lists `OS_WEB` now. What the web cannot run
yet is `HOST_ONLY`, with why: the two C++ programs (T-0661), the region stack (T-0479), and
the eight that start threads (T-0503). CI's `web` job installs Emscripten 7.0.5, cached, and
runs it with `-Werror`; four builds at a time took about 40 minutes here.

## A CMake recipe built for the web (T-0662)

A web build gave CMake the host's `cc`, so the library was built for the host and the link
failed. It now gives `emcc` and `em++` and Emscripten's toolchain file, as `emcmake` would,
so a library's `if(EMSCRIPTEN)` takes its web branch, and keeps the web's tree in
`build/cmake/web/`, beside the host's: a tree configured by one compiler cannot be
reconfigured by another, and switching target would otherwise rebuild the library each time.
`tests/run/cmake` runs under Node with the host's output.

## A pointer-sized literal fits the target (T-0660)

`IntTy::range` gave `usize` and `isize` 64 bits on every target, so on the web
`hazards_arith`'s `usize` of 18446744073709551615 was accepted and `emcc` warned the C
truncated it. The range now takes the target's pointer width, and the checker's five callers
pass `ws.target.pointer_bits()`: a literal past a 32-bit `usize` is DZ0502 on the web alone.
`dz_c`'s constant folding wrapped a `usize` at 64 bits too, so `const UNDER: usize = 3 - 5`
went into the C as 18446744073709551614; it folds at the target's width now. Ties' index keys
(T-0390) take 32 bits on every target, since an offset that keeps two keys apart there keeps
them apart on 64 too, and `dz_flow` stays unaware of the target. `hazards_arith` tests a
pointer-sized type's last values under `#if POINTER_64`, so it builds for both; on the web it
prints its three pointer-sized lines at 32 bits, which T-0502's runner has to allow.

## A thread the system refuses is a panic (T-0659)

`spawn` made a `Thread` of the runtime's 0, a thread that never started, and the program then
waited for it forever: on the web, where there are no threads yet, `roguelike_sim` spun for
ten minutes at its hall of fame. It panics now, saying why, under `#if OS_WEB` that a web
build has none. The `parallel for` pool already took 0 as "no worker" and runs every job on
the calling thread, so it works on the web, in order.

## Headers read for the target (T-0020)

A header was read by libclang for its own default target whatever the build was for, so a web
build would have read raylib's structs for 64 bits and compiled them for 32. A request now
carries `target`, what places a parse on another machine; for the web, `Target::clang_args`
asks `emcc --cflags` once a process (60 ms) and keeps the triple, the sysroot and the
`-Xclang -iwithsysroot…` folders, leaving code generation's options out. Without
Emscripten a header is read as the host's, as before: the triple alone finds no C library,
and `std`'s own `stdlib.h` stopped importing, which the whole suite caught. With that,
`cppinterop`'s fields stopped being read from the wrong offsets, and could not be read at all:
Emscripten 7's libc++ needs a newer libclang than this machine's 19 (T-0661). C headers read
fine. The host's half of T-0020, MSVC's headers against mingw's, is T-0663.

## A page built through Emscripten, and served (T-0501)

`dz build --target web` compiles the C with Emscripten's `emcc` and links it into
`build/web/<name>.html`, with its `.js` and `.wasm`; `dz run --target web` serves that
folder on `127.0.0.1` and opens it in the system's browser. Breakout, from the same source
as the desktop's, plays in Firefox: its `while !WindowShouldClose()` loop needs no change,
because the link has Asyncify (T-0500's default) and raylib's `PLATFORM_WEB` yields in
`WindowShouldClose`. Only its recipe changed, since a `target.<os>` table adds to the base
and never takes away: `rglfw.c`, `PLATFORM_DESKTOP`, OpenGL 3.3 and GLFW's headers moved into
the three desktop tables, and the web's has `PLATFORM_WEB`, OpenGL ES 2 and `link_libs =
["glfw3"]`, which `emcc` reads as its own GLFW 3. No manifest key was needed for link
flags.

`emcc` is found on the `PATH`, else in `$EMSDK`, never through `DZ_CC` or `[build] cc`: those
name the host's compiler, and CI sets `DZ_CC`. Without it, a build says how to install the
SDK before analysing anything. The compile takes clang's flags but
`-fstack-clash-protection`, which was chosen by the host's `cfg!` and now by the target; LTO
and the fast-linker choice are off for the web until measured, since `wasm-ld` spells them
its own way. The link adds `ALLOW_MEMORY_GROWTH`, a 1 MiB stack (Emscripten's is 64 KiB),
`ASYNCIFY`, `EXIT_RUNTIME` so Node exits with the program's code, and in a debug build
`STACK_OVERFLOW_CHECK=2`, since WebAssembly has no guard page; the runtime installs no fault
handler under `__EMSCRIPTEN__`. A recipe's libraries and the C++ wrappers get `-fexceptions`,
which Emscripten leaves off, so a C++ throw is the wrappers' panic, not an abort. The server
answers only from the page's folder, never cached, with the cross-origin isolation headers
T-0503's `SharedArrayBuffer` will need.

The rest of the runtime's POSIX half compiled under `emcc` unchanged and warning-clean, and
178 of the run corpus's 196 programs, built for the web and run by Node, print what they print
on the desktop at the first try. T-0502 lists the rest: threads, outputs that name the
desktop's pointer sizes or region stack, C++ headers, CMake, and one `usize` literal too big
for 32 bits that the checker still measures against 64 (T-0660).

## A build has a target (T-0499, r233, D-0157)

Every build was for the machine `dz` runs on: `#if`'s `OS_` flag was chosen with
`cfg!(target_os)`, and a manifest's `target.<os>` tables were matched against
`host_target()`. Now `dz_project::Target` is what a build is for, `Host` or `Web`, passed to
`load_for` and kept on the `Workspace`, so the manifest reads its `target.<os>` tables for
it and `cfg::resolve_flags` sets the flags from `ws.target`: one `OS_` flag and one
`POINTER_` flag, each exactly one on. The driver's `BuildOptions` carries `--target` from
`check`, `c`, `build`, `run` and the commands that analyse (`fix`, `placements`, `hir`);
without it, `load_for` reads the root manifest's `[build] target` first, in a pass of its
own (`manifest_target`), since that manifest's `target.<os>` tables depend on it. The editor
passes none, so it checks a web game for the web.

What the user settled, on the proposal in T-0499: `OS_WEB`, and the pointer width as
`POINTER_32` / `POINTER_64` (their idea, a set rather than one `IS_32BIT`, so that a 16-bit
target would never fall into a `#if !IS_32BIT` meant as 64); no capability flags, since every
target there is has threads, files and a heap. The proposal put the target on the command
line only; the user moved it into the manifest too, so that F5 in VS Code runs a web game
for the web, with `--target` overriding it as `--release` does `[build] optimize`.

`sizeof(usize)` needed nothing: `dz_c` emits it as C's `sizeof`, which the C compiler folds
for the target. What still assumes 64 bits is the checker's range of a `usize` literal
(`dz_hir/src/ty.rs`), left for the first 32-bit build (T-0501).

A web build's C goes to `build/c/web/`, the same shape again, as `dz test`'s goes to
`build/c/test/`, so it never overwrites the host's objects. `dz build`, `dz run` and `dz
fetch` refuse `--target web` until T-0501 builds through Emscripten: their libraries and
program would be compiled by the host's compiler, for the host. `dz check --target web` and
`dz c --target web` work.

`crates/dz_driver/tests/target.rs` pins it: a fixture with a type error in each target's
branch, so the error a build reports says which branch its flags chose, and a
`[cpp.target.web]` table read only for the web.
- **The web job was red twice over** (T-0699, T-0700). The roguelike's inspector read an
  `isize` and a `usize` as eight bytes, which on wasm32 is the field and the next; and the
  test that builds every web example found none on a fresh machine, raylib's recipe being in
  its binding's git checkout since T-0691, so it fetches them first.
- **A web debug build links in a third of the time** (T-0710). Its link passed `-g`, and
  Asyncify, rewriting every function, rewrote the DWARF with it: 2.9 s of a 3D game's link
  over raylib, where an edit's whole rebuild was 3 s. The page keeps its functions' names
  (`-g2`) and drops the DWARF, which a browser's debugger does not read without an extension:
  the link is 1.0 s, the rebuild 0.9 s, and the debug `.wasm` 1.7 MB in place of 4.4.
  `-gseparate-dwarf`, which keeps it beside the page, linked in 1.5 s.
- **A web build on Windows found no C library** (T-0734). `emcc --cflags` quotes every
  argument with a backslash in it on Windows, `'--sysroot=C:\…\sysroot'`, and the split that
  reads it kept the quotes, so the sysroot and the include folders were dropped and `std`'s
  `stdlib.h` did not import: no web build had worked on Windows, which CI never builds for.
  It is read as a shell reads it now, quotes taken off and a backslash escaping nothing.
  Found installing Emscripten 7.0.5 on the user's machine; a program of one `println!` then
  built, and printed in a browser.

### 2026-12-23: the web job hung for six hours (T-0930)

`exit_on_a_thread`'s `main` never yields, and on the web a thread's `exit` waits for that. It is not
run there now, and `exit_on_a_thread_yielding` is. `web_run` gives each program two minutes and
names the one that does not end.
