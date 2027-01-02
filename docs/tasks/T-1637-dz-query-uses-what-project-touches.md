---
id: T-1637
title: dz query uses: what a project touches, and where
milestone: none
status: done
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

**Done, 2027-01-02.** Settled as it was built: whether a function that reaches a file through another of the project's functions is listed, or only the one that calls `std`. The one that calls `std` or the library, since the list is of places, with
`dz query references` for who calls that. Also:

- The environment (`Process::env`, `Process::args`) and the input (`io::read_line`) are kinds too. `std` has no network, so there is none.
- What is printed or logged is not listed.
- A library is one line in `dz query uses`, with how many places name something of it, and what its code and that of what it is built
  on touches.
- `dz query uses snd` lists what is used of a C header, as of a library.

| What | Where |
|---|---|
| the command, and the other queries | `crates/dz/src/query.rs` |
| what touches what: the natives sorted, and the libraries' names | `crates/dz_lsp/src/ide/uses.rs` |
| what reaches the system in `std` | the `extern fn`s of `crates/dz_project/src/std/{io,sync,time,random}` |
