//! The defaults of a trait, checked for each type that takes them (spec §7.6). What is wrong in one
//! whatever `Self` is, is told where it is written; what is wrong for what one type is, a view struct
//! with a `drop` say, is told at the `impl` that takes it: another type may take it and be right.

use std::collections::{HashMap, HashSet};

use dz_check::{ItemSig, TypeTable};
use dz_hir::ty::{self, Ty};
use dz_hir::{Body, BodyOwner};
use dz_resolve::SymbolId;

use super::program::Program;
use super::{check_body, Finding};

/// A mistake that a type has by taking a default.
pub struct OfDefault {
    /// The default's body, or a closure in it, as the trait has it.
    pub of: BodyOwner,
    pub finding: Finding,
}

/// The trait and the name of the default that `owner` is, or is written in.
fn default_of<'b>(owner: &'b BodyOwner, table: &TypeTable) -> Option<(SymbolId, &'b str)> {
    match owner {
        BodyOwner::Method { owner, name }
            if matches!(table.get(*owner), Some(ItemSig::Trait(_))) =>
        {
            Some((*owner, name))
        }
        BodyOwner::Closure { parent, .. } => default_of(parent, table),
        _ => None,
    }
}

/// `body`, which is not a default, or is taken by the plainest type there is: one that holds no
/// view, owns nothing and has no `drop`. What is wrong for it is wrong for every type.
pub(super) fn as_the_plainest(body: &Body, program: &Program<'_>) -> Option<Body> {
    let (of, _) = default_of(&body.owner, program.table)?;
    let args = program.table.type_params(of).iter().map(|p| p.as_arg()).collect();
    let this = Ty::own_self(of, args);
    Some(dz_hir::map_body_types(body, |t| {
        program.table.normalize(&ty::replace(t, &this, &Ty::Bool))
    }))
}

/// Everything wrong in the defaults that the implementation numbered `imp` takes, for its type.
pub fn check_impl(imp: usize, program: &Program<'_>) -> Vec<OfDefault> {
    let table = program.table;
    let of = &table.impls()[imp];
    let Some(spec) = table.struct_sig(of.trait_ref.trait_sym) else { return Vec::new() };
    let mut out = Vec::new();
    let mut names: Vec<&String> = spec.methods.keys().collect();
    names.retain(|n| !of.methods.contains_key(*n));
    names.sort();
    for name in names {
        let owner = BodyOwner::Method { owner: of.trait_ref.trait_sym, name: name.clone() };
        let Some(written) = program.hir.find(&owner) else { continue };
        for (body, taken) in written.with_closures().iter().zip(taken(imp, written, program)) {
            // It is a generic body: right for a type that no one knows, by clauses that every
            // implementation is held to, it is right for all. Only one that is not is asked of each.
            if program.is_right_for_all(body) {
                continue;
            }
            let of_all: HashSet<_> = super::check(body, program)
                .iter()
                .map(|f| (f.code, f.span.start, f.span.end))
                .collect();
            let of_this = check_body(&taken, program).into_iter();
            let of_this = of_this.filter(|f| !of_all.contains(&(f.code, f.span.start, f.span.end)));
            out.extend(of_this.map(|finding| OfDefault { of: body.owner.clone(), finding }));
        }
    }
    out
}

/// The default `written` and each closure in it, as the implementation has them: its type is where
/// `Self` was, and its arguments where the trait's parameters were.
fn taken(imp: usize, written: &Body, program: &Program<'_>) -> Vec<Body> {
    let table = program.table;
    let of = &table.impls()[imp];
    let params = table.type_params(of.trait_ref.trait_sym).iter().map(|p| p.param.id);
    let mut map: HashMap<u32, Ty> = params.zip(of.trait_ref.args.iter().cloned()).collect();
    map.extend(table.assoc_bindings(&of.trait_ref, &of.self_ty));
    let this = Ty::own_self(of.trait_ref.trait_sym, of.trait_ref.args.clone());
    let body = dz_hir::map_body_types(written, |t| {
        let t = table.subst_with(t, &map, Some(&of.self_ty));
        table.normalize(&ty::replace(&t, &this, &of.self_ty))
    });
    let mut all: Vec<Body> = body.with_closures().into_iter().cloned().collect();
    if let BodyOwner::Method { name, .. } = &written.owner {
        all[0].owner = BodyOwner::ImplMethod { imp: imp as u32, name: name.clone() };
    }
    all
}
