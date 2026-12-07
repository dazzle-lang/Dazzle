---
id: T-0393
title: A stack overflow is a silent SIGSEGV, and a huge local array has no guard
milestone: M12
status: done
kind: bug
area: codegen
---

**Done 2026-12-07 (r218).** A stack overflow prints `panic: stack overflow` and aborts, on
the main thread and on every thread the runtime starts (`spawn`, the pool). On POSIX,
`dz_process_start` installs a `SIGSEGV`/`SIGBUS` handler on an alternate stack, which each
runtime thread sets up for itself in `dz_thread_main`. The handler calls a fault an overflow
when the stack pointer at the fault is at or past the thread's stack end. That end is the
address of a local at the thread's start less its size: `RLIMIT_STACK` for the main thread,
the default for a runtime thread. Where the pointer is not read from the context (it is on
x86-64 and AArch64 Linux and macOS), it uses a fault address within 1 MB of that end. Any
other fault goes to the default handler and ends the program as before. On Windows,
`SetUnhandledExceptionFilter` catches `EXCEPTION_STACK_OVERFLOW`, with a 32 KB
`SetThreadStackGuarantee` so there is room to write the message. Nothing is installed under
ASan or TSan, which report it better. The C build passes `-fstack-clash-protection` on Linux
and FreeBSD: Apple's clang ignores it with a warning, MSVC probes by default, and TCC has none.
`a_stack_overflow_is_a_panic` in `crates/dz/tests/run.rs` runs three cases: a recursion, a
128 MB local (debug only, since release keeps its one used element in a register) and a
recursion on a spawned thread. Moving a large local array off the stack is still left for
later.

**Decided (the user, 2026-12-05):** the recommendation: a stack overflow is a panic that says so (a `SIGSEGV` handler on an alternate stack; `SetUnhandledExceptionFilter` on Windows), and the build uses `-fstack-clash-protection` where the compiler has it. Spec §1.1 says a stack overflow is a panic, with a §21 row. Moving a large local array off the stack is left for later, as a placement question. **Needs no more input.** Found 2026-12-05 by the undefined-behaviour probes (T-0369 for interop, and the language probe beside it), run under ASan and UBSan with the checking build (T-0370).

**What is wrong.**

```dz
fn main() { let mut big: [16777216]u64
    big[16777215] = 5
    println!("{}", big[16777215]) }   // exit 139, nothing printed; ASan: stack-overflow
```

Unbounded recursion is the same. With frames this large and no stack-clash protection, the
first write can step over the guard page into other memory.

**The fix.** *No input needed*: build with `-fstack-clash-protection` where the compiler
has it (clang, GCC; MSVC probes the stack by default), and give the runtime a `SIGSEGV`
handler on an alternate stack that says "stack overflow" and aborts, as a panic does
(`SetUnhandledExceptionFilter` on Windows). *Needs the user*: whether a stack overflow is
a panic in the spec (§1.1 says nothing), and whether placement should move a local array
over some size off the stack.

## Where the code is

| What | Where |
|---|---|
| The handler, the alternate stacks, Windows' filter | `crates/dz_c/src/runtime.rs`, `dz_catch_overflow`, `dz_on_fault`, `dz_guard_stack`; called from `dz_process_start` and `dz_thread_main` |
| `-fstack-clash-protection` | `crates/dz/src/cbuild.rs`, beside `-fno-finite-loops` |
| The test | `crates/dz/tests/run.rs`, `a_stack_overflow_is_a_panic` |

**Done when** both probes print a stack overflow message and abort under every compiler.
