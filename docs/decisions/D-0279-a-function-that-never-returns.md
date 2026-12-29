---
id: D-0279
title: A function that never comes back is marked #[no_return]
status: decided
---

**`#[no_return] fn die(why: &str) { … }`**, an attribute, held to the body: every path ends in what never comes back (the user's call, 2026-12-29). A call to it stands where a value is needed. (§12.8)

Asked for by a real project, whose `die` had to be followed by a value no one reads. Not chosen: a type, `fn die(why: &str) -> !`, as Rust has, which is one more type to say what one word says; and working it out from the body, since a change to a body
would then break callers in other files.
