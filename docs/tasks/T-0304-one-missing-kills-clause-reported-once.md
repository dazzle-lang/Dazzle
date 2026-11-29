---
id: T-0304
title: One missing kills clause is reported once per tie it leaves out, each with the same help
milestone: M20
status: done
done: 2026-11-29
kind: feature
area: checker
---

Found 2026-11-29, writing a first program in a review of the project.

**What it is.** A function with no `kills` clause whose body kills three ties gets three
`DZ0415` errors. Each carries the same help, the whole clause the body needs, and the same
fix, and two of them are at the same span:

```dz
fn fill(m: &mut HashMap<String, i32>, xs: &mut List<i32>) {
    m.insert(String("a"), 1)      // DZ0415 for `m@items`, and DZ0415 again for `m[*]`
    xs.push(1)                    // DZ0415 for `xs@items`
}
```

```text
= help: … the body needs `kills m@items, m[*], xs@items` (spec §6.7)      (three times)
```

One mistake was made, a clause left out, and one edit mends it.

**Why it matters.** A missing clause is the most common error in new code, since a body is
written before its clause. A struct with a list and a map gives three errors for its first
method, which reads as three problems. Two diagnostics at one span is what invariant 6 rules
out for the parser. `dz check --format=json` gives an agent the same fix three times.

**Why it is this way.** §6.7 says a kill the clause leaves out "is an error where it
happens", which is the useful place for the label: it shows which line kills. So each
missing place makes a diagnostic of its own.

**What it would take.** Compiler work only: the spec's sentence holds if one diagnostic
carries a label at each place a kill happens. One `DZ0415` for a function, its primary label
at the first kill, a secondary label at each other one (two ties killed by one call share a
label, `kills m@items, m[*]`), the help and the fix once. `dz fix` and the editor's
quick-fix read the code, not the count, but the LSP's clause hint filters on it and should
be checked. The `// expect:` lines of the `tests/flow` and `tests/errors` files that name
`DZ0415` more than once for one function change with it.

## Where the code is

| Piece | Location |
|---|---|
| One diagnostic per missing place | the `Mismatch::Missing` arm of the loop over `a.mismatches` in `crates/dz_flow/src/ties/report.rs` (~483) |
| The shared help | `help` built just above it, from `a.actual` |
| The editor's reader | the `KILL_NOT_DECLARED` filter in `crates/dz_lsp/src/ide.rs` (~2201) |

**Done 2026-11-29.** The kills a clause leaves out are one `DZ0415` for the function, where they share a help: the message names every tie, the primary label is at the first place one happens and a secondary label at each other, ties killed at one place sharing its label, and the help and the fix are given once. Kills with a help of their own, a view taken by value or a type's part, stay apart. `dz check --format=json` gives one diagnostic with one fix.
