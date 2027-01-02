---
id: T-1655
title: On Windows a pipe gets what eprintln! writes only when the program ends
milestone: none
status: done
kind: bug
area: std
filed: 2027-01-02
---

Found while building T-1636, whose `dz test` reads what a running test says. `io::flush`'s comment says that what `eprintln!` writes is never held, and on Linux and macOS it is not. On Windows,
into a pipe or a file, this said both lines after the loop, seconds late, and a program that was stopped said neither:

```dz
on start() {
    eprintln!("one")
    let mut n: u64 = 0
    while n < 6000000000 { n += 1 }
    eprintln!("two")
}
```

So an editor or a build server that shows a program's errors showed them late, or never. Windows' C keeps what goes to standard error there as it does standard output's. The run time now sends
it out at each write, which `eprintln!` makes once for a line. A console was always written at once.

| What | Where |
|---|---|
| the write | `dz_write_stream` in `crates/dz_c/src/runtime/natives.c` |
| the test | `io_flush_sends_out_what_was_printed` in `crates/dz/tests/run/command.rs` |
