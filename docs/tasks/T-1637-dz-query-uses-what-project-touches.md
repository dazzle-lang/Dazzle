---
id: T-1637
title: dz query uses: what a project touches, and where
milestone: none
status: open
kind: feature
area: cli
filed: 2027-01-01
---

**The owner approved it, 2027-01-01**: "a command similar to the find that we have that just helps finding where stuff is used, like where is the library being used, where is it accessing something".

- **`dz query uses`** says what the project touches outside itself: files, the network, other programs, threads, the time and randomness, and each library it depends on. By kind, each with the function and the line that reaches it.
- **`dz query uses <library>`** lists what is used of one dependency, and where: `dz query uses rl` in a game that draws with raylib.
- **C code is "unknown", never "nothing".** A function that calls into C, by an `extern fn` or an imported header, may do anything, and the command says so of it, with the name of what it calls.
- `--format=json` as the other queries have it.

It is an answer about the program as it is, and not a part of the language: no function says in its signature what it touches.

To settle as it is built, and to say in the answer to the owner: whether a function that reaches a file through another of the project's functions is listed, or only the one that calls `std`. Recommended: the one that calls `std` or the library, since the list is of places, with
`dz query references` for who calls that.

| What | Where |
|---|---|
| the other queries | `crates/dz/src/query.rs` |
| what reaches the system in `std` | the `extern fn`s of `crates/dz_project/src/std/{io,sync,time,random}` |
