---
id: T-1382
title: A loop over the pieces of a list's view struct is refused as not followed
milestone: M22
status: done
kind: bug
area: flow
filed: 2026-12-26
---

Found 2026-12-26 by a newcomer's audit: sixteen programs written from the documents alone. `DZ0436`, "loop provenance did not converge". A tokeniser's or a text layout's first loop. The same over a `List<&str>`, a `List<String>` or one text is accepted.

```dz
view struct Run {
    pub text: &str
}

fn words_of(runs: &List<Run>) -> usize {
    let mut words = List<&str>()
    for &run in runs {
        for w in run.text.split(" ") {
            words.push(w)
        }
    }
    return words.len()
}

fn main() {
    let mut runs = List<Run>()
    runs.push(Run{ text: "a b" })
    println!("{}", words_of(&runs))
}
```

Done 2026-12-27: the first check still cannot follow it, and there the second decides (T-1434). Test: `tests/flow/pieces_of_a_list_of_views.dz`.
