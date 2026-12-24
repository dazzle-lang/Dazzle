---
id: T-0019
title: A whole C array member cannot be copied or passed as a slice
milestone: M7b
status: done
kind: deferral
area: checker
where: `dz_check/src/check/access.rs`, C array member access (`codes::C_ARRAY_BY_VALUE`)
---

**What works and what does not.** An imported C struct with an array member — `float
values[16]`, `char name[32]` — imports fine, and everything you do *through* the array
works: indexing, `for`, `.len` and `.ptr` are all available.

```dz
for v in mat.values { … }               // fine
let x = mat.values[3]                    // fine
let n = mat.values.len                   // fine
```

What is refused (`DZ0707`, "`values` is a C array member, so it is not a value here") is
treating the array **as a whole value**, including borrowing it as a slice:

```dz
let copy = mat.values                    // DZ0707: a `[16]f32` in C cannot be copied
total(&mat.values)                       // DZ0707 too, where `total(xs: &[]f32)`
```

(Checked 2026-12-05 with a header of `typedef struct Mat { float values[16]; } Mat;`.)

**Why.** A C array member is neither of the two things Dazzle has. A Dazzle `[N]T` is, in
the C output, a struct wrapping the array (`struct arr16_f32 { float v[16]; }`), so it can be
copied and assigned as a whole; and a slice is a `{ptr, len}` pair. The member is a bare C
array inside the header's struct, which C itself will not copy or assign, and whose name
decays to a pointer.

**Why it matters.** Chiefly for the two shapes that come up constantly in C APIs: a fixed
matrix or vector member you want to hand to a function taking a slice, and a fixed character
buffer you want to read as text. The second has a workaround already — build a `str` from
`.ptr` and a length — and the first does not, so a `&[]f32` parameter cannot be fed from a C
struct's array at all.

**What it would take.** Two independent pieces, and they are both small:

1. **The slice.** `&mat.values` (and `&mut`) builds a slice at the use site, from the
   member's address and its known length. The length is in the imported type, so nothing
   has to be discovered. This is the one worth doing — a few lines in the checker, where
   DZ0707 is given, and in `crates/dz_c/src/lower.rs` — and it is what unblocks real code.
2. **The copy.** `let copy = mat.values` makes a Dazzle `[16]f32`, one `memcpy` from the
   member into the wrapping struct, with Dazzle copy semantics from then on. Lower value
   than the slice, and in the C output no harder.

`DZ0707`'s help should then say which is allowed, so the error teaches the workaround.
Compiler work only, for `docs/log/`, unless the copy is wanted, which makes a valid program
of one refused today and is a §21 row.

**Done** (2026-12-24) by T-1125: both pieces, since the backend already reads the member through a
pointer to Dazzle's `[16]f32` (T-0968), so it is a place like any other. Refused still in a packed
struct, and where the elements own something.
