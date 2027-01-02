---
id: T-1658
title: Cranelift refuses a #[thread_local] of more than 8 KiB, so the whole build goes through C
milestone: none
status: done
kind: bug
area: clif
filed: 2027-01-02
---

Found by the network package, whose thread keeps a buffer for the packet that comes:

```dz
struct Packet {
    pub bytes: [65536]u8
}

#[thread_local]
static PACKET: Packet = Packet{}
```

`note: built through C, as Cranelift cannot build this program yet`, for the whole of every program that uses the library: its debug builds and its reloads were C's.

**Why:** `rt.c` is compiled once for every program, and holds the thread's statics in 8 KiB of the thread's own storage. **Now** a program with more has them on the heap, which a thread takes from it the first time it uses one, and gives back
once its statics are dropped (`dz_thread_room`, `threads.c`). One with less is as it was. What the program does not say a static starts as is zeros, which are not written into the program any more.

20,000 threads one after another, with 256 KiB each: 4 MiB at the most, on Windows. Not run on Linux nor macOS, whose `dz_thread_statics_end` changed with it.

| What | Where |
|---|---|
| a thread's statics, and their room | `crates/dz_clif/src/rt.c`, `dz_clif_thread`; `dz_thread_room`, `crates/dz_c/src/runtime/threads.c` |
| where each one is among them | `thread_place`, `thread_statics`, `crates/dz_clif/src/emit.rs` |
| the test | `tests/run/thread_statics_large` |
