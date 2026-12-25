//! The program as it runs: every body at concrete arguments, by its declaration and them.
//!
//! What a generic body does with a `T` is known only of an instance, so a rule that depends on it
//! is asked here, of every instance, and said where the program chose the type
//! ([`crate::main_thread`], [`crate::closures`]).

use std::collections::{HashMap, HashSet};

use dz_check::{type_name, FnSig, ItemSig, TypeTable};
use dz_hir::ty::Ty;
use dz_hir::{Body, BodyOwner, Callee, ExprId, Hir};
use dz_project::ModuleId;
use dz_resolve::{Resolution, SymbolId, SymbolKind};
use dz_span::{FileId, Span};

use crate::{base_name, is_template, owner_module, Mono};

/// A body at concrete arguments: its type's, or its implementation's, then its own.
pub(crate) type Key = (BodyOwner, Vec<Ty>);
pub(crate) type Place = (FileId, Span);

pub(crate) struct Node<'a> {
    pub body: &'a Body,
    pub args: Vec<Ty>,
    /// The program's text that asked for this instance; `None` for a body that is not one.
    pub asked: Option<Place>,
}

pub(crate) struct Graph<'a> {
    pub res: &'a Resolution,
    pub table: &'a TypeTable,
    pub hir: &'a Hir,
    pub nodes: Vec<Node<'a>>,
    /// By [`key`].
    index: HashMap<String, usize>,
}

/// Neither a body's owner nor a type has a hash; what they print as says all of each.
fn key(owner: &BodyOwner, args: &[Ty]) -> String {
    format!("{owner:?} {args:?}")
}

