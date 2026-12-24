---
id: D-0237
title: A C union with a tag
status: decided
---

**The owner decided it, 2026-12-24**, on [GAME-37](../audit-game-2026-12-24.md#game-37).

**A recipe names a C union's tag, and it is imported as a Dazzle union**, read with `switch` and no `unsafe`. The recipe says which value of the tag means which member. A value the recipe does not name has a case of its own, since C may add one.

**As built** (T-1132, spec §15.1 and §15.2). The recipe's key is `tags`, and the case for a value it does not name is `other(t)`, `t` the tag. The type stays C's, and a `switch` reads the member where it is, so there is no conversion, no copy and nothing to hand back: the decision's "imported as a Dazzle union" is how it is read, not what it is made of. Two things follow from the `switch` needing no `unsafe`: the tag and its members are written in `unsafe`, and a reference to a member ends when the whole is written.

**Left open**, each refused or asked for `unsafe` today, so allowing it later breaks nothing:

- A `switch` on a value with no name, `switch next_event() { … }`: it is given a `let` first.
- `case key(&mut k)` outside `unsafe` where the tag is in the member's own bytes, as in SDL's `key.type`. It would need the tag's field alone to be read-only through `k`.
- A constructor by member, so that a program that makes an event sets its tag and its member at once with no `unsafe`.
- Whether a type whose recipe names a tag may be read outside a `switch`, `if let` say.
- A table header for each type, `[cpp.libs.sdl3.tags."SDL_Event.type"]`, where the one inline table grows long: `dazzle.toml`'s reader takes no quoted name in a header.
