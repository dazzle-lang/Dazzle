//! What a call calls, as its signature at the types of the call: the only thing known of it.

use std::cell::{OnceCell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use dz_check::ties::{self, Scope};
use dz_check::{FnSig, ItemSig};
use dz_hir::ty::{self, TraitRef, Ty};
use dz_hir::{BodyOwner, Callee as Hir, ExprId, ExprKind};
use dz_project::ModuleId;
use dz_resolve::SymbolId;
use dz_span::Span;

use super::known::Map;
use super::Walk;
use crate::steps::{Callee, NameId};

/// A signature, and who wrote it.
pub(crate) struct Sig {
    pub sig: Rc<FnSig>,
    pub module: ModuleId,
    pub name: String,
    pub self_ty: Option<Ty>,
    /// The type or the trait it is a method of, or the function itself.
    pub owner: Option<SymbolId>,
    /// What a constructor makes.
    pub makes: Option<Ty>,
    /// Whether which body runs is not known here: a trait's, a `virtual` one, a function value's.
    pub any_body: bool,
    /// Whether the first argument is the function called, rather than one of its own.
    pub through_value: bool,
    /// Whether it is the body's own, which is held to what it says rather than told by it.
    pub held: bool,
    /// Whether each parameter is written as a type parameter's value: its body knows nothing of
    /// what it is given.
    pub open: Vec<bool>,
    /// The types of the parameters, of `self` and of the result, as they are written: what is a type parameter
    /// there, the body knows no more of than its bounds say.
    pub written: Vec<Ty>,
    pub written_self: Option<Ty>,
    pub written_ret: Ty,
    /// Where each path of its clauses goes, by the path's place in it ([`Sig::number_of`]).
    pub clauses: RefCell<Map<usize, Rc<ties::Tie>>>,
    /// Of each type parameter asked about, whether its body has no value but those it was given
    /// (`Walk::is_only_given`).
    pub only_given: RefCell<Vec<(Ty, bool)>>,
    /// The same with more said of the types written, where a call knows them (`Walk::spelled_out`).
    pub spelled_out: OnceCell<Option<Rc<Sig>>>,
    /// Whether its body is given a function that gives a view of a type parameter's value
    /// (`Walk::is_asked`).
    pub asked: OnceCell<bool>,
    /// The events of a library that it says it may call, by the bounds of its type parameters, each
    /// with the type whose handler runs (spec §3.1).
    pub runs: Vec<(SymbolId, Ty)>,
}

fn open_params(sig: &FnSig) -> Vec<bool> {
    sig.params.iter().map(|p| matches!(p.ty, Ty::Param(_) | Ty::Assoc(_))).collect()
}

fn written_types(sig: &FnSig) -> Vec<Ty> {
    sig.params.iter().map(|p| p.ty.clone()).collect()
}

/// The key a pack's entry is, once its types are known: each of them. No tuple has a part that is
/// `!`, so none that is written is taken for one.
fn keys_of_pack(types: Vec<Ty>) -> Ty {
    Ty::Tuple(std::iter::once(Ty::Never).chain(types).collect())
}

/// The types a key stands for, one but for a pack's.
pub(crate) fn keys_in(key: &Ty) -> &[Ty] {
    match key {
        Ty::Tuple(types) if types.first() == Some(&Ty::Never) => &types[1..],
        _ => std::slice::from_ref(key),
    }
}

impl Sig {
    /// Which of the paths of its own clauses `path` is; none for one that is not of it.
    pub fn number_of(&self, path: &dz_ast::TiePath) -> Option<usize> {
        let of = &self.sig;
        let ends = of.sends.iter().flat_map(|s| [&s.what, &s.to]);
        let mut all = of.kills.iter().chain(&of.ret_ties).chain(&of.ret_home).chain(ends);
        all.position(|p| std::ptr::eq(p, path))
    }

    pub fn scope<'s>(&'s self, w: &'s Walk<'_>) -> Scope<'s> {
        Scope {
            table: w.table(),
            res: w.places.res,
            module: self.module,
            name: &self.name,
            sig: &self.sig,
            self_ty: self.self_ty.clone(),
            privileged: self.owner,
        }
    }
}

