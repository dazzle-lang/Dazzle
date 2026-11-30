---
id: D-0016
title: Implicit `&T` → `^T` widening, and what a raw pointer may do
status: decided
revised: r113 (D-0094), r101 (D-0093), r74 (D-0084)
revises: D-0017
---

**Revised since, by r113 (D-0094), r101 (D-0093), r74 (D-0084):** beyond the note below, a pointer with no tie becomes a reference only in `unsafe` (`DZ0418`), and the placement primitives are `construct`, `destroy`, `move_out`, `memcpy` and `memmove`, with no `free` (§5.2, §14.3). The rest is the decision as it was made; the spec is what the language is now.

**Forming a pointer is safe; using one is `unsafe`.** `&mut T` → `^T` stays implicit; `&T` → `^T` is forbidden, since a `^T` may be written through and a `&T` promises it will not be. Reading or writing through a `^T` (`p^`, `.`, `[i]`), a pointer cast, `construct`/`destroy`/`memcpy`/`free`, and calling an `unsafe fn` are allowed only inside `unsafe { }` or an `unsafe fn`. The `or` conversion stays safe and yields a `&mut T`. `unsafe` is a marker, not a proof: it promises that raw-memory operations are findable, not that safe code is free of undefined behaviour. Array and slice indexing is therefore safe and bounds-checked in every build, with `xs.ptr` as the unchecked spelling (§5.2, §5.3). An explicit `as ^T` was rejected because it makes forming the pointer loud and leaves using it silent — the opposite of where the danger is. **Its first half is revised by 18.37**: a pointer now says whether it may be written through, so `&T` → `^T` is allowed — a `^T` is only read — and it is `&T` → `^mut T` that is refused

**Revised by D-0094 (r113)**: safe code now has no undefined behaviour on one thread (§1.1). `unsafe` is still a marker rather than a proof, but what it marks is the only place, with `std`'s trusted bodies and the C and C++ a program calls, where the promise can break.
