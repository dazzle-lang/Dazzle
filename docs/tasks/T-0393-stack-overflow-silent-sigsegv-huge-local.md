---
id: T-0393
title: A stack overflow is a silent SIGSEGV, and a huge local array has no guard
milestone: M12
status: open
kind: bug
area: codegen
---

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
| The runtime | `crates/dz_c/src/runtime.rs` |
| C flags | `crates/dz/src/toolchain.rs` |

**Done when** both probes print a stack overflow message and abort under every compiler.
