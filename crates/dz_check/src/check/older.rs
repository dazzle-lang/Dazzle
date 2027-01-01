//! A module written for an older Dazzle: what `std` gained since gives way to its own (spec §3.1,
//! T-0938).

use super::*;
use dz_project::compat::StdNames;

impl Body<'_, '_> {
    /// What `std` had in the release this module is for, when it is an older one.
    fn std_then(&self) -> Option<&'static StdNames> {
        self.cx.res.older_std(self.cx.module)
    }

    /// Leave the methods `std` gained since out of `found`, the traits that give `ty` a `method`,
    /// where another is there. True where the only one is a writable slice's and the other is the
    /// read-only slice's, which is asked after it.
    pub(super) fn newer_gives_way(
        &self,
        ty: &Ty,
        method: &str,
        found: &mut Vec<(SymbolId, FnSig)>,
    ) -> bool {
        if self.std_then().is_none() {
            return false;
        }
        let newer = |t: &(SymbolId, FnSig)| self.is_newer(ty, t.0, method);
        if found.iter().any(|t| !newer(t)) {
            found.retain(|t| !newer(t));
            return false;
        }
        match ty {
            Ty::Slice { mutable: true, elem } if !found.is_empty() => {
                let read = Ty::Slice { mutable: false, elem: elem.clone() };
                self.has_from_outside_std(&read, method)
            }
            _ => false,
        }
    }

    /// Whether `std` gained the `method` of its own type `owner` since, and a trait that is not
    /// `std`'s gives a `ty` one: the one a call meant then.
    pub(super) fn hides_an_older(&self, ty: &Ty, owner: SymbolId, method: &str) -> bool {
        let Some(had) = self.std_then() else { return false };
        let s = self.cx.res.symbol(owner);
        s.module == self.cx.res.prelude
            && had.has(&s.name)
            && !had.has(&format!("{}.{method}", s.name))
            && self.has_from_outside_std(ty, method)
    }

    /// Whether `std`'s trait has `method`, or a `ty` has the trait, only since then.
    fn is_newer(&self, ty: &Ty, trait_sym: SymbolId, method: &str) -> bool {
        let (Some(had), s) = (self.std_then(), self.cx.res.symbol(trait_sym)) else {
            return false;
        };
        if s.module != self.cx.res.prelude {
            return false;
        }
        if !had.has(&format!("{}.{method}", s.name)) {
            return true;
        }
        let of_a_type = |of: &str| had.has(of) && !had.has(&format!("{of}.{method}"));
        match ty {
            Ty::Slice { mutable, .. } => {
                let of = if *mutable { "&mut[]" } else { "&[]" };
                !had.has(&format!("{of}.{}", s.name))
            }
            Ty::Tuple(_) => !had.has(&format!("().{}", s.name)),
            Ty::Named { sym, .. } => {
                let s = self.cx.res.symbol(*sym);
                s.module == self.cx.res.prelude && of_a_type(&s.name)
            }
            _ => of_a_type(&self.cx.name_of(ty)),
        }
    }

    /// Whether a trait that is not `std`'s gives a `ty` a `method`.
    fn has_from_outside_std(&self, ty: &Ty, method: &str) -> bool {
        let table = &self.cx.table;
        table.impls_for(ty).iter().any(|(i, r, _)| {
            self.cx.res.symbol(r.trait_sym).module != self.cx.res.prelude
                && (table.impls()[*i].methods.contains_key(method)
                    || table
                        .struct_sig(r.trait_sym)
                        .and_then(|s| s.methods.get(method))
                        .is_some_and(|m| m.has_body))
        })
    }

    /// `ids[0] as i64`, of a `List<&i32>`, is a number read through two references: until r529 it was
    /// the address the list keeps, and the number now, which is said where the module is for 0.6.
    pub(super) fn address_until_0_7(&mut self, from: &Ty, to: &Ty, span: Span) {
        let Ty::Ref { inner, .. } = self.subst(from) else { return };
        let twice = matches!(*inner, Ty::Ref { .. });
        let number = inner.peeled_refs().is_numeric() || matches!(inner.peeled_refs(), Ty::Char);
        if twice && number && matches!(to, Ty::Int(_)) && self.cx.is_before_0_7() {
            self.cx.diags.push(
                Diagnostic::warning(
                    codes::OTHER_MEANING,
                    "this is the number, and was its address in Dazzle 0.6",
                )
                .at(self.cx.file, span, "read through two references")
                .with_help(
                    "the number is what was meant almost always. Once the module says that it is \
                     for 0.7, `dazzle = \"0.7\"`, this is not said (spec §10.6, r529)",
                ),
            );
        }
    }

    /// `p as i32` of a pointer, which 0.6 took for part of its address: `dz fix` writes that, in a
    /// module for it. In a newer one it is as likely that `p^` was meant.
    pub(super) fn through_usize(
        &self,
        d: Diagnostic,
        from: &Ty,
        to: &Ty,
        span: Span,
    ) -> Diagnostic {
        let pointer = matches!(from, Ty::Ptr { .. } | Ty::OwnPtr { .. });
        if !pointer || !matches!(to, Ty::Int(_)) || !self.cx.is_before_0_7() {
            return d;
        }
        let Some(text) = self.cx.text(span) else { return d };
        let Some(at) = text.rfind(" as ") else { return d };
        let at = span.start as usize + at;
        let edit =
            dz_diag::Edit { file: self.cx.file, span: Span::new(at, at), text: " as usize".into() };
        d.with_fix("cast the address, as 0.6 did", vec![edit])
    }
}
