//! What runs after new code has taken the place of the old, in a build whose code can be swapped
//! (`dz dev`, spec §17.6, T-1582): the program's `impl Reload`s, and which types have one somewhere in
//! them. No other build has any of it.

use std::collections::{HashMap, HashSet};

use dz_hir::ty::Ty;
use dz_resolve::SymbolId;

use crate::{ItemSig, TypeTable};

#[derive(Clone)]
pub(crate) struct Reloads {
    reload: SymbolId,
    items: SymbolId,
    /// The types with a `Reload` of their own.
    types: HashSet<SymbolId>,
    /// `std`'s types that hold others where only their own code finds them.
    holders: HashSet<SymbolId>,
}

impl Reloads {
    /// None where the program has no `impl Reload`, and nothing is to run.
    pub(crate) fn of(table: &TypeTable, [reload, items]: [Option<SymbolId>; 2]) -> Option<Reloads> {
        let (reload, items) = (reload?, items?);
        let with = |t: SymbolId| -> HashSet<SymbolId> {
            let of = table.impls().iter().filter(|i| i.trait_ref.trait_sym == t);
            of.filter_map(|i| i.self_ty.named()).collect()
        };
        let types = with(reload);
        (!types.is_empty()).then(|| Reloads { reload, items, types, holders: with(items) })
    }
}

/// `std`'s types that write what they hold anew where one of its types has changed (T-1583).
#[derive(Clone)]
pub(crate) struct Reshapes {
    of: SymbolId,
    keepers: HashSet<SymbolId>,
}

impl Reshapes {
    pub(crate) fn of(table: &TypeTable, of: Option<SymbolId>) -> Option<Reshapes> {
        let of = of?;
        let impls = table.impls().iter().filter(|i| i.trait_ref.trait_sym == of);
        Some(Reshapes { of, keepers: impls.filter_map(|i| i.self_ty.named()).collect() })
    }
}

impl TypeTable {
    /// The trait `ReshapeItems`, in a build whose code can be swapped, where `sym` is one of `std`'s
    /// types that have it.
    pub fn reshapes(&self, sym: SymbolId) -> Option<SymbolId> {
        self.reshapes.as_ref().filter(|r| r.keepers.contains(&sym)).map(|r| r.of)
    }

    /// Its implementation for `sym` at `args`.
    pub fn reshape_impl(&self, sym: SymbolId, args: &[Ty]) -> Option<(usize, HashMap<u32, Ty>)> {
        let of = self.reshapes(sym)?;
        let t = Ty::Named { sym, args: args.to_vec() };
        self.resolve_impl(of, &t, "reshape_items", None, None)
    }

    /// The two traits a `t` may have to run after new code came in, each with its method.
    pub fn reload_traits(&self) -> Option<[(SymbolId, &'static str); 2]> {
        let r = self.reloads.as_ref()?;
        Some([(r.items, "reload_items"), (r.reload, "reload")])
    }

    /// The implementation of the `i`th of [`TypeTable::reload_traits`] that `sym` at `args` has itself,
    /// rather than from a base.
    pub fn reload_impl(
        &self,
        i: usize,
        sym: SymbolId,
        args: &[Ty],
    ) -> Option<(usize, HashMap<u32, Ty>)> {
        let (of, method) = self.reload_traits()?[i];
        let t = Ty::Named { sym, args: args.to_vec() };
        let (at, map) = self.resolve_impl(of, &t, method, None, None)?;
        (self.impls()[at].self_ty.named() == Some(sym)).then_some((at, map))
    }

    /// Whether a value of type `t` has anything in it to reload. A struct with `virtual` methods may
    /// be one of those that inherit it.
    pub fn holds_reload(&self, t: &Ty) -> bool {
        self.reloads.as_ref().is_some_and(|r| self.reload_in(r, t, &mut Vec::new()))
    }

    fn reload_in(&self, r: &Reloads, t: &Ty, met: &mut Vec<Ty>) -> bool {
        match t {
            Ty::Named { sym, args } => {
                // A type that grows as it nests is deeper than any that is made.
                if met.contains(t) || met.len() > 64 {
                    return false;
                }
                met.push(t.clone());
                let mut any = |ts: &[Ty]| ts.iter().any(|t| self.reload_in(r, t, met));
                if r.holders.contains(sym) {
                    return any(args);
                }
                if self.with_bases(*sym).iter().any(|b| r.types.contains(b)) {
                    return true;
                }
                match self.get(*sym) {
                    Some(ItemSig::Struct(s)) => {
                        s.polymorphic || any(&self.field_types(*sym, args, &s.fields))
                    }
                    Some(ItemSig::Union { variants, .. }) => {
                        variants.iter().any(|v| any(&self.payload_types(*sym, args, v)))
                    }
                    _ => false,
                }
            }
            Ty::Optional(t) | Ty::Fallible(t) => self.reload_in(r, t, met),
            Ty::Array { elem, .. } => self.reload_in(r, elem, met),
            Ty::Tuple(ts) => ts.iter().any(|t| self.reload_in(r, t, met)),
            _ => false,
        }
    }
}
