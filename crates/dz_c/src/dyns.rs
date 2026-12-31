//! Trait objects (spec §7.6), T-0338: `^Trait` and `&Trait` are a handle, the object's
//! address and a table of its implementation's functions.
//!
//! A handle is two words, `data` and `vt`, but for `Allocator`'s, which is one, `data`: an
//! allocator struct holds its table as its first field, `dz_vt`, so a container's
//! allocator and every placed call's hidden result are one word (D-0103), as in `dz_cpp`.
//!
//! A table's slot takes the object as `void*`; it holds a small function that passes it on
//! to the implementation as the pointer it takes, since calling a function through a
//! pointer of another type is undefined in C.

use std::collections::HashMap;
use std::fmt::Write;

use dz_check::ItemSig;
use dz_hir::ty::Ty;
use dz_resolve::{SymbolId, SymbolKind};

use crate::ir::Expr;
use crate::names;
use crate::Gen;

impl Gen<'_> {
    /// The trait a pointer or reference type points at, when it is a trait object.
    pub fn trait_object(&self, t: &Ty) -> Option<SymbolId> {
        match t {
            Ty::Ptr { inner, .. } | Ty::OwnPtr { inner, .. } | Ty::Ref { inner, .. } => {
                match &**inner {
                    Ty::Named { sym, args }
                        if args.is_empty() && self.res.symbol(*sym).kind == SymbolKind::Trait =>
                    {
                        Some(*sym)
                    }
                    _ => None,
                }
            }
            _ => None,
        }
    }

    /// A trait's methods in the order of its table: every one without type parameters of
    /// its own, which a table cannot hold (D-0108).
    pub fn trait_slots(&self, sym: SymbolId) -> Vec<(String, dz_check::FnSig)> {
        let Some(ItemSig::Trait(t)) = self.table.get(sym) else { return Vec::new() };
        t.method_keys
            .iter()
            .filter_map(|k| {
                let sig = t.methods.get(k)?.clone();
                if sig.is_generic() || sig.takes_self.is_none() {
                    return None;
                }
                let name = t
                    .overloads
                    .iter()
                    .find(|(_, keys)| keys.contains(k))
                    .map_or_else(|| k.clone(), |(n, _)| n.clone());
                Some((name, sig))
            })
            .collect()
    }

    /// Whether trait `sym`'s handle is one word, the object's address (D-0103).
    pub fn thin_trait(&self, sym: SymbolId) -> bool {
        self.thin == Some(sym)
    }

    /// Whether struct `sym` implements the thin trait, and so holds its table as its first
    /// field, `dz_vt`.
    pub fn is_thin_impl(&self, sym: SymbolId) -> bool {
        self.thin_impls.contains(&sym)
    }

    /// The table struct `sym` holds in `dz_vt`, when it implements the thin trait.
    pub fn thin_table(&mut self, sym: SymbolId) -> Option<String> {
        let thin = self.thin.filter(|_| self.is_thin_impl(sym))?;
        Some(self.vtable(thin, &Ty::Named { sym, args: Vec::new() }))
    }

    /// The table of the object behind `handle`, a trait `sym`'s handle: its `vt`, or for a
    /// thin one the first field of what it points at.
    pub fn handle_table(&mut self, sym: SymbolId, handle: Expr) -> Expr {
        if !self.thin_trait(sym) {
            return handle.field("vt");
        }
        let base = self.mangle(&Ty::Named { sym, args: Vec::new() });
        let at =
            Expr::Cast(format!("const {base}__vtable* const*"), Box::new(handle.field("data")));
        Expr::Deref(Box::new(at))
    }

    /// The C type of trait `sym`'s tables, which [`Gen::dyn_type`] defines.
    pub fn table_of_trait(&mut self, sym: SymbolId) -> String {
        format!("{}__vtable", self.mangle(&Ty::Named { sym, args: Vec::new() }))
    }

    /// The C type of trait `sym`'s handle, `<Trait>__dyn`, and its table's, defined once.
    pub fn dyn_type(&mut self, sym: SymbolId) -> String {
        let base = self.mangle(&Ty::Named { sym, args: Vec::new() });
        let name = format!("{base}__dyn");
        if self.types.declared.contains(&name) {
            return name;
        }
        self.types.declared.insert(name.clone());
        let vt = format!("{base}__vtable");
        self.types.entry(&vt).forward = Some(format!("typedef struct {vt} {vt};"));
        // The handle holds only pointers, so it needs only its table's declaration.
        let def = if self.thin_trait(sym) {
            format!("struct {name} {{ void* data; }};\n")
        } else {
            format!("struct {name} {{ void* data; const {vt}* vt; }};\n")
        };
        let handle = self.types.entry(&name);
        handle.forward = Some(format!("typedef struct {name} {name};"));
        handle.def = def;
        // The size and alignment of the type the object was made as, for `dyn_sizeof` and
        // `dyn_alignof` (D-0104).
        let mut def = format!("struct {vt} {{\n    size_t dz_size;\n    size_t dz_align;\n");
        for (m, sig) in self.trait_slots(sym) {
            let (ret, params) = self.slot_signature(&sig);
            let mut all = vec!["void* self".to_owned()];
            all.extend(params.iter().enumerate().map(|(i, p)| format!("{p} a{i}")));
            let _ = writeln!(def, "    {ret} (*{})({});", names::field(&m), all.join(", "));
        }
        def.push_str("    char dz_unused;\n};\n");
        // The table holds function pointers only, so it can be defined after every type.
        let entry = self.types.entry(&vt);
        entry.def = def;
        entry.late = true;
        name
    }

    /// A slot's return type and parameters, the receiver left out.
    fn slot_signature(&mut self, sig: &dz_check::FnSig) -> (String, Vec<String>) {
        let ret = if sig.fallible { Ty::Fallible(sig.ret.clone().into()) } else { sig.ret.clone() };
        let ret = self.c_ty(&ret);
        let mut params: Vec<String> = sig.params.iter().map(|p| self.c_ty(&p.ty)).collect();
        // Where its result goes, as every implementation's: both are decided by the
        // trait's signature (spec §14.6, T-0117 stage 2).
        if self.passes_result(&sig.ret) {
            let a = self.allocator_ptr();
            params.push(self.c_ty(&a));
        }
        (ret, params)
    }

    /// The type implementation `imp` is written for, at `map`: a type's own, or the base it
    /// inherits the implementation from (spec §7.3), whose functions take a pointer to the
    /// base. A base's fields begin its derived struct, its table included (`define_named`), so
    /// the object's address is the base's and only the pointer's type changes (T-1216).
    pub fn implementer(&self, imp: usize, map: &HashMap<u32, Ty>) -> Ty {
        self.table.subst(&self.table.impls()[imp].self_ty, map)
    }

    /// `at`, a pointer to a `from`, as the pointer to `to` that `to`'s implementation takes.
    pub fn as_implementer(&mut self, at: Expr, from: &Ty, to: &Ty) -> Expr {
        if from == to {
            return at;
        }
        Expr::Cast(format!("{}*", self.c_ty(to)), Box::new(at))
    }

    /// The table of `concrete`'s implementation of `trait_sym`, defined once.
    pub fn vtable(&mut self, trait_sym: SymbolId, concrete: &Ty) -> String {
        let tname = self.mangle(&Ty::Named { sym: trait_sym, args: Vec::new() });
        let name = format!("dz_vt__{tname}__{}", self.mangle(concrete));
        if !self.helpers.insert(name.clone()) {
            return name;
        }
        self.dyn_type(trait_sym);
        let mut slots = Vec::new();
        for (m, sig) in self.trait_slots(trait_sym) {
            let Some((imp, map)) = self.table.resolve_impl(trait_sym, concrete, &m, None, None)
            else {
                self.unsupported(format!(
                    "a table of `{}` for a type that does not implement it",
                    self.res.symbol(trait_sym).name
                ));
                continue;
            };
            let Some(f) = self.impl_fn_name(imp, &map, &m, &[]) else {
                self.unsupported(format!("the implementation's `{m}`"));
                continue;
            };
            let body = self.requested_body(&f);
            let by_ref = body.as_deref().is_none_or(crate::lower::self_behind_pointer);
            let (ret, params) = self.slot_signature(&sig);
            let thunk = format!("{name}__{}", names::method(&m));
            let implementer = self.implementer(imp, &map);
            let c = self.c_ty(&implementer);
            let mut list = vec!["void* self".to_owned()];
            list.extend(params.iter().enumerate().map(|(i, p)| format!("{p} a{i}")));
            let recv = if by_ref { format!("({c}*)self") } else { format!("*({c}*)self") };
            let mut args = vec![recv];
            let passes = self.passes_result(&sig.ret);
            let (forwarded, unused) = self.forwarded_args(&f, params.len(), passes);
            args.extend(forwarded);
            let ret_kw = if ret == "void" { "" } else { "return " };
            let _ = writeln!(self.helper_protos, "static {ret} {thunk}({});", list.join(", "));
            let _ = write!(
                self.helper_defs,
                "static {ret} {thunk}({}) {{\n    {unused}{ret_kw}{f}({});\n}}\n\n",
                list.join(", "),
                args.join(", ")
            );
            slots.push(format!(".{} = {thunk}", names::field(&m)));
        }
        let vt = self.table_of_trait(trait_sym);
        let c = self.c_ty(concrete);
        let mut fields =
            vec![format!(".dz_size = sizeof({c})"), format!(".dz_align = _Alignof({c})")];
        fields.extend(slots);
        // One that is swapped is written over with the new code's (`hot.rs`).
        let constant = if self.ws.hot { "" } else { "const " };
        let _ = writeln!(
            self.vtable_defs,
            "static {constant}{vt} {name} = {{ {} }};",
            fields.join(", ")
        );
        self.hot_table(&name, &vt, trait_sym, concrete);
        name
    }
}
