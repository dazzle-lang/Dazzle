# M18: the web

The 0.5 plan's headline (set by the user on 2026-12-09): `dz build --target web`, breakout
and then the roguelike in a browser, through Emscripten. Newest first.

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
