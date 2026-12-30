//! `virtual` methods (spec §7.3, 18.32), T-0341: a struct with one, its own or a base's, is
//! polymorphic, and carries a pointer to its type's table, `dz_vt`.
//!
//! The pointer sits where the first polymorphic struct of the chain begins its own fields,
//! after those it inherits. Every struct below that one in the chain begins with the same
//! fields in the same order, so the pointer is at the same place in each, and a `&Base`
//! read through a `Derived*` finds it.
//!
//! A table begins as `dz_ptable_head` does (size, alignment, the exact type's drop), then
//! holds one slot per `virtual` method, the root's first. A derived type's table begins
//! with its base's slots, in the same order, so a call through a `&Base` reads its slot by
//! the base's table type. As for trait objects (`dyns.rs`), a slot takes the object as
//! `void*` and holds a small function that passes it on as the pointer the method takes.

use std::collections::HashMap;
use std::fmt::Write;

use dz_ast::Dispatch;
use dz_hir::ty::Ty;
use dz_hir::BodyOwner;
use dz_resolve::SymbolId;

use crate::names;
use crate::Gen;

impl Gen<'_> {
    /// Does struct `sym`, or a base of it, declare a `virtual` method?
    pub fn is_poly(&self, sym: SymbolId) -> bool {
        self.table.struct_sig(sym).is_some_and(|s| s.polymorphic)
    }

    /// Where `dz_vt` goes among `sym`'s fields: before the own fields of the first
    /// polymorphic struct in its chain.
    pub fn table_field_at(&self, sym: SymbolId) -> Option<usize> {
        if !self.is_poly(sym) {
            return None;
        }
        let chain = self.table.with_bases(sym);
        let first = chain.iter().rev().find(|s| self.is_poly(**s))?;
        self.table.struct_sig(*first).map(|s| s.inherited)
    }

    /// The `virtual` methods a `&sym` can be called through, the root's first: the struct
    /// that declares each, and its key.
    pub fn poly_slots(&self, sym: SymbolId) -> Vec<(SymbolId, String)> {
        let mut out = Vec::new();
        for s in self.table.with_bases(sym).into_iter().rev() {
            let Some(sig) = self.table.struct_sig(s) else { continue };
            for k in &sig.method_keys {
                if sig.methods.get(k).is_some_and(|m| m.dispatch == Dispatch::Virtual) {
                    out.push((s, k.clone()));
                }
            }
        }
        out
    }

    /// A slot's return type and its parameters' types, the receiver left out, as `sym` at
    /// `args` sees the method `decl` declares.
    pub fn poly_slot_types(
        &self,
        sym: SymbolId,
        args: &[Ty],
        decl: SymbolId,
        key: &str,
    ) -> Option<(Ty, Vec<Ty>)> {
        let sig = self.table.struct_sig(decl)?.methods.get(key)?.clone();
        let dargs = self.table.args_as(sym, args, decl);
        let map: HashMap<u32, Ty> =
            self.table.type_params(decl).iter().map(|p| p.param.id).zip(dargs.clone()).collect();
        let self_ty = Ty::Named { sym: decl, args: dargs };
        let ret = self.table.subst_with(&sig.ret, &map, Some(&self_ty));
        let ret = if sig.fallible { Ty::Fallible(ret.into()) } else { ret };
        let params =
            sig.params.iter().map(|p| self.table.subst_with(&p.ty, &map, Some(&self_ty))).collect();
        Some((ret, params))
    }

    fn poly_slot_sig(
        &mut self,
        sym: SymbolId,
        args: &[Ty],
        decl: SymbolId,
        key: &str,
    ) -> (String, Vec<String>) {
        let (ret, params) =
            self.poly_slot_types(sym, args, decl, key).unwrap_or((Ty::Void, vec![]));
        let mut params: Vec<String> = params.iter().map(|p| self.c_ty(p)).collect();
        // Where its result goes (spec §14.6), as a trait object's slot.
        if self.passes_result(&ret) {
            let a = self.allocator_ptr();
            params.push(self.c_ty(&a));
        }
        let ret = self.c_ty(&ret);
        (ret, params)
    }

    /// The C type of `sym` at `args`'s table, `<T>__ptable`, defined once.
    pub fn poly_table_type(&mut self, sym: SymbolId, args: &[Ty]) -> String {
        let t = Ty::Named { sym, args: args.to_vec() };
        let name = format!("{}__ptable", self.mangle(&t));
        if !self.types.declared.insert(name.clone()) {
            return name;
        }
        self.types.entry(&name).forward = Some(format!("typedef struct {name} {name};"));
        let mut def = format!(
            "struct {name} {{\n    size_t dz_size;\n    size_t dz_align;\n    void (*dz_drop)(void* self);\n"
        );
        // There whether it has one or not: a `Reload` written while the program runs changes no table.
        if self.ws.hot {
            def.push_str("    void (*dz_reload)(void* self);\n");
        }
        for (decl, key) in self.poly_slots(sym) {
            let (ret, params) = self.poly_slot_sig(sym, args, decl, &key);
            let mut all = vec!["void* self".to_owned()];
            all.extend(params.iter().enumerate().map(|(i, p)| format!("{p} a{i}")));
            let _ = writeln!(def, "    {ret} (*{})({});", names::field(&key), all.join(", "));
        }
        def.push_str("};\n");
        // Function pointers only, so it can be defined after every type.
        let entry = self.types.entry(&name);
        entry.def = def;
        entry.late = true;
        name
    }

    /// The table of `sym` at `args` itself, `dz_pt__<T>`, defined once: each slot the
    /// nearest body in its chain, a body-less `virtual` left empty.
    pub fn poly_table(&mut self, sym: SymbolId, args: &[Ty]) -> String {
        let t = Ty::Named { sym, args: args.to_vec() };
        let m = self.mangle(&t);
        let name = format!("dz_pt__{m}");
        if !self.helpers.insert(name.clone()) {
            return name;
        }
        let tt = self.poly_table_type(sym, args);
        let c = self.c_ty(&t);
        let mut fields =
            vec![format!(".dz_size = sizeof({c})"), format!(".dz_align = _Alignof({c})")];
        let runs = [("drop", self.exact_drop_glue(&t)), ("reload", self.exact_reload_glue(&t))];
        for (what, g) in runs {
            let Some(g) = g else { continue };
            let thunk = format!("{name}__{what}");
            let _ = writeln!(self.helper_protos, "static void {thunk}(void* self);");
            let _ = write!(
                self.helper_defs,
                "static void {thunk}(void* self) {{\n    {g}(({c}*)self);\n}}\n\n"
            );
            fields.push(format!(".dz_{what} = {thunk}"));
        }
        for (decl, key) in self.poly_slots(sym) {
            let imp = self.table.with_bases(sym).into_iter().find(|s| {
                self.table
                    .struct_sig(*s)
                    .and_then(|x| x.methods.get(&key))
                    .is_some_and(|f| f.has_body)
            });
            let Some(imp) = imp else { continue };
            let iargs = self.table.args_as(sym, args, imp);
            let member = BodyOwner::Method { owner: imp, name: key.clone() };
            let Some(f) = self.member_name(imp, &iargs, &member, &names::method(&key)) else {
                self.unsupported(format!("the body of `virtual` method `{key}`"));
                continue;
            };
            let body = self.requested_body(&f);
            let by_ref = body.as_deref().is_none_or(crate::lower::self_behind_pointer);
            let (ret, params) = self.poly_slot_sig(sym, args, decl, &key);
            let ic = self.c_ty(&Ty::Named { sym: imp, args: iargs });
            let thunk = format!("{name}__{}", names::method(&key));
            let mut list = vec!["void* self".to_owned()];
            list.extend(params.iter().enumerate().map(|(i, p)| format!("{p} a{i}")));
            let recv = if by_ref { format!("({ic}*)self") } else { format!("*({ic}*)self") };
            let mut call = vec![recv];
            let passes = self
                .poly_slot_types(sym, args, decl, &key)
                .is_some_and(|(r, _)| self.passes_result(&r));
            let (forwarded, unused) = self.forwarded_args(&f, params.len(), passes);
            call.extend(forwarded);
            let ret_kw = if ret == "void" { "" } else { "return " };
            let _ = writeln!(self.helper_protos, "static {ret} {thunk}({});", list.join(", "));
            let _ = write!(
                self.helper_defs,
                "static {ret} {thunk}({}) {{\n    {unused}{ret_kw}{f}({});\n}}\n\n",
                list.join(", "),
                call.join(", ")
            );
            fields.push(format!(".{} = {thunk}", names::field(&key)));
        }
        // One that is swapped is written over with the new code's (`hot.rs`).
        let constant = if self.ws.hot { "" } else { "const " };
        let _ = writeln!(
            self.vtable_defs,
            "static {constant}{tt} {name} = {{ {} }};",
            fields.join(", ")
        );
        self.hot_table(&name, &tt, sym, &t);
        name
    }
}
