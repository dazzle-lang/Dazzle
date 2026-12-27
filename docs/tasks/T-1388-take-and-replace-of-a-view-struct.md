---
id: T-1388
title: `take` and `replace` refuse a view struct
milestone: M22
status: open
kind: feature
area: std
filed: 2026-12-26
---

Found 2026-12-26 by a newcomer's audit: sixteen programs written from the documents alone. `replace(&mut self.now, next)`, `now` a view struct, is `DZ0517`: their `T` is not a `view` parameter. It is how a lexer moves on by a token and hands back the last. D-0141 gave them to values that own what
they hold and does not speak of views. `pub fn replace<view T>` needs a result tied to what the old value viewed, and `v`'s views sent to `x`.

```dz
view struct Tok {
    pub text: &str
}

fn main() {
    let mut t = Tok{ text: "a" }
    let u = replace(&mut t, Tok{ text: "b" })
    println!("{} {}", t.text, u.text)
}
```

They are in `crates/dz_project/src/std/core/take.dz` and `replace.dz`.
