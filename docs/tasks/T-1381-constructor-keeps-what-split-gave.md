---
id: T-1381
title: A view struct's constructor cannot keep a piece of the text it was given
milestone: M22
status: done
kind: bug
area: flow
filed: 2026-12-26
---

Found 2026-12-26 by a newcomer's audit: sixteen programs written from the documents alone. Two refusals whose help cannot be followed:

- `Last`: `DZ0414` says that `text`, a `&str`, owns what is kept, and to take `word: &str into @text`, which is what is written. The same body in a function `-> Last in text` that ends in a literal is accepted.
- `Words`: `DZ0421` says to write `sends text to self`, which the parser refuses on a constructor (`DZ0202`), and `into @text` says it already.

```dz
view struct Last {
    m_word: &str
    tie @text = m_word

    pub Last(text: &str into @text) {
        let mut w = ""
        for l in text.split(" ") {
            w = l
        }
        m_word = w
    }

    pub fn word(&self) -> &str in self@text {
        return m_word
    }
}

// And DZ0421 here tells the constructor to write `sends text to self`, which the parser refuses (DZ0202).
view struct Words {
    m_words: List<&str>
    tie @text = m_words[*]

    pub Words(text: &str into @text) {
        for w in text.split(" ") {
            m_words.push(w)
        }
    }

    pub fn len(&self) -> usize {
        return m_words.len()
    }
}

fn main() {
    println!("{} {}", Last("a b c").word(), Words("a b c").len())
}
```

**Done with T-1452**: the check over simple instructions decides, and accepts it. Held by `tests/run/right_references`.
