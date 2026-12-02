//! Trait objects (spec §7.6), T-0338: `^Trait` and `&Trait` are a handle, the object's
//! address and a table of its implementation's functions.
//!
//! Every handle is two words here. `dz_cpp` makes `Allocator`'s one word, the vtable kept as
//! the implementation's first member (D-0103); the prototype leaves that out.
//!
//! A table's slot takes the object as `void*`; it holds a small function that passes it on
//! to the implementation as the pointer it takes, since calling a function through a
//! pointer of another type is undefined in C.

use std::fmt::Write;

use dz_check::ItemSig;
use dz_hir::ty::Ty;
use dz_resolve::{SymbolId, SymbolKind};

use crate::types::sanitize;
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

    /// The C type of trait `sym`'s handle, `<Trait>__dyn`, and its table's, defined once.
    pub fn dyn_type(&mut self, sym: SymbolId) -> String {
        let base = self.mangle(&Ty::Named { sym, args: Vec::new() });
        let name = format!("{base}__dyn");
        if self.types.declared.contains(&name) {
            return name;
        }
        self.types.declared.insert(name.clone());
        let vt = format!("{base}__vtable");
        let _ = writeln!(self.types.forward, "typedef struct {vt} {vt};");
        let _ = writeln!(
            self.types.forward,
            "typedef struct {name} {{ void* data; const {vt}* vt; }} {name};"
        );
        // The size and alignment of the type the object was made as, for `dyn_sizeof` and
        // `dyn_alignof` (D-0104).
        let mut def = format!("struct {vt} {{\n    size_t dz_size;\n    size_t dz_align;\n");
        for (m, sig) in self.trait_slots(sym) {
            let (ret, params) = self.slot_signature(&sig);
            let mut all = vec!["void* self".to_owned()];
            all.extend(params.iter().enumerate().map(|(i, p)| format!("{p} a{i}")));
            let _ = writeln!(def, "    {ret} (*{})({});", sanitize(&m), all.join(", "));
        }
        def.push_str("    char unused;\n};\n");
        // The table holds function pointers only, so it can be defined after every type.
        self.types.late.push_str(&def);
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
            let by_ref = body.as_ref().map_or(true, crate::lower::self_behind_pointer);
            let (ret, params) = self.slot_signature(&sig);
            let thunk = format!("{name}__{}", sanitize(&m));
            let c = self.c_ty(concrete);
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
            slots.push(format!(".{} = {thunk}", sanitize(&m)));
        }
        let vt = format!("{tname}__vtable");
        let c = self.c_ty(concrete);
        let mut fields =
            vec![format!(".dz_size = sizeof({c})"), format!(".dz_align = _Alignof({c})")];
        fields.extend(slots);
        let _ =
            writeln!(self.vtable_defs, "static const {vt} {name} = {{ {} }};", fields.join(", "));
        name
    }
}
