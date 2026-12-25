//! A generic's signature with its types put in, and the traits those have (spec §8).

use super::*;
use crate::bounds::Given;

impl<'a> Ctx<'a> {
    /// A type written inside `sym`'s declaration, as seen from an instantiation of it
    /// (spec §8.4). `^T` from `Buffer<T>` becomes `^f32` when read off a `Buffer<f32>`.
    ///
    /// A mismatched argument count cannot happen — `type_args` already made the list the
    /// right length — but if it somehow did, the shorter list wins and the leftover
    /// parameters stay themselves rather than being silently paired up wrongly.
    pub(crate) fn instantiate(&self, sym: SymbolId, args: &[Ty], t: &Ty) -> Ty {
        if args.is_empty() || !t.has_params() {
            return t.clone();
        }
        let map: HashMap<u32, Ty> = self
            .table
            .type_params(sym)
            .iter()
            .map(|p| p.param.id)
            .zip(args.iter().cloned())
            .collect();
        self.table.subst(t, &map)
    }

    /// A whole signature as seen from an instantiation (spec §8.4).
    pub(crate) fn instantiate_sig(&self, sym: SymbolId, args: &[Ty], sig: &FnSig) -> FnSig {
        if args.is_empty() {
            return sig.clone();
        }
        FnSig {
            params: sig
                .params
                .iter()
                .map(|p| ParamSig {
                    name: p.name.clone(),
                    ty: self.instantiate(sym, args, &p.ty),
                    has_default: p.has_default,
                    caller_default: p.caller_default.clone(),
                    c_cast: p.c_cast.clone(),
                    tie: p.tie.clone(),
                    into: p.into.clone(),
                    ty_span: p.ty_span,
                    nonnull: p.nonnull,
                    frees: p.frees,
                    span_len: p.span_len.clone(),
                })
                .collect(),
            ret: self.instantiate(sym, args, &sig.ret),
            // A method's own parameters may be bounded by the type's: `fn sort_in<O:
            // SortOrder<T>>` on `List<T>` is bounded, on a `List<u32>`, by `SortOrder<u32>`
            // (T-0486). Left as `T`, no impl matched the bound.
            generics: sig
                .generics
                .iter()
                .map(|d| ParamDef {
                    bounds: d
                        .bounds
                        .iter()
                        .map(|b| TraitRef {
                            args: b.args.iter().map(|a| self.instantiate(sym, args, a)).collect(),
                            ..b.clone()
                        })
                        .collect(),
                    default: d.default.as_ref().map(|t| self.instantiate(sym, args, t)),
                    ..d.clone()
                })
                .collect(),
            ..sig.clone()
        }
    }

    /// One of the prelude's traits, by name (spec §11.2, §18.23).
    ///
    /// Looked up rather than hard-coded as a symbol id, because the prelude is ordinary
    /// Dazzle source: if `Ord` is renamed there, this follows. Returns `None` only if the
    /// prelude failed to compile, in which case its own diagnostics already say why and the
    /// operator is left alone rather than reported twice.
    pub(crate) fn prelude_trait(&self, name: &str) -> Option<SymbolId> {
        self.prelude_decl(name, SymbolKind::Trait)
    }

    /// `Ordering`, which `Ord::cmp` returns and the four ordering operators test against.
    pub(crate) fn prelude_enum(&self, name: &str) -> Option<SymbolId> {
        self.prelude_decl(name, SymbolKind::Enum)
    }

    pub(crate) fn prelude_decl(&self, name: &str, kind: SymbolKind) -> Option<SymbolId> {
        let sym = self.res.lookup(self.res.prelude, name)?;
        (self.res.symbol(sym).kind == kind).then_some(sym)
    }

    /// `std`'s `Error`, what a failed `!->` call carries (spec §9.2): a struct of the
    /// prelude, named `Error` everywhere with no import (T-0617).
    pub(crate) fn error_ty(&self) -> Ty {
        self.prelude_decl("Error", SymbolKind::Struct).map_or(Ty::Error, Ty::plain)
    }

    /// What `Self` means inside `sym`'s body: the declaration applied to its own
    /// parameters, so `Self` inside `Buffer<T>` is `Buffer<T>` and not a bare `Buffer`. Inside
    /// a trait it is whatever implements it, which is not the trait object its name is.
    pub(crate) fn self_type_of(&self, sym: SymbolId) -> Ty {
        let args = self.table.type_params(sym).iter().map(ParamDef::as_arg).collect();
        if self.res.symbol(sym).kind == SymbolKind::Trait {
            return Ty::own_self(sym, args);
        }
        Ty::Named { sym, args }
    }

    /// The argument list for a trait reference, filling omitted trailing arguments from the
    /// trait's parameter defaults (spec §11.2).
    pub(super) fn trait_args(
        &mut self,
        trait_sym: SymbolId,
        seg: &PathSegment,
        self_ty: &Ty,
    ) -> Vec<Ty> {
        let params: Vec<ParamDef> = self.table.type_params(trait_sym).to_vec();
        let mut written: Vec<Ty> = seg
            .generics
            .iter()
            .map(|t| match &t.kind {
                TypeKind::Expand(inner, per) => self.lower_expansion(inner, per.as_deref(), t.span),
                _ => self.lower_type(t),
            })
            .collect();
        // A pack takes the rest, as the tuple of them (spec §8.7).
        let pack = params.last().is_some_and(|d| d.param.pack);
        let mut given: Vec<Given> = seg
            .generics
            .iter()
            .enumerate()
            .map(|(i, t)| match pack {
                true => Given {
                    param: i.min(params.len() - 1),
                    part: i.checked_sub(params.len() - 1),
                    span: t.span,
                },
                false => Given::whole(i, t.span),
            })
            .collect();
        if pack && written.len() + 1 >= params.len() {
            let rest = written.split_off(params.len() - 1);
            written.push(Ty::Tuple(rest));
        }
        if written.len() > params.len() {
            let name = self.res.symbol(trait_sym).name.clone();
            let (wanted, got) = (params.len(), written.len());
            self.error_help(
                codes::WRONG_TYPE_ARG_COUNT,
                seg.span,
                format!(
                    "`{name}` takes {wanted} type {}, but {got} {} given",
                    plural(wanted, "argument"),
                    if got == 1 { "was" } else { "were" }
                ),
                format!("expected {wanted}, found {got}"),
                format!("`{name}` is declared with {wanted} type {}", plural(wanted, "parameter")),
            );
        }
        let empty = HashMap::new();
        let mut args = Vec::with_capacity(params.len());
        for (i, p) in params.iter().enumerate() {
            match written.get(i) {
                Some(t) => args.push(t.clone()),
                None => match &p.default {
                    // `Rhs = Self` becomes the type the trait is applied to.
                    Some(d) => {
                        if d.mentions_self() {
                            given.push(Given::whole(i, seg.span));
                        }
                        args.push(ty::substitute_with(d, &empty, Some(self_ty)));
                    }
                    None => {
                        let name = self.res.symbol(trait_sym).name.clone();
                        let pn = p.name();
                        self.error_help(
                            codes::WRONG_TYPE_ARG_COUNT,
                            seg.span,
                            format!("`{name}` needs a type argument for `{pn}`"),
                            format!("`{pn}` has no default"),
                            format!("write `{name}<{pn}>` (spec §8.1)"),
                        );
                        args.push(Ty::Error);
                    }
                },
            }
        }
        given.retain(|g| g.param < args.len());
        self.hold_to_bounds(trait_sym, &args, given);
        args
    }
}
