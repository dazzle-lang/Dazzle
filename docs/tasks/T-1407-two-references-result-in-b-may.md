---
id: T-1407
title: Two references of a result in (a, b) may be to one place, and a method is told that they are not
milestone: M22
status: done
kind: bug
area: ties
filed: 2026-12-27
---

Found 2026-12-27 by the new reference checker (T-1394), which refuses it; today's accepts it. `-> Merge in (self.a, self.b)` does not say which of the two `&mut` is of which list, so both may be of one, as here, and a method that grows `into` ends what `from` views. The caller
knows only the clause, and the method takes its fields as two places, so neither notices: heap-use-after-free under AddressSanitizer. The new checker refuses the call of `both`
(`DZ0420`), and with it a good program that says as little: `Editor::begin` in `tests/run/view_struct_ties`.

**For the user to decide**, with T-1406: a clause for each tie of a result would say it, `in (self.a into @into, self.b into @from)` or as a constructor does.

```dz
view struct Merge {
    pub into: &mut List<i32>
    pub from: &mut List<i32>

    pub fn both(&mut self) kills self.into@items {
        let r = &from[0]
        into.reserve(1000)
        println!("{}", r)
    }
}
struct Ed {
    pub a: List<i32>
    pub b: List<i32>
    pub fn begin(&mut self) -> Merge in (self.a, self.b) {
        return Merge{ into: &mut a, from: &mut a }
    }
    pub fn fill(&mut self) kills self {
        a.push(1)
    }
}
fn main() {
    let mut a = Ed{}
    a.fill()
    let mut m = a.begin()
    m.both()
}
```

**Decided 2026-12-27 (D-0273): refused in 0.6**, and a clause that says it comes after.

Done 2026-12-27: the second reference checker refuses it, and decides in `dz check` beside the first (T-1434). Test: `tests/errors/two_ties_of_a_result_may_be_one.dz`.
