//! What `std` calls a method that another library names differently, and how a text or a list is
//! made where one is wanted: the help of errors a newcomer meets first (T-1551).

use super::*;

/// The names `std` may have for what other libraries call `name`, best first.
fn other_names(name: &str) -> &'static [&'static str] {
    match name {
        "length" | "size" | "count" | "Length" | "Count" => &["len"],
        "push_back" | "add" | "append" | "emplace_back" | "Add" => &["push", "insert", "push_str"],
        "enqueue" => &["push_back", "push"],
        "dequeue" => &["pop_front"],
        "pop_back" => &["pop"],
        "contains_key" | "containsKey" | "ContainsKey" | "has" | "includes" => &["contains"],
        "empty" | "isEmpty" => &["is_empty"],
        "indexOf" | "index_of" => &["find", "index_of"],
        "erase" | "delete" => &["remove", "remove_at"],
        "back" => &["last"],
        "front" => &["first"],
        "to_lowercase" | "toLowerCase" | "to_lower" | "lower" => &["to_ascii_lowercase"],
        "to_uppercase" | "toUpperCase" | "to_upper" | "upper" => &["to_ascii_uppercase"],
        "startsWith" => &["starts_with"],
        "endsWith" => &["ends_with"],
        "extend_from_slice" | "add_range" | "AddRange" => &["extend"],
        _ => &[],
    }
}

/// The method of `names` that was meant by `name`: another library's word for it, or the nearest
/// in spelling.
pub(super) fn method_meant(name: &str, names: &[String]) -> Option<String> {
    let known = other_names(name).iter().find(|n| names.iter().any(|have| have == *n));
    match known {
        Some(n) => Some((*n).to_owned()),
        None => dz_resolve::closest(name, names.iter().map(String::as_str)),
    }
}

impl Body<'_, '_> {
    /// How to make the `expected` that a literal of another type stands for: `let s: String =
    /// "a"`, `let c: char = "a"`, `let xs: List<i32> = [1, 2]`.
    pub(super) fn literal_made_into(&self, expected: &Ty, actual: &Ty) -> Option<String> {
        let std_type = |name: &str| match expected {
            Ty::Named { sym, .. } => self.cx.prelude_decl(name, SymbolKind::Struct) == Some(*sym),
            _ => false,
        };
        if matches!(expected, Ty::Void) {
            return Some(
                "a function that returns something says what, after its parameters: `fn f() -> i32 \
                 { … }` (spec §7.2)"
                    .to_owned(),
            );
        }
        let text = matches!(actual.peeled_refs(), Ty::Str | Ty::ConstStr);
        let path = self.cx.prelude_decl("Path", SymbolKind::Struct);
        if text
            && matches!(expected, Ty::Ref { inner, .. }
                if matches!(&**inner, Ty::Named { sym, .. } if Some(*sym) == path))
        {
            return Some("a path is made of its text: `&Path(\"…\")` (spec §14.4)".to_owned());
        }
        if text && std_type("String") {
            return Some(
                "a `String` owns its text, and is made by copying one: `String(\"…\")` (spec §14.2)"
                    .to_owned(),
            );
        }
        if text && matches!(expected, Ty::Char) {
            return Some(
                "a `char` is written in single quotes, `'a'`, and `text.char(0)` is the first of \
                 a text (spec §2.5, §14.2)"
                    .to_owned(),
            );
        }
        if matches!(actual.peeled_refs(), Ty::Array { .. } | Ty::Slice { .. }) && std_type("List") {
            return Some(
                "a `List` is made empty and filled: `let mut xs = List<…>()`, then `xs.extend([…])` \
                 (spec §14.4)"
                    .to_owned(),
            );
        }
        None
    }

    /// How to reach what an optional or a smart pointer `t` holds, where `t` itself was used as
    /// it: `n + 1` of an `i32?`, `b.health` of a `Box<Player>`.
    pub(super) fn held_help(&self, t: &Ty) -> Option<String> {
        if matches!(t.peeled_refs(), Ty::Optional(_)) {
            return Some(
                "take out what it holds first: `x or 0`, with a value for when there is none, or \
                 `if let v = x { … }` (spec §9.4)"
                    .to_owned(),
            );
        }
        let held = matches!(t.peeled_refs(), Ty::Named { .. })
            && self.nullable(t.peeled_refs(), Span::DUMMY).is_some();
        held.then(|| {
            format!(
                "a `{}` may hold nothing, so what it holds is taken out first: `if let &v = b {{ … \
                 }}`, or `(b or return).x` (spec §5.6)",
                self.cx.name_of(t.peeled_refs())
            )
        })
    }

    /// The help for `x[i]` on a `sym` that has no `Index`. A type of `std`'s is not the reader's to
    /// implement it for.
    pub(super) fn no_index_help(&self, sym: SymbolId, shown: &str) -> String {
        if self.cx.prelude_decl("HashMap", SymbolKind::Struct) == Some(sym) {
            return "a map is read with `m.get(&key)`, or `m.get_str(\"…\")` where its keys are \
                    `String`, which give `none` for a key it has not, and written with \
                    `m.insert(key, value)` (spec §14.4)"
                .to_owned();
        }
        let symbol = self.cx.res.symbol(sym);
        if symbol.module == self.cx.res.prelude {
            return format!("`dz api {}` lists what it has instead (spec §14.4)", symbol.name);
        }
        format!("implement `Index` for `{shown}`, and `IndexMut` to write through it (spec §11.2)")
    }
}
