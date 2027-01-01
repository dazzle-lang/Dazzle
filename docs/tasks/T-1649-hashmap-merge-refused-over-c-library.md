---
id: T-1649
title: HashMap's merge is refused over a C library whose globals C writes
milestone: none
status: done
kind: bug
area: ties
filed: 2027-01-01
---

Found by the suite, before T-0443 was pushed. A program that imports a C library with a struct or a union among its globals, and has any
code that runs the library when a value is dropped, was refused, with an error in `std`:

    error[DZ0420]: this call runs C that may write `self`, and `self` points into it
       ┌─ <std>/collections/merge_collections.dz:70:17

C may write any of its globals when it runs (T-1146), so a parameter that may be one of them may not be read through after. What may be one was
worked out from types, and a type that mentions a `T` was taken to be anything: so `HashMap<K, V>` might have been the library's `Val`. A
struct of Dazzle's is in no global of C's, whatever its `T` is, and is not asked about now. A `T` alone may still be the library's struct.

Held by `tests/c_soundness/c/maps_merged.dz`, and by every other program there.

What such a struct points at may still be in a global, by a reference, a slice or a list of them, and is asked about by its own type:
`what_a_struct_points_at.dz` there has each, refused as before this. Two are accepted: a value in the struct itself, and what `unsafe` vouches for.

| What | Where |
|---|---|
| what C may write | `crates/dz_flow/src/ties/body/handles.rs`: `ended_by_c` |
