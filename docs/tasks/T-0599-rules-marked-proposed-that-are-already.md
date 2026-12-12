---
id: T-0599
title: Rules marked [PROPOSED] that are already built
milestone: none
status: open
kind: design
area: language
---

These rules were marked `[PROPOSED]` in the spec but are built and in use. Each needs the
user's call: decide it (a decision file, cited as `(D-NNNN)`), or change it.

The spec's markers were taken out on 2026-12-12 (the user's call, after a Reddit review of the
0.4 docs read them as TODO notes): it now states each of these as the rule, so this task is
the only record that they are unsettled. The parent of the commit that removed the markers
has each one in place.

- §5.2: method receivers are auto-referenced, and a free call `resize(buf, 8)` is refused.
- §5.4: tuples, nested destructuring, `if let` patterns and packs.
- §9.4: no implicit `it` (`it` is an unknown name).
- §3.3: `f(a<b, c>(d))` is read as a generic call.
- §8.5: generic parameters are inputs, associated types are outputs; all of std uses it.
- §12.7: `#expr_text`, typed `&str`, emitted by the C backend.
- §2.2: `dz fmt` removes semicolons.
- §22.10: `Mutex<T>`; D-0114 is still `status: open`.
- §22.11: `spawn`; D-0117 is still `status: open`.

Also: §9.8's allocation failure is half built (`alloc` panics, `try_alloc` is not in std), and
§11.1's "a bitwise operator mixed with a comparison needs parentheses" is not built
(`a & b == 2` is `(a & b) == 2`).

Marked `[PROPOSED]` too, and not checked against the compiler when this list was made:

- §2.4: identifiers compare by exact code points; the formatter warns on one not in NFC form.
- §2.5 and §12.9: no interpolation in string literals; `println!` takes a format string.
- §8.3: a condition made only of compile-time queries is folded during monomorphization.
- §15.3: `@(...)` after an imported C++ name picks one overload's signature.
- §17.6: hot reload as described (stable vtable ids, `#[persist]`, swaps at the top of the
  frame loop); not built (M13).

Found on 2026-12-12, while the website's tour was rewritten and the specification revised (r258), by running the spec's and the tour's samples with `dz`. Not fixed then: the user asked for it to be written down and looked at later.
