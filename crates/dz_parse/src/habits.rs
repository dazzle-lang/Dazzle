//! Words that other languages begin a declaration or a statement with, and what Dazzle writes.

/// What to write for `word`, in a `help:`, where it stands at the start of a declaration or a
/// statement that did not parse. `None` for a word that means nothing special anywhere.
pub(crate) fn instead_of(word: &str) -> Option<&'static str> {
    Some(match word {
        "func" | "function" | "def" | "fun" => {
            "a function is `fn name(x: i32) -> i32 { … }` (spec §7.2)"
        }
        "on" => "an event is `on start() { … }` or `on tick(state: &mut Game) -> Flow { … }` (spec §3.1)",
        "class" => "a type with fields and methods is a `struct` (spec §7.3)",
        "interface" | "protocol" => {
            "what types can do in common is a `trait`, given to one by `impl Trait for Type { … }` \
             (spec §7.6)"
        }
        "public" => "write `pub` (spec §4)",
        "private" => "leave it out: what has no `pub` is private already (spec §4)",
        "type" | "typedef" | "using" => {
            "a type has one name, and no alias: write that name, or a `struct` that holds one"
        }
        "template" => "type parameters follow the name: `fn first<T>(xs: &[]T) -> &T` (spec §8.1)",
        "where" => {
            "what a type parameter must do is written with it: `fn f<T: Copy>(x: T)` (spec §8.2)"
        }
        "var" => {
            "a variable is `let mut x = …`, and one never assigned again `let x = …` (spec §7.1)"
        }
        "int" | "long" | "short" | "unsigned" | "float" | "double" | "string" => {
            "a variable is `let x: i32 = …` and a function `fn f() -> i32 { … }`: the type comes \
             after, and says its size, `i32`, `u8`, `f32` (spec §5.1, §7.1)"
        }
        "and" | "not" | "elif" => {
            "write `&&` and `!`, and `else if` (spec §10.1, §11.1); `or` is for a value that may be \
             missing (spec §9.4)"
        }
        "foreach" => "write `for x in xs { … }` (spec §10.4)",
        _ => return None,
    })
}
