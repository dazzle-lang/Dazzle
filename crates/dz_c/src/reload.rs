//! What runs once new code has taken the place of the old (`dz dev`, spec §17.6, T-1582): `Reload` for
//! everything the program's statics and its state hold, written for each type as its drop is
//! (`glue.rs`), in the other direction. A value's parts go first, first to last, and then itself.

use std::fmt::Write;

use dz_check::ItemSig;
use dz_hir::ty::Ty;

use crate::types::field_name;
use crate::Gen;

impl Gen<'_> {
    /// The function that reloads the `t` a pointer points at; `None` where there is nothing to.
    pub(crate) fn reload_glue(&mut self, t: &Ty) -> Option<String> {
        if !self.table.holds_reload(t) {
            return None;
        }
        if let Ty::Named { sym, .. } = t {
            if self.is_poly(*sym) {
                return Some(self.poly_reload_glue(t));
            }
        }
        self.make_reload_glue(t, "dz_reload__")
    }

    /// That of exactly a `t`, whatever its table says: what the table holds.
    pub(crate) fn exact_reload_glue(&mut self, t: &Ty) -> Option<String> {
        if !self.table.holds_reload(t) {
            return None;
        }
        self.make_reload_glue(t, "dz_reloadx__")
    }

    /// As the type it was made as, which its table knows (`dz_ptable_reload`).
    fn poly_reload_glue(&mut self, t: &Ty) -> String {
        let name = format!("dz_reload__{}", self.mangle(t));
        if self.helpers.insert(name.clone()) {
            let c = self.c_ty(t);
            let _ = writeln!(self.helper_protos, "static void {name}({c}* v);");
            let _ = write!(
                self.helper_defs,
                "static void {name}({c}* v) {{\n    const dz_ptable_reload* t = \
                 (const dz_ptable_reload*)v->dz_vt;\n    if (t != NULL && t->dz_reload != NULL) \
                 {{ t->dz_reload(v); }}\n}}\n\n"
            );
        }
        name
    }

    fn make_reload_glue(&mut self, t: &Ty, prefix: &str) -> Option<String> {
        let name = format!("{prefix}{}", self.mangle(t));
        if !self.helpers.insert(name.clone()) {
            return Some(name);
        }
        let c = self.c_ty(t);
        let _ = writeln!(self.helper_protos, "static void {name}({c}* v);");
        let mut body = String::new();
        match t {
            Ty::Named { sym, args } => {
                if let Some(f) = self.reload_fn(0, *sym, args) {
                    let _ = writeln!(body, "    {f}(v);");
                } else {
                    self.reload_parts(*sym, args, &mut body);
                }
            }
            Ty::Optional(inner) => {
                if let Some(g) = self.reload_glue(inner) {
                    let _ = writeln!(body, "    if (v->has) {{ {g}(&v->value); }}");
                }
            }
            Ty::Fallible(inner) => {
                if let Some(g) = self.reload_glue(inner) {
                    let _ = writeln!(body, "    if (v->ok) {{ {g}(&v->value); }}");
                }
            }
            Ty::Tuple(ts) => {
                for (i, t) in ts.iter().enumerate() {
                    if let Some(g) = self.reload_glue(t) {
                        let _ = writeln!(body, "    {g}(&v->v{i});");
                    }
                }
            }
            Ty::Array { len, elem } => {
                if let Some(g) = self.reload_glue(elem) {
                    let _ = writeln!(
                        body,
                        "    for (size_t i = 0; i < {len}; ++i) {{ {g}(&v->v[i]); }}"
                    );
                }
            }
            _ => {}
        }
        let _ =
            write!(self.helper_defs, "static void {name}({c}* v) {{\n    (void)v;\n{body}}}\n\n");
        Some(name)
    }

    /// The function of the `i`th of `TypeTable::reload_traits` that `sym` at `args` has itself.
    fn reload_fn(&mut self, i: usize, sym: dz_resolve::SymbolId, args: &[Ty]) -> Option<String> {
        let (at, map) = self.table.reload_impl(i, sym, args)?;
        let (_, method) = self.table.reload_traits()?[i];
        self.impl_fn_name(at, &map, method, &[])
    }

    /// What a struct, a union or an enum holds, and then itself.
    fn reload_parts(&mut self, sym: dz_resolve::SymbolId, args: &[Ty], body: &mut String) {
        match self.table.get(sym) {
            Some(ItemSig::Struct(s)) => {
                let fields = self.table.field_types(sym, args, &s.fields);
                let names: Vec<String> = s.fields.iter().map(field_name).collect();
                // A base's fields are the first of its derived type's, and it is reloaded before what
                // was added to it.
                let mut bases = self.table.with_bases(sym);
                bases.reverse();
                let mut start = 0;
                for (i, x) in bases.iter().enumerate() {
                    let end = match bases.get(i + 1) {
                        Some(next) => self.table.struct_sig(*next).map_or(0, |s| s.inherited),
                        None => fields.len(),
                    };
                    for f in start..end.min(fields.len()) {
                        if let Some(g) = self.reload_glue(&fields[f]) {
                            let _ = writeln!(body, "    {g}(&v->{});", names[f]);
                        }
                    }
                    start = end;
                    let xargs = self.table.args_as(sym, args, *x);
                    if let Some(f) = self.reload_fn(1, *x, &xargs) {
                        let xc = self.c_ty(&Ty::Named { sym: *x, args: xargs });
                        let _ = writeln!(body, "    {f}(({xc}*)v);");
                    }
                }
                return;
            }
            Some(ItemSig::Union { variants, .. }) => {
                let variants = variants.clone();
                let mut cases = String::new();
                for (i, var) in variants.iter().enumerate() {
                    let tys = self.table.payload_types(sym, args, var);
                    let mut case = String::new();
                    for (f, ft) in var.fields.iter().zip(&tys) {
                        if let Some(g) = self.reload_glue(ft) {
                            let _ = writeln!(case, "        {g}(&v->u.v{i}.{});", field_name(f));
                        }
                    }
                    if let Some(g) = var.carries.and_then(|c| self.reload_glue(&Ty::plain(c))) {
                        let _ = writeln!(case, "        {g}(&v->u.v{i});");
                    }
                    if !case.is_empty() {
                        let _ = write!(cases, "    case {i}:\n{case}        break;\n");
                    }
                }
                if !cases.is_empty() {
                    let _ = write!(
                        body,
                        "    switch (v->tag) {{\n{cases}    default: break;\n    }}\n"
                    );
                }
            }
            _ => {}
        }
        if let Some(f) = self.reload_fn(1, sym, args) {
            let _ = writeln!(body, "    {f}(v);");
        }
    }
}