impl<'a> Graph<'a> {
    /// `only` as [`crate::monomorphize_only`] was given it.
    pub fn of(
        res: &'a Resolution,
        table: &'a TypeTable,
        hir: &'a Hir,
        mono: &'a Mono,
        only: Option<&HashSet<ModuleId>>,
    ) -> Graph<'a> {
        let mut g = Graph { res, table, hir, nodes: Vec::new(), index: HashMap::new() };
        let mut modules: Vec<_> = mono.by_module.iter().collect();
        modules.sort_by_key(|(m, _)| m.0);
        let joined = |a: &[Ty], b: &[Ty]| a.iter().chain(b).cloned().collect();
        for (_, mi) in modules {
            for i in mi.types.iter().chain(&mi.fns) {
                for b in &i.bodies {
                    g.add(b, i.args.clone(), Some(i.at));
                }
            }
            for i in &mi.impls {
                for b in &i.bodies {
                    g.add(b, i.args.clone(), Some(i.at));
                }
            }
            for m in &mi.methods {
                g.add(&m.body, joined(&m.owner_args, &m.args), Some(m.at));
            }
            for m in &mi.impl_methods {
                g.add(&m.body, joined(&m.impl_args, &m.args), Some(m.at));
            }
            // A default an implementation inherits is what `Self` made of it.
            for b in &mi.defaults {
                let BodyOwner::ImplMethod { imp, .. } = &b.owner else { continue };
                let imp = &table.impls()[*imp as usize];
                g.add(b, Vec::new(), Some((imp.file, imp.span)));
            }
        }
        // The bodies that are no instance, a `#for` written out where one has it.
        let unrolled: HashMap<&BodyOwner, &Body> =
            mono.by_module.values().flat_map(|m| &m.unrolled).map(|b| (&b.owner, b)).collect();
        for (_, b) in hir.bodies() {
            let left_out = |only: &HashSet<_>| !only.contains(&owner_module(res, table, &b.owner));
            if !is_template(table, &b.owner) && !only.is_some_and(left_out) {
                g.add(unrolled.get(&b.owner).copied().unwrap_or(b), Vec::new(), None);
            }
        }
        g
    }

    fn add(&mut self, body: &'a Body, args: Vec<Ty>, asked: Option<Place>) {
        let at = self.nodes.len();
        if let std::collections::hash_map::Entry::Vacant(slot) =
            self.index.entry(key(&body.owner, &args))
        {
            slot.insert(at);
            self.nodes.push(Node { body, args, asked });
        }
    }

    pub fn find(&self, owner: &BodyOwner, args: &[Ty]) -> Option<usize> {
        self.index.get(&key(owner, args)).copied()
    }

    /// The function or the constructor the call `e` names, and its arguments: `None` for a trait's
    /// method and a function value, which name no one body.
    pub fn callee(&self, b: &Body, e: ExprId, callee: &Callee) -> Option<Key> {
        let method = |owner: SymbolId, name: &str| {
            let name = b.method_key(e).unwrap_or(name).to_owned();
            BodyOwner::Method { owner, name }
        };
        match callee {
            Callee::Fn { sym, type_args } => Some((BodyOwner::Fn(*sym), type_args.clone())),
            Callee::Method { recv, owner, name, method_args } => {
                if self.res.symbol(*owner).kind == SymbolKind::Trait {
                    return None;
                }
                let mut args = self.args_of(b.ty(*recv), *owner);
                args.extend(method_args.iter().cloned());
                Some((method(*owner, name), args))
            }
            Callee::BaseMethod { recv, owner, name } => {
                Some((method(*owner, name), self.args_of(b.ty(*recv), *owner)))
            }
            Callee::Assoc { owner, type_args, name, method_args } => {
                let args = type_args.iter().chain(method_args).cloned().collect();
                Some((method(*owner, name), args))
            }
            Callee::Ctor { owner, index } => {
                let args = self.args_of(b.ty(e), *owner);
                Some((BodyOwner::Ctor { owner: *owner, index: *index }, args))
            }
            Callee::TraitFn { .. } | Callee::Value(_) => None,
        }
    }

    /// The arguments of `owner`, the type `of` or a base of it, that a value of type `of` gives.
    pub fn args_of(&self, of: &Ty, owner: SymbolId) -> Vec<Ty> {
        match of.peeled() {
            Ty::Named { sym, args } => self.table.args_as(*sym, args, owner),
            _ => Vec::new(),
        }
    }

    pub fn sig(&self, owner: &BodyOwner) -> Option<&'a FnSig> {
        let table = self.table;
        match owner {
            BodyOwner::Fn(sym) => match table.get(*sym) {
                Some(ItemSig::Fn(sig)) => Some(sig),
                _ => None,
            },
            BodyOwner::Method { owner, name } => table.methods_sig(*owner)?.methods.get(name),
            BodyOwner::Ctor { owner, index } => table.struct_sig(*owner)?.ctors.get(*index),
            BodyOwner::Drop(sym) => table.impls()[table.drop_impl(*sym)?].methods.get("drop"),
            BodyOwner::ImplMethod { imp, name } => {
                let imp = &table.impls()[*imp as usize];
                // One inherited is the trait's, and says what the trait's says.
                imp.methods
                    .get(name)
                    .or_else(|| table.struct_sig(imp.trait_ref.trait_sym)?.methods.get(name))
            }
            _ => None,
        }
    }

    pub fn is_std(&self, file: FileId) -> bool {
        self.res.module_of_file(file) == Some(self.res.prelude)
    }

    /// `churn<D>`, `List<D>::resize`: a body at its arguments, as a reader knows it.
    pub fn name(&self, owner: &BodyOwner, args: &[Ty]) -> String {
        let own = |sym: SymbolId| {
            let n = self.table.type_params(sym).len().min(args.len());
            (type_name(self.res, &Ty::Named { sym, args: args[..n].to_vec() }), n)
        };
        let rest = |n: usize| {
            let shown: Vec<String> = args[n..].iter().map(|t| type_name(self.res, t)).collect();
            if shown.is_empty() {
                String::new()
            } else {
                format!("<{}>", shown.join(", "))
            }
        };
        match owner {
            BodyOwner::Method { owner, name } => {
                let (t, n) = own(*owner);
                format!("{t}::{}{}", base_name(name), rest(n))
            }
            BodyOwner::Ctor { owner, .. }
            | BodyOwner::FieldDefault { owner, .. }
            | BodyOwner::PayloadDefault { owner, .. } => own(*owner).0,
            BodyOwner::Copy(sym) => format!("{}::clone", own(*sym).0),
            BodyOwner::Drop(sym) => format!("{}::drop", own(*sym).0),
            BodyOwner::ImplMethod { imp, name } => {
                let imp = &self.table.impls()[*imp as usize];
                let map = imp.generics.iter().map(|g| g.param.id).zip(args.iter().cloned());
                let t = self.table.subst(&imp.self_ty, &map.collect());
                format!("{}::{name}", type_name(self.res, &t))
            }
            BodyOwner::Fn(sym) => format!("{}{}", self.res.symbol(*sym).name, rest(0)),
            BodyOwner::Const(sym) | BodyOwner::Static(sym) => self.res.symbol(*sym).name.clone(),
            BodyOwner::AssocConst { owner, name } | BodyOwner::TraitDefaults { owner, name } => {
                format!("{}::{name}", self.res.symbol(*owner).name)
            }
            BodyOwner::Closure { parent, .. } => self.name(parent, args),
        }
    }
}