impl Walk<'_> {
    /// Whether a method of `std`'s puts elements after the last, or gives them other memory, and
    /// leaves each at its number. No clause says so, and these are trusted to.
    pub fn keeps_order(&self, sig: &Sig) -> bool {
        let is = |name| {
            sig.owner.is_some()
                && sig.owner == self.places.res.lookup(self.places.res.prelude, name)
        };
        match sig.name.as_str() {
            "push" | "extend" | "append" | "resize" | "shrink_to_fit" => is("List"),
            "push_back" => is("Deque"),
            "reserve" => is("List") || is("Deque"),
            _ => false,
        }
    }

    /// The signature of `callee`, called with `args`; none where it has none.
    pub fn sig_of(&self, callee: &Callee, args: &[NameId]) -> Option<Rc<Sig>> {
        match callee {
            Callee::Written(e) => self.known_sig(*e, args),
            Callee::Loop(name) => {
                let of = self.steps.names[args.first()?.index()].ty.peeled().clone();
                let owner = match *name {
                    "passes" | "part" => "ParallelIterate",
                    _ => "Iterate",
                };
                let found = self.places.res.lookup(self.places.res.prelude, owner)?;
                self.trait_sig(found, &of, name, None, None).map(Rc::new)
            }
            Callee::Clone
            | Callee::Constant(_)
            | Callee::ParamDefault { .. }
            | Callee::Default(_)
            | Callee::DefaultOf(_)
            | Callee::Builtin(_) => None,
        }
    }

    /// What handles `event` for the state `of`: the program's, or the library's own body for one that
    /// may be left out.
    pub(super) fn handler_sig(&self, event: SymbolId, of: &Ty, method: &str) -> Option<Sig> {
        self.trait_sig(event, of, method, None, None)
    }

    /// `method` of `trait_sym` on an `of`: the implementation's own, where that is known.
    fn trait_sig(
        &self,
        trait_sym: SymbolId,
        of: &Ty,
        method: &str,
        arg: Option<&Ty>,
        ret: Option<&Ty>,
    ) -> Option<Sig> {
        let table = self.table();
        if let Some((index, map)) = table.resolve_impl(trait_sym, of, method, arg, ret) {
            let imp = &table.impls()[index];
            if let Some(sig) = imp.methods.get(method) {
                let runs = self.events_of(&imp.generics, &map);
                return Some(Sig {
                    sig: Rc::new(self.at_types(sig, &map, Some(of))),
                    module: imp.module,
                    name: method.to_owned(),
                    self_ty: Some(of.clone()),
                    owner: of.named().or(Some(trait_sym)),
                    makes: None,
                    any_body: false,
                    through_value: false,
                    held: false,
                    clauses: RefCell::default(),
                    only_given: RefCell::default(),
                    spelled_out: OnceCell::new(),
                    asked: OnceCell::new(),
                    runs,
                    open: open_params(sig),
                    written: written_types(sig),
                    written_ret: sig.ret.clone(),
                    written_self: Some(imp.self_ty.clone()),
                });
            }
        }
        let args = self.bound_args(of, trait_sym);
        let r = TraitRef { trait_sym, args, span: Span::DUMMY };
        let sig = table.trait_method(&r, of, method)?;
        Some(Sig {
            written: written_types(&sig),
            written_ret: sig.ret.clone(),
            written_self: Some(of.clone()),
            sig: Rc::new(sig),
            module: self.places.res.symbol(trait_sym).module,
            name: method.to_owned(),
            self_ty: Some(of.clone()),
            owner: Some(trait_sym),
            makes: None,
            any_body: true,
            through_value: false,
            held: false,
            clauses: RefCell::default(),
            only_given: RefCell::default(),
            spelled_out: OnceCell::new(),
            asked: OnceCell::new(),
            runs: Vec::new(),
            open: Vec::new(),
        })
    }

    /// The events that the bounds of `params` name, each with what `map` has for the parameter.
    fn events_of(
        &self,
        params: &[dz_check::ParamDef],
        map: &HashMap<u32, Ty>,
    ) -> Vec<(SymbolId, Ty)> {
        let mut out = Vec::new();
        for p in params {
            let Some(of) = map.get(&p.param.id) else { continue };
            for b in self.table().bounds_of(&p.param) {
                if self.places.res.symbol(b.trait_sym).name.starts_with(dz_ast::EVENT) {
                    out.push((b.trait_sym, of.clone()));
                }
            }
        }
        out
    }

    /// The arguments a parameter's bound gives the trait.
    fn bound_args(&self, of: &Ty, trait_sym: SymbolId) -> Vec<Ty> {
        let table = self.table();
        let bounds = match of {
            Ty::Param(p) => table.bounds_of(p).to_vec(),
            Ty::Assoc(p) => table.assoc_bounds(p),
            _ => Vec::new(),
        };
        bounds.into_iter().find(|b| b.trait_sym == trait_sym).map_or(Vec::new(), |b| b.args)
    }

    /// The signature with the call's types for its parameters.
    fn at_types(&self, sig: &FnSig, map: &HashMap<u32, Ty>, self_ty: Option<&Ty>) -> FnSig {
        let table = self.table();
        let mut sig = sig.clone();
        sig.ret = table.subst_with(&sig.ret, map, self_ty);
        for p in &mut sig.params {
            p.ty = table.subst_with(&p.ty, map, self_ty);
        }
        for (_, key) in &mut sig.tie_keys {
            // `@[..List<A::Component>]` is each of the parts, once the call says what `A` is.
            if ty::pack_entry(key).is_some() {
                let one = Ty::Tuple(vec![key.clone()]);
                if let Ty::Tuple(parts) = table.subst_with(&one, map, self_ty) {
                    if parts.iter().all(|p| ty::pack_entry(p).is_none()) {
                        *key = keys_of_pack(parts);
                    }
                }
                continue;
            }
            *key = table.subst_with(key, map, self_ty);
        }
        sig
    }

    /// [`Walk::written_sig`], worked out once for all the calls that have the same.
    fn known_sig(&self, e: ExprId, args: &[NameId]) -> Option<Rc<Sig>> {
        let known = &self.places.known;
        let Some(call) = known.call(self.table(), self.body, e) else {
            return self.written_sig(e, args).map(Rc::new);
        };
        if let Some(sig) = known.sigs.borrow().get(&call) {
            return sig.clone();
        }
        let sig = self.written_sig(e, args).map(Rc::new);
        known.sigs.borrow_mut().insert(call, sig.clone());
        sig
    }

    fn written_sig(&self, e: ExprId, args: &[NameId]) -> Option<Sig> {
        let body = self.body;
        let ExprKind::Call { callee, args: written } = &body.expr(e).kind else { return None };
        let table = self.table();
        let ret = body.ty(e);
        let first = written.first().map(|a| body.ty(*a));
        let is_trait = |s: SymbolId| matches!(table.get(s), Some(ItemSig::Trait(_)));
        let make = |sig: &FnSig,
                    home: SymbolId,
                    type_args: Vec<Ty>,
                    method_args: &[Ty],
                    self_ty: Option<Ty>,
                    name: &str| {
            let mut map: HashMap<u32, Ty> =
                table.type_params(home).iter().map(|p| p.param.id).zip(type_args).collect();
            map.extend(sig.generics.iter().map(|p| p.param.id).zip(method_args.iter().cloned()));
            let any_body = is_trait(home) || sig.dispatch != dz_ast::Dispatch::Static;
            let mut runs = self.events_of(table.type_params(home), &map);
            runs.extend(self.events_of(&sig.generics, &map));
            Sig {
                sig: Rc::new(self.at_types(sig, &map, self_ty.as_ref())),
                module: self.places.res.symbol(home).module,
                name: name.to_owned(),
                self_ty,
                owner: Some(home),
                makes: None,
                any_body,
                through_value: false,
                held: false,
                clauses: RefCell::default(),
                only_given: RefCell::default(),
                spelled_out: OnceCell::new(),
                asked: OnceCell::new(),
                runs,
                open: open_params(sig),
                written: written_types(sig),
                written_ret: sig.ret.clone(),
                written_self: Some(self.type_itself(home)),
            }
        };
        Some(match callee {
            Hir::Fn { sym, type_args } => {
                let ItemSig::Fn(sig) = table.get(*sym)? else { return None };
                let name = &self.places.res.symbol(*sym).name;
                make(sig, *sym, Vec::new(), type_args, None, name)
            }
            Hir::Method { recv, owner, name, method_args } => {
                let of = body.ty(*recv).peeled();
                if is_trait(*owner) {
                    if table.resolve_impl(*owner, of, name, first, Some(ret)).is_some() {
                        return self.trait_sig(*owner, of, name, first, Some(ret));
                    }
                    let mut found = self.trait_sig(*owner, of, name, first, Some(ret))?;
                    let sig = &found.sig;
                    let map = sig.generics.iter().map(|p| p.param.id).zip(method_args.clone());
                    found.sig = Rc::new(self.at_types(sig, &map.collect(), Some(of)));
                    return Some(found);
                }
                let type_args = match of {
                    Ty::Named { sym, args } => table.args_as(*sym, args, *owner),
                    _ => Vec::new(),
                };
                let sig = table.methods_sig(*owner)?.methods.get(name)?;
                make(sig, *owner, type_args, method_args, Some(of.clone()), name)
            }
            Hir::BaseMethod { recv, owner, name } => {
                let of = body.ty(*recv).peeled();
                let type_args = match of {
                    Ty::Named { sym, args } => table.args_as(*sym, args, *owner),
                    _ => Vec::new(),
                };
                let sig = table.methods_sig(*owner)?.methods.get(name)?;
                let mut out = make(sig, *owner, type_args, &[], Some(of.clone()), name);
                // It names the body.
                out.any_body = false;
                out
            }
            Hir::Assoc { owner, type_args, name, method_args } => {
                let sig = table.methods_sig(*owner)?.methods.get(name)?;
                let this = (sig.takes_self.is_some())
                    .then(|| Ty::Named { sym: *owner, args: type_args.clone() });
                make(sig, *owner, type_args.clone(), method_args, this, name)
            }
            Hir::TraitFn { trait_sym, self_ty, name, method_args } => {
                let mut found = self.trait_sig(*trait_sym, self_ty, name, first, Some(ret))?;
                let map = found.sig.generics.iter().map(|p| p.param.id).zip(method_args.clone());
                found.sig = Rc::new(self.at_types(&found.sig, &map.collect(), Some(self_ty)));
                found
            }
            Hir::Ctor { owner, index } => {
                let made = match ret {
                    Ty::Fallible(t) => &**t,
                    t => t,
                };
                let type_args = match made {
                    Ty::Named { args, .. } => args.clone(),
                    _ => Vec::new(),
                };
                let sig = table.struct_sig(*owner)?.ctors.get(*index)?;
                let name = &self.places.res.symbol(*owner).name;
                let mut out = make(sig, *owner, type_args, &[], None, name);
                out.makes = Some(made.clone());
                out.written_ret = self.type_itself(*owner);
                out
            }
            Hir::Value(value) => {
                let f = &body.expr(*value).kind;
                if let ExprKind::FnItem { sym, type_args } = f {
                    let ItemSig::Fn(sig) = table.get(*sym)? else { return None };
                    let name = &self.places.res.symbol(*sym).name;
                    let mut out = make(sig, *sym, Vec::new(), type_args, None, name);
                    out.through_value = true;
                    return Some(out);
                }
                let ty = self.steps.names[args.first()?.index()].ty.peeled().clone();
                let Ty::Fn { params, ret, kills, .. } = &ty else { return None };
                Sig {
                    sig: Rc::new(dz_check::ties::fn_type_sig(params, ret, kills)),
                    module: self.places.res.symbol(self.symbol_of(&body.owner)?).module,
                    name: "a function value".to_owned(),
                    self_ty: None,
                    owner: None,
                    makes: None,
                    any_body: true,
                    through_value: true,
                    held: false,
                    clauses: RefCell::default(),
                    only_given: RefCell::default(),
                    spelled_out: OnceCell::new(),
                    asked: OnceCell::new(),
                    runs: Vec::new(),
                    // It may be of a function that knows nothing of what it is given.
                    open: vec![true; params.len()],
                    written: params.to_vec(),
                    written_ret: (**ret).clone(),
                    written_self: None,
                }
            }
        })
    }

    /// The type `sym` declares, of its own parameters.
    fn type_itself(&self, sym: SymbolId) -> Ty {
        let params = self.table().type_params(sym).iter();
        Ty::Named { sym, args: params.map(|p| Ty::Param(p.param.clone())).collect() }
    }

    /// The body's own signature, none for one that has none written: a default, a `drop`.
    pub fn own_sig(&self) -> Option<Sig> {
        let table = self.table();
        let module = |s: SymbolId| self.places.res.symbol(s).module;
        let own = |sym: SymbolId| self.type_itself(sym);
        let plain = |sig: &FnSig, at: SymbolId, name: &str, self_ty: Option<Ty>| Sig {
            sig: Rc::new(self.at_types(sig, &HashMap::new(), self_ty.as_ref())),
            module: module(at),
            name: name.to_owned(),
            owner: Some(at),
            makes: None,
            any_body: false,
            through_value: false,
            held: true,
            clauses: RefCell::default(),
            only_given: RefCell::default(),
            spelled_out: OnceCell::new(),
            asked: OnceCell::new(),
            runs: Vec::new(),
            open: Vec::new(),
            written: written_types(sig),
            written_ret: sig.ret.clone(),
            written_self: self_ty.clone(),
            self_ty,
        };
        Some(match &self.body.owner {
            BodyOwner::Fn(sym) => {
                let ItemSig::Fn(sig) = table.get(*sym)? else { return None };
                plain(sig, *sym, &self.places.res.symbol(*sym).name, None)
            }
            BodyOwner::Method { owner, name, .. } => {
                let sig = table.methods_sig(*owner)?.methods.get(name)?;
                let this = match table.get(*owner) {
                    Some(ItemSig::Trait(_)) => Ty::SelfTy,
                    _ => own(*owner),
                };
                plain(sig, *owner, name, Some(this))
            }
            BodyOwner::Ctor { owner, index } => {
                let sig = table.struct_sig(*owner)?.ctors.get(*index)?;
                let mut out = plain(sig, *owner, &self.places.res.symbol(*owner).name, None);
                out.makes = Some(own(*owner));
                out
            }
            BodyOwner::ImplMethod { imp, name } => {
                let imp = table.impls().get(*imp as usize)?;
                // One it takes from the trait is held to what the trait says of it.
                let taken = match imp.methods.contains_key(name) {
                    true => None,
                    false => table.trait_method(&imp.trait_ref, &imp.self_ty, name),
                };
                let sig = taken.as_ref().or_else(|| imp.methods.get(name))?;
                Sig {
                    sig: Rc::new(self.at_types(sig, &HashMap::new(), Some(&imp.self_ty))),
                    module: imp.module,
                    name: name.clone(),
                    self_ty: Some(imp.self_ty.clone()),
                    owner: imp.self_ty.named().or(Some(imp.trait_ref.trait_sym)),
                    makes: None,
                    any_body: false,
                    through_value: false,
                    held: true,
                    clauses: RefCell::default(),
                    only_given: RefCell::default(),
                    spelled_out: OnceCell::new(),
                    asked: OnceCell::new(),
                    runs: Vec::new(),
                    open: Vec::new(),
                    written: written_types(sig),
                    written_ret: sig.ret.clone(),
                    written_self: Some(imp.self_ty.clone()),
                }
            }
            // A `drop` has no clause to say anything in.
            BodyOwner::Drop(sym) => {
                let mut sig = dz_check::ties::fn_type_sig(&[], &Ty::Void, &ty::FnKills::none());
                sig.takes_self = Some(true);
                plain(&sig, *sym, "drop", Some(own(*sym)))
            }
            // Its own parameters, after its captures; its clause is that of the type it is made as.
            BodyOwner::Closure { parent, .. } => {
                let own = self.steps.params.iter().skip(self.body.captures);
                let params: Vec<Ty> = own.map(|p| self.steps.names[p.index()].ty.clone()).collect();
                let kills = self.body.closure_kills.clone().unwrap_or_else(ty::FnKills::none);
                let ret = &self.body.ret;
                Sig {
                    sig: Rc::new(dz_check::ties::fn_type_sig(&params, ret, &kills)),
                    module: self.places.res.symbol(self.symbol_of(parent)?).module,
                    name: "a closure".to_owned(),
                    self_ty: None,
                    owner: None,
                    makes: None,
                    any_body: false,
                    through_value: false,
                    held: true,
                    clauses: RefCell::default(),
                    only_given: RefCell::default(),
                    spelled_out: OnceCell::new(),
                    asked: OnceCell::new(),
                    runs: Vec::new(),
                    open: Vec::new(),
                    written: params.clone(),
                    written_ret: ret.clone(),
                    written_self: None,
                }
            }
            // Values with no parameters: nothing is a caller's in them.
            BodyOwner::Copy(_)
            | BodyOwner::Const(_)
            | BodyOwner::Static(_)
            | BodyOwner::AssocConst { .. }
            | BodyOwner::FieldDefault { .. }
            | BodyOwner::PayloadDefault { .. }
            | BodyOwner::TraitDefaults { .. } => return None,
        })
    }

    /// A symbol of the module `owner` is written in.
    pub fn symbol_of(&self, owner: &BodyOwner) -> Option<SymbolId> {
        match owner {
            BodyOwner::Fn(s)
            | BodyOwner::Copy(s)
            | BodyOwner::Drop(s)
            | BodyOwner::Const(s)
            | BodyOwner::Static(s) => Some(*s),
            BodyOwner::Method { owner, .. }
            | BodyOwner::Ctor { owner, .. }
            | BodyOwner::AssocConst { owner, .. }
            | BodyOwner::FieldDefault { owner, .. }
            | BodyOwner::PayloadDefault { owner, .. }
            | BodyOwner::TraitDefaults { owner, .. } => Some(*owner),
            BodyOwner::ImplMethod { imp, .. } => {
                let imp = self.table().impls().get(*imp as usize)?;
                Some(imp.self_ty.named().unwrap_or(imp.trait_ref.trait_sym))
            }
            BodyOwner::Closure { parent, .. } => self.symbol_of(parent),
        }
    }
}
