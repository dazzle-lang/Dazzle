---
id: T-0734
title: "A web build on Windows finds no C library: emcc --cflags quotes its arguments, and dz drops them"
milestone: M18
status: done
kind: bug
area: build
---

Found 2026-12-16, installing Emscripten 7.0.5 on Windows for the user (`C:\Users\marco\emsdk`,
activated with `--permanent`) and building a program of one `println!` with `dz build
--target web`: `DZ0702`, "the standard library cannot import `stdlib.h`". The same program
builds natively, and `emcc` itself runs.

`Target::clang_args` asks `emcc --cflags` for what places a header on the web (T-0020), and
`target_args` keeps the triple, `--sysroot=…` and the `-Xclang -i…` folders. On Windows,
`emcc` prints every argument with a backslash in it quoted for a shell:

```
-target wasm32-unknown-emscripten … '--sysroot=C:\Users\marco\emsdk\upstream\emscripten\cache\sysroot' -Xclang '-iwithsysroot/include\fakesdl' -Xclang '-iwithsysroot/include\compat'
```

`target_args` split it at whitespace and kept the quotes, so `'--sysroot=` did not start
with `--sysroot=` and `'-iwithsysroot…` not with `-i`: only the triple reached libclang,
which then finds no C library at all, as the comment on `clang_args` says it would. CI builds
for the web on Linux alone, where `emcc` quotes nothing, so no web build on Windows had ever
worked. A path with a space in it, a user named "Ana Lima", would have broken the split
even unquoted.

The fix reads the output as a shell does, `shell_words`: quoted spans are one word without
their quotes, and a backslash escapes nothing, as on Windows it is a path's. Done
2026-12-16: a test pins Windows' output, with a space in the path; the program of one
`println!` builds with `--target web` and prints `hello from the web` in a browser.

## Where the code is

| What | Where |
|---|---|
| What a web build gives libclang | `crates/dz_project/src/lib.rs`, `Target::clang_args`, `target_args`, `shell_words` |
| Their tests | the same file, `mod target_args_tests` |
| Where `emcc` is found | `crates/dz_project/src/lib.rs`, `find_emcc` (`PATH`, then `EMSDK`) |
| CI's web build, Linux only | `.github/workflows/ci.yml`, the job with `EMSDK_VERSION` |
