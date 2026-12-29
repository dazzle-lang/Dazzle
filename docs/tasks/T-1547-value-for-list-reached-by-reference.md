---
id: T-1547
title: A value for a list reached by a reference or an index is built in its home
milestone: M22
status: done
kind: feature
area: flow
filed: 2026-12-29
---

A text pushed into a list that a function was lent is built where the list lives, in the region it is in, but only where the list was named from a parameter by its fields: `m_log.push(format!(…))`. Reached any other way it went to
the heap: `for &mut u in m_units { u.pack.push(…) }`, `let hero = self.hero_mut()` then `hero.pack.push(…)`, `if let &mut u = m_units.last_mut()`, and `m_units[i].pack.push(…)`. In a game that is most of them.

**Built.** The home is read from the list as the text is made, so what matters is that it is the same list as the one the push then finds, which a reference always is: it cannot be given another place. An index is read
twice, so only a number or a local that making the text cannot change. The proposer asks that the reference was made from a parameter; the check follows everything it may refer to, and refuses where that may be this function's own.

**Left on the heap.** `self.hero_mut().pack.push(…)`, where the call would run twice; a list that may be the function's own or the caller's; one in this function, reached by a reference (it could go in that list's region, which the check would have
to know); and a value assigned, `u.name = String("…")`, which is T-0398's first reason.

It takes T-1546, without which a list refilled each frame would have grown its region for ever. The bench suite is in that task's table: nothing slower and no more memory; none of its programs pushes text this way in its hot part.

## Where the code is

| What | Where |
|---|---|
| Which receivers have a home | `crates/dz_flow/src/placement/homes.rs`: `home_receiver`, `lent_from_input`, `stays` |
| An element, and its index | `element_of`, `crates/dz_flow/src/ties.rs` |
| What the check accepts | `crates/dz_flow/src/ties/body/regions.rs`: `home_sent_roots`, `views_the_callers` |
| The tests | `tests/run/lent_homes_by_reference`; `a_value_for_a_list_reached_through_a_reference_is_built_in_its_home`, `crates/dz_flow/tests/placement/stored.rs` |
