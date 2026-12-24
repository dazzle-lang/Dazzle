---
id: T-1184
title: A packed C member's address is taken where nothing writes `&`
milestone: M22
status: done
kind: bug
area: interop
filed: 2026-12-24
---

Found by the audit of 2026-12-24 (CT-04). `&p.b` of a packed struct's member was refused (`DZ0706`), and a `for` over an array
in one, `.ptr`, `if let &x`, and a method's `self` took its address all the same. So did the C written for a plain read of an
element, `*(arr3_u32*)&p.xs`, and for `p.b += 1` where `p` is found by a call or is `self`: a pointer to a `u32` where none may
be is undefined in C, and traps on some chips. MSVC warned of each (C4366).

## Where the code is

| What | Where |
|---|---|
| whether a place has an address, one answer for both below | `crates/dz_check/src/storage.rs`, `without_address` |
| what takes one with no `&` written, found in the finished body | `crates/dz_check/src/check/places.rs`, `refuse_addresses` |
| what writes `&`, or calls a method, told where it is checked | `places.rs`, `bitfield_name`, `refuse_unaddressable_receiver` |
| the C for a read or a write of one | `crates/dz_c/src/lower/places.rs`, `without_address`, `settle`, `bare`; `assign.rs` |
| a value in C whose address is not to be taken | `crates/dz_c/src/ir.rs`, `Expr::Read` |

**Done** (2026-12-24). The rule, in §15.2: **what only reads the value is given a copy** (a `let`, an operator on numbers,
printing), and **what needs the place is refused**, however it is spelled. The checker goes over the finished body, a closure's
too, for every node that takes an address, so a spelling nobody thought of is found by what it does. The C output writes the
member itself, `p.xs[i]`, whose alignment a C compiler knows, and never a pointer to it.

**A choice.** A method with `&self` is refused too, `p.d.abs()`, as it already was of a C++ class's member (T-0399). It could be
given a copy, since it only reads; then `p.n == q.n` of a type with its own `eq` would work as well. The stricter one was built,
and the other can be allowed later with no program changing.

`for x in p.xs`, which copies each element, is read where it is, by index; `for &x` and a `parallel for` are refused.

Tests: `tests/run/c_members`, `packed_members`; `tests/run/c_members.rs`, `nothing_takes_the_address_of_a_packed_member`.
