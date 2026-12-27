---
id: D-0273
title: Which tie of a result is of which argument
status: decided
---

**Not said, so each may be of any of them, for 0.6** (the user's call, 2026-12-27). `-> Merge in (self.a, self.b)` returns a view
struct with two references and does not say which is of which. The check took them for two places, as a method of `Merge` is
told its fields are, and a body that filled both from `self.a` made a method that grows one read freed memory through the other
(T-1407). Now each tie of the result may be of each place the `in` names, so a call that ends one while another may be of it is
`DZ0420` (§6.7), a correct program that says no more than that included. The struct is then made where it is used, by its constructor,
whose `into` says what fills each tie.

**After 0.6:** a clause that says it, as a constructor does: `in (self.a into @into, self.b into @from)`, which the body is then held to.

Rejected: leaving it accepted, which lets safe code read freed memory.
