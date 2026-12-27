---
id: T-1379
title: A view struct kept in a view struct cannot be copied to a local
milestone: M22
status: done
kind: bug
area: flow
filed: 2026-12-26
---

Found 2026-12-26 by a newcomer's audit: sixteen programs written from the documents alone. `DZ0436`, "aggregate view bindings are not modeled yet", at `let t = m_now`. Every parser that keeps its current token does this. The way round is to read the fields one at a time, or `&m_now`.

```dz
view struct Token {
    pub text: &str
    pub at: usize
}

view struct Parser {
    m_now: Token
    tie @src = m_now

    pub Parser(src: &str into @src) {
        m_now = Token{ text: src, at: 0 }
    }

    pub fn current(&self) -> usize {
        let t = m_now
        return t.at
    }
}

fn main() {
    let p = Parser("abc")
    println!("{}", p.current())
}
```

Done 2026-12-27: the first check still cannot follow it, and there the second decides (T-1434). Test: `tests/flow/view_struct_copied_out_of_a_field.dz`.
