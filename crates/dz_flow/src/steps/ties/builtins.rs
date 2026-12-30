//! What the functions the compiler writes itself do to views. One that is not here is refused.

use dz_diag::codes;
use dz_hir::ty::Ty;

use super::state::{set, State, View};
use super::{At, Told, Walk};
use crate::steps::NameId;

/// What one does.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Does {
    /// Reads its arguments, and gives what views nothing.
    Reads,
    /// Copies what the second refers to over what the first does, the views in it too.
    Copies,
    /// Gives a view of what its first argument views.
    Views,
    /// Gives a view of what lasts as long as the program.
    Lasts,
}

/// What `name` does; none where the table has no row for it.
pub fn does(name: &str) -> Option<Does> {
    Some(match name {
        "memcpy" | "memmove" => Does::Copies,
        "str_from_utf8" => Does::Views,
        // `unsafe` code says that the memory is kept for good (D-0176); and the type table is.
        "static_slice" | "dz_type_row" => Does::Lasts,
        "char_from_u32"
        | "dyn_sizeof"
        | "dyn_alignof"
        | "counted_across_threads"
        | "compared_by_bytes"
        | "reload_value"
        | "panic"
        | "unreachable" => Does::Reads,
        _ => return None,
    })
}

impl Walk<'_> {
    pub(super) fn builtin(
        &self,
        st: &mut State,
        at: At<'_>,
        to: Option<NameId>,
        name: &str,
        args: &[NameId],
    ) {
        self.args_used(st, at, args);
        let Some(does) = does(name) else {
            self.say(
                codes::UNFOLLOWED,
                at.span,
                format!("no row says what `{name}` does"),
                Told::Lost,
            );
            if let Some(to) = to {
                self.gives_everywhere(st, to, &set(vec![View::of(self.places.lost())]));
            }
            return;
        };
        match (does, args) {
            (Does::Copies, [into, from, ..]) => {
                let behind = |st: &mut State, n: NameId| {
                    let at = set(vec![View::of(self.places.name(n))]);
                    self.followed(st, &at, &mut Vec::new())
                };
                let from = behind(st, *from);
                let carried = self.take_from(st, &from);
                for v in behind(st, *into).iter().filter(|v| !v.lender) {
                    self.give(st, v.at, &carried, false);
                }
            }
            (Does::Views, [of, ..]) => {
                if let Some(to) = to {
                    let views = self.take(st, self.places.name(*of)).all();
                    self.gives_everywhere(st, to, &views);
                }
            }
            (Does::Copies | Does::Views, _) => {}
            (Does::Reads | Does::Lasts, _) => {
                if let Some(to) = to {
                    let is_pointer = matches!(self.steps.names[to.index()].ty, Ty::Ptr { .. });
                    let of = if is_pointer { self.places.vouched() } else { self.places.forever() };
                    self.gives_everywhere(st, to, &set(vec![View::of(of)]));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    /// Every function the compiler writes itself, but those the lowering makes instructions of.
    #[test]
    fn every_builtin_has_a_row() {
        let made = ["construct", "destroy", "move_out", "error", "blackbox"];
        let values = ["sizeof", "alignof", "countof", "typeof"];
        let all = dz_resolve::BUILTIN_FNS.iter().chain(dz_resolve::STD_BUILTIN_FNS);
        let missing: Vec<_> = all
            .filter(|n| !made.contains(n) && !values.contains(n) && super::does(n).is_none())
            .collect();
        assert!(missing.is_empty(), "{missing:?}");
        assert!(super::does("no such function").is_none());
    }
}
