//! What C++ wrote for the C++ backend from a type alone, written per type here (T-0338): how a
//! value is dropped, and what a value is at its default (spec §6.5, §7.1).

use std::collections::HashMap;
use std::fmt::Write;

use dz_check::ItemSig;
use dz_hir::ty::{FloatTy, IntTy, Ty};
use dz_hir::{Body, BodyOwner, ExprId, ExprKind};
use dz_resolve::SymbolId;

use crate::ir::Expr;
use crate::names;
use crate::types::field_name;
use crate::{BodyRef, Gen};

impl<'a> Gen<'a> {
    /// The function that drops a `t` through a pointer to it, made the first time it is
    /// needed; `None` for a type with nothing to drop.
    pub fn drop_glue(&mut self, t: &Ty) -> Option<String> {
        // A polymorphic struct is dropped as the type it was made as, which its table
        // knows: a `^Base` may hold a `Derived` with more to drop (spec §7.3).
        if let Ty::Named { sym, args } = t {
            if self.is_poly(*sym) {
                return Some(self.poly_drop_glue(*sym, args));
            }
        }
        self.make_drop_glue(t, "dz_drop__")
    }

    /// The drop of exactly a `t`, whatever its table says: what a polymorphic type's table
    /// holds.
    pub fn exact_drop_glue(&mut self, t: &Ty) -> Option<String> {
        self.make_drop_glue(t, "dz_dropx__")
    }

    /// `move_out(x)` of an aggregate: its value as a function returns it, as the C++
    /// output's `move_out` does. Read as `T held = *p`, clang kept a moved-out value in a
    /// stack slot across the stores that followed (a C struct copy is a `memcpy` it would
    /// not take apart), so `List::swap` stored and reloaded each element: `astar`'s heap
    /// ran 4% more cycles on clang. Returned, the value is in registers.
    pub fn move_out_fn(&mut self, t: &Ty) -> String {
        let name = format!("dz_move_out__{}", self.mangle(t));
        if self.helpers.insert(name.clone()) {
            let c = self.c_ty(t);
            let _ = writeln!(self.helper_protos, "static {c} {name}({c}* v);");
            let body = match self.own_table("r", t) {
                Some(set) => format!("    {c} r = *v;\n{set}    return r;\n"),
                None => "    return *v;\n".to_owned(),
            };
            let _ = write!(self.helper_defs, "static {c} {name}({c}* v) {{\n{body}}}\n\n");
        }
        name
    }

    /// Gives `v`, a `t` just read through a pointer, the table of `t` itself, where `t` has
    /// `virtual` methods: a `&Base` may refer to a derived struct, and a copy of its base part
    /// that kept the derived table ran the derived type's methods and drop on a value too
    /// small for them (T-0807).
    fn own_table(&mut self, v: &str, t: &Ty) -> Option<String> {
        let Ty::Named { sym, args } = t else { return None };
        let poly = self.is_poly(*sym);
        poly.then(|| format!("    {v}.dz_vt = &{};\n", self.poly_table(*sym, args)))
    }

    /// The function that stores a `t` where a reference or a pointer says, for a struct that
    /// others inherit: what is there may be one of them, so the fields of `t` are written and
    /// nothing else (spec §7.3, D-0191). Its last bytes may be padding that the derived struct
    /// keeps a field in, and its table is the derived struct's. `None` for any other type,
    /// which a plain assignment stores (T-0807).
    pub fn base_store_fn(&mut self, t: &Ty) -> Option<String> {
        let Ty::Named { sym, .. } = t else { return None };
        let s = self.table.struct_sig(*sym)?.clone();
        if s.is_union || !self.inherited_from(*sym) || self.wrapped(*sym).is_some() {
            return None;
        }
        let name = format!("dz_store__{}", self.mangle(t));
        if self.helpers.insert(name.clone()) {
            let c = self.c_ty(t);
            let mut body = String::new();
            let Ty::Named { args, .. } = t else { return None };
            let tys = self.table.field_types(*sym, args, &s.fields);
            for (f, ft) in s.fields.iter().zip(&tys) {
                let (f, fc) = (field_name(f), self.c_ty(ft));
                let put = self.put_text(&fc, &format!("to->{f}"), &format!("v.{f}"));
                let _ = writeln!(body, "    {put};");
            }
            let _ = writeln!(self.helper_protos, "static void {name}({c}* to, {c} v);");
            let _ = write!(
                self.helper_defs,
                "static void {name}({c}* to, {c} v) {{\n    (void)to;\n    (void)v;\n{body}}}\n\n"
            );
        }
        Some(name)
    }

    fn poly_drop_glue(&mut self, sym: SymbolId, args: &[Ty]) -> String {
        let t = Ty::Named { sym, args: args.to_vec() };
        let name = format!("dz_drop__{}", self.mangle(&t));
        if self.helpers.insert(name.clone()) {
            let c = self.c_ty(&t);
            let _ = writeln!(self.helper_protos, "static void {name}({c}* v);");
            let _ = write!(
                self.helper_defs,
                "static void {name}({c}* v) {{\n    const dz_ptable_head* t = (const dz_ptable_head*)v->dz_vt;\n    if (t != NULL && t->dz_drop != NULL) {{ t->dz_drop(v); }}\n}}\n\n"
            );
        }
        name
    }

    fn make_drop_glue(&mut self, t: &Ty, prefix: &str) -> Option<String> {
        if !self.table.needs_drop(t) {
            return None;
        }
        let m = self.mangle(t);
        let name = format!("{prefix}{m}");
        if !self.helpers.insert(name.clone()) {
            return Some(name);
        }
        if self.drop_is_std_only(t) {
            self.silent_drops.insert(name.clone());
        }
        let c = self.c_ty(t);
        let _ = writeln!(self.helper_protos, "static void {name}({c}* v);");
        let mut body = String::new();
        match t {
            // A C++ class's destructor destroys what it holds, through its wrapper (T-0352).
            Ty::Named { sym, .. } if self.wrapped(*sym).is_some() => {
                if let Some(f) = self.wrapper_drop(*sym) {
                    let _ = writeln!(body, "    {f}(v);");
                }
            }
            Ty::Named { sym, args } => match self.table.get(*sym) {
                Some(ItemSig::Struct(s)) => {
                    let fields = self.table.field_types(*sym, args, &s.fields);
                    let names: Vec<String> = s.fields.iter().map(field_name).collect();
                    // The type's own `drop` first, then its own fields, last declared first,
                    // then the same for each base, nearest first, as a C++ destructor, its
                    // members' and its bases' run (spec §6.5, §7.3). A base's fields are the
                    // first of its derived type's, in the same order.
                    let mut end = fields.len();
                    for x in self.table.with_bases(*sym) {
                        let xargs = self.table.args_as(*sym, args, x);
                        let start = self.table.struct_sig(x).map_or(0, |s| s.inherited).min(end);
                        if let Some(f) = self.user_drop(x, &xargs) {
                            if x == *sym {
                                let _ = writeln!(body, "    {f}(v);");
                            } else {
                                let xc = self.c_ty(&Ty::Named { sym: x, args: xargs });
                                let _ = writeln!(body, "    {f}(({xc}*)v);");
                            }
                        }
                        let arenas = self.arena_fields(x);
                        for i in (start..end).rev() {
                            if let Some(g) = self.drop_glue(&fields[i]) {
                                let _ = writeln!(body, "    {g}(&v->{});", names[i]);
                            }
                            // Its owner arena, after the elements, which free into it.
                            if arenas.iter().any(|(k, _)| *k == i) && self.arena_fns().is_some() {
                                let slot = crate::arena_slot(&names[i]);
                                let _ = writeln!(body, "    dz_arena_unmake(v->{slot});");
                            }
                        }
                        end = start;
                    }
                }
                Some(ItemSig::Union { variants, .. }) => {
                    let variants = variants.clone();
                    body.push_str("    switch (v->tag) {\n");
                    for (i, var) in variants.iter().enumerate() {
                        let tys = self.table.payload_types(*sym, args, var);
                        let mut case = String::new();
                        if let Some(g) = var.carries.and_then(|c| self.drop_glue(&Ty::plain(c))) {
                            let _ = writeln!(case, "        {g}(&v->u.v{i});");
                        }
                        for (f, ft) in var.fields.iter().zip(&tys).rev() {
                            if let Some(g) = self.drop_glue(ft) {
                                let _ =
                                    writeln!(case, "        {g}(&v->u.v{i}.{});", field_name(f));
                            }
                        }
                        if !case.is_empty() {
                            let _ = write!(body, "    case {i}:\n{case}        break;\n");
                        }
                    }
                    body.push_str("    default: break;\n    }\n");
                }
                _ => self.unsupported(format!("dropping a {m}")),
            },
            Ty::Optional(inner) => {
                if let Some(g) = self.drop_glue(inner) {
                    let _ = writeln!(body, "    if (v->has) {{ {g}(&v->value); }}");
                }
            }
            // Held only by a `parallel` block's call until the `let` after it reads it: the
            // value if it succeeded (T-0267). An `Error` owns nothing.
            Ty::Fallible(inner) => {
                if let Some(g) = self.drop_glue(inner) {
                    let _ = writeln!(body, "    if (v->ok) {{ {g}(&v->value); }}");
                }
            }
            Ty::Tuple(ts) => {
                for (i, t) in ts.iter().enumerate().rev() {
                    if let Some(g) = self.drop_glue(t) {
                        let _ = writeln!(body, "    {g}(&v->v{i});");
                    }
                }
            }
            Ty::Array { len, elem } => {
                if let Some(g) = self.drop_glue(elem) {
                    let _ = writeln!(
                        body,
                        "    for (size_t i = {len}; i > 0; --i) {{ {g}(&v->v[i - 1]); }}"
                    );
                }
            }
            _ => self.unsupported(format!("dropping a {m}")),
        }
        // A small value is zeroed after its drop, a large one is left raw (spec §14.3, as a
        // C++ destructor leaves it). Zeroing `Formatter`'s 600 bytes cost a `memset` at every
        // `println!`; leaving `expr`'s tokens raw made it 8% slower, by cycles, with a fifth
        // more store-forwarding failures, since a token's few wide stores of zero are what
        // the next wide copy of it reads (T-0341). Nothing reads a dropped value either way.
        let zero = if self.approx_size(t) <= crate::lower::LARGE_RETURN {
            "    memset(v, 0, sizeof *v);\n"
        } else {
            ""
        };
        let (enter, exit) = self.time_drop(t, self.silent_drops.contains(&name));
        let _ = write!(
            self.helper_defs,
            "static void {name}({c}* v) {{\n{enter}{body}{zero}{exit}}}\n\n"
        );
        Some(name)
    }

    /// What a profiled build puts around the drop of a `t` (T-0515), nothing in any other: a
    /// struct's or a union's is timed as its type's. An optional's, a tuple's or an array's is
    /// what is in it, and so is told as that. Neither is a `MutexGuard`'s, `std`'s one view with
    /// a drop, which gives a lock back and frees nothing: timed, it would cost more than the
    /// lock; nor is a `ZoneGuard`'s, `#profile`'s own. The site is `static` in the function, which
    /// keeps the function in one file (`split_helpers`).
    ///
    /// `silent`: `std`'s code alone runs, and on a value moved from does nothing, so a drop of
    /// zeros is not counted. One of the program's own never runs on such a value (§6.5).
    fn time_drop(&self, t: &Ty, silent: bool) -> (String, &'static str) {
        let Ty::Named { sym, .. } = t else { return Default::default() };
        let at = self.res.symbol(*sym);
        if self.profile.is_none()
            || at.module == self.res.prelude
                && (self.table.is_view_struct(*sym) || at.name == "ZoneGuard")
        {
            return Default::default();
        }
        let (file, line) = self.map.try_get(at.file).map_or_else(Default::default, |f| {
            let path = f.path().display().to_string().replace('\\', "/");
            (path, f.location(at.span.start as usize).line)
        });
        let site = format!(
            "    static dz_prof_site dz_pd = {{\"{}\", \"{}\", {line}, 0}};\n",
            crate::c_string_text(&self.profile_type(t)),
            crate::c_string_text(&file),
        );
        if silent {
            let when = "    const bool dz_pt = !dz_prof_all_zero(v, sizeof *v);\n    \
                        if (dz_pt) { dz_prof_drop_enter(&dz_pd); }\n";
            (site + when, "    if (dz_pt) { dz_prof_drop_exit(); }\n")
        } else {
            (site + "    dz_prof_drop_enter(&dz_pd);\n", "    dz_prof_drop_exit();\n")
        }
    }

    /// What the profiler's report calls a type: by its path, as a function is, and its
    /// arguments, `std::List<game::Enemy>`.
    fn profile_type(&self, t: &Ty) -> String {
        match t {
            Ty::Named { sym, args } => {
                let s = self.res.symbol(*sym);
                let path = format!("{}::{}", self.ws.module(s.module).name, s.name);
                if args.is_empty() {
                    return path;
                }
                let args: Vec<String> = args.iter().map(|a| self.profile_type(a)).collect();
                format!("{path}<{}>", args.join(", "))
            }
            Ty::Optional(inner) if matches!(**inner, Ty::Named { .. }) => {
                format!("{}?", self.profile_type(inner))
            }
            Ty::Array { len, elem } => format!("[{len}]{}", self.profile_type(elem)),
            Ty::Tuple(ts) => {
                let ts: Vec<String> = ts.iter().map(|t| self.profile_type(t)).collect();
                format!("({})", ts.join(", "))
            }
            _ => dz_check::type_name(self.res, t),
        }
    }

    /// The C type of the flag of a `T?` (spec §9.3). Before a struct, a tuple or a union with
    /// something in it to align to four bytes it is as wide as what follows it, in room that
    /// was padding: as a byte, clang wrote it and its padding apart, read all of it back at
    /// once, and the processor had to wait for the three stores (T-0437). A number's stays a
    /// `bool`: it comes back in a register.
    pub fn flag_type(&self, value: &Ty) -> &'static str {
        fn wide(g: &Gen<'_>, t: &Ty, depth: usize) -> bool {
            match t {
                Ty::Char | Ty::Float(_) => true,
                Ty::Int(i) => !matches!(i, IntTy::I8 | IntTy::U8 | IntTy::I16 | IntTy::U16),
                Ty::Str | Ty::ConstStr | Ty::Slice { .. } | Ty::ConstSlice(_) => true,
                Ty::Array { elem, .. } => wide(g, elem, depth),
                Ty::Tuple(ts) => ts.iter().any(|t| wide(g, t, depth)),
                Ty::Named { sym, args } if depth < 8 => match g.table.get(*sym) {
                    Some(ItemSig::Struct(s)) => {
                        let fields = g.table.field_types(*sym, args, &s.fields);
                        fields.iter().any(|t| wide(g, t, depth + 1))
                    }
                    // Its tag is an `uint32_t`.
                    Some(ItemSig::Union { .. }) => true,
                    _ => false,
                },
                _ => false,
            }
        }
        let holds = matches!(value, Ty::Named { .. } | Ty::Tuple(_));
        if holds && wide(self, value, 0) {
            "uint32_t"
        } else {
            "bool"
        }
    }

    /// About how many bytes a `t` takes, padding left out: enough to tell a value a function
    /// is better off returning through its caller's pointer (`lower::out_kind`) from one
    /// that comes back in registers. A type reached again through a pointer counts as one.
    pub fn approx_size(&self, t: &Ty) -> u64 {
        fn go(g: &Gen<'_>, t: &Ty, depth: usize) -> u64 {
            if depth > 8 {
                return 8;
            }
            let all = |ts: &[Ty]| ts.iter().map(|t| go(g, t, depth + 1)).sum::<u64>();
            match t {
                Ty::Void | Ty::Never => 0,
                Ty::Bool => 1,
                Ty::Char => 4,
                Ty::Int(i) => match i {
                    IntTy::I8 | IntTy::U8 => 1,
                    IntTy::I16 | IntTy::U16 => 2,
                    IntTy::I32 | IntTy::U32 => 4,
                    _ => 8,
                },
                Ty::Float(FloatTy::F32) => 4,
                Ty::Str | Ty::ConstStr | Ty::Slice { .. } | Ty::ConstSlice(_) => 16,
                Ty::Optional(i) => go(g, i, depth + 1) + 1,
                Ty::Fallible(i) => go(g, i, depth + 1) + 48,
                Ty::Array { len, elem } => len.saturating_mul(go(g, elem, depth + 1)),
                Ty::Tuple(ts) => all(ts),
                Ty::Named { sym, args } if g.trait_object(t).is_none() => match g.table.get(*sym) {
                    Some(ItemSig::Struct(s)) => all(&g.table.field_types(*sym, args, &s.fields)),
                    Some(ItemSig::Union { variants, .. }) => {
                        4 + variants
                            .iter()
                            .map(|v| {
                                v.carries.map_or(0, |c| go(g, &Ty::plain(c), depth + 1))
                                    + all(&g.table.payload_types(*sym, args, v))
                            })
                            .max()
                            .unwrap_or(0)
                    }
                    _ => 8,
                },
                Ty::Named { .. } => 16,
                _ => 8,
            }
        }
        go(self, t, 0)
    }

    /// The parts a `t`'s drop drops, in the order it drops them, where that is all it does:
    /// each part's index, its C member's name and its type. A struct qualifies when no
    /// `drop` of its own runs, in it or a base, and it is neither polymorphic, a C++ class,
    /// nor the owner of an arena; and a tuple. `None` for anything else, whose drop is only
    /// ever called whole. This is how a value with a field moved out of it is dropped: part
    /// by part, the moved one left out (spec §6.5, T-0618).
    pub fn drop_order(&mut self, t: &Ty) -> Option<Vec<(usize, String, Ty)>> {
        match t {
            Ty::Named { sym, args } => {
                if self.is_poly(*sym) || self.wrapped(*sym).is_some() {
                    return None;
                }
                let Some(ItemSig::Struct(s)) = self.table.get(*sym) else { return None };
                if s.cpp_owned {
                    return None;
                }
                let fields = self.table.field_types(*sym, args, &s.fields);
                let names: Vec<String> = s.fields.iter().map(field_name).collect();
                let mut out = Vec::new();
                let mut end = fields.len();
                // In `make_drop_glue`'s order: its own fields, last declared first, then each
                // base's, nearest first.
                for x in self.table.with_bases(*sym) {
                    let own_drop = self.hir.find(&BodyOwner::Drop(x)).is_some()
                        || self.table.drop_impl(x).is_some();
                    if own_drop || !self.arena_fields(x).is_empty() {
                        return None;
                    }
                    let start = self.table.struct_sig(x).map_or(0, |s| s.inherited).min(end);
                    for i in (start..end).rev() {
                        out.push((i, names[i].clone(), fields[i].clone()));
                    }
                    end = start;
                }
                Some(out)
            }
            Ty::Tuple(ts) => Some(
                ts.iter().enumerate().rev().map(|(i, t)| (i, format!("v{i}"), t.clone())).collect(),
            ),
            _ => None,
        }
    }

    /// Whether dropping a `t` runs none of the program's own code: every `drop` in it is
    /// `std`'s, which on a reset value frees nothing and says nothing (spec §6.4). A trait
    /// object owned may be anything, so it is not; one pointed to is never dropped, as
    /// `String`'s and `List`'s `^mut Allocator`, whose `free` their drop calls only for what
    /// they hold, nothing on a reset value.
    pub fn drop_is_std_only(&self, t: &Ty) -> bool {
        // A type met again inside itself, `Expr` through `Box<Expr>`, is the one already
        // being answered: what else it holds decides. The depth only stops a type that grows
        // as it nests, `Tree<T>` holding a `Tree<Box<T>>`.
        fn go(g: &Gen<'_>, t: &Ty, depth: usize, seen: &mut Vec<Ty>) -> bool {
            if depth > 32 {
                return false;
            }
            if matches!(t, Ty::OwnPtr { .. }) && g.trait_object(t).is_some() {
                return false;
            }
            if seen.contains(t) {
                return true;
            }
            seen.push(t.clone());
            let ok = named(g, t, depth, seen);
            seen.pop();
            ok
        }
        fn named(g: &Gen<'_>, t: &Ty, depth: usize, seen: &mut Vec<Ty>) -> bool {
            match t {
                Ty::Named { sym, args } => {
                    // A base's `drop` runs on a derived value too (spec §7.3), so it counts as
                    // the type's own: `struct Sub : Plain` with nothing of its own, moved,
                    // still runs `Plain`'s drop on the reset value (D-0143, T-0609).
                    let user_drop = g.table.with_bases(*sym).into_iter().any(|b| {
                        (g.hir.find(&BodyOwner::Drop(b)).is_some()
                            || g.table.drop_impl(b).is_some())
                            && g.res.symbol(b).module != g.res.prelude
                    });
                    if user_drop {
                        return false;
                    }
                    let fields_ok = match g.table.get(*sym) {
                        Some(ItemSig::Struct(s)) => g
                            .table
                            .field_types(*sym, args, &s.fields)
                            .iter()
                            .all(|f| go(g, f, depth + 1, seen)),
                        Some(ItemSig::Union { variants, .. }) => variants.iter().all(|v| {
                            v.carries.is_none_or(|c| go(g, &Ty::plain(c), depth + 1, seen))
                                && g.table
                                    .payload_types(*sym, args, v)
                                    .iter()
                                    .all(|f| go(g, f, depth + 1, seen))
                        }),
                        _ => true,
                    };
                    // A container's elements are dropped by its own `drop`.
                    fields_ok && args.iter().all(|a| go(g, a, depth + 1, seen))
                }
                Ty::Optional(i) | Ty::OwnPtr { inner: i, .. } | Ty::Fallible(i) => {
                    go(g, i, depth + 1, seen)
                }
                Ty::Array { elem, .. } => go(g, elem, depth + 1, seen),
                Ty::Tuple(ts) => ts.iter().all(|x| go(g, x, depth + 1, seen)),
                _ => true,
            }
        }
        let name = match t {
            Ty::Named { sym, .. } => Some(*sym),
            _ => None,
        };
        let known = self.std_drops.borrow();
        if let Some((_, ok)) = known.get(&name).into_iter().flatten().find(|(of, _)| of == t) {
            return *ok;
        }
        drop(known);
        let ok = go(self, t, 0, &mut Vec::new());
        self.std_drops.borrow_mut().entry(name).or_default().push((t.clone(), ok));
        ok
    }

    /// The type's own `drop`, written in it or in an `impl Drop` (spec §6.5).
    fn user_drop(&mut self, sym: SymbolId, args: &[Ty]) -> Option<String> {
        let own = BodyOwner::Drop(sym);
        if let Some(f) = self.member_name(sym, args, &own, "drop") {
            return Some(f);
        }
        let imp = self.table.drop_impl(sym)?;
        let sig = &self.table.impls()[imp];
        // An `impl<T> Drop for Box<T>`: the implementation's parameters are the type's
        // arguments, in order.
        let map: HashMap<u32, Ty> =
            sig.generics.iter().map(|g| g.param.id).zip(args.iter().cloned()).collect();
        self.impl_fn_name(imp, &map, "drop", &[])
    }

    /// The type's own `impl Clone` body, as a function of `self` and `other`.
    fn user_copy(&mut self, sym: SymbolId, args: &[Ty]) -> Option<String> {
        let own = BodyOwner::Copy(sym);
        if let Some(f) = self.member_name(sym, args, &own, "copy") {
            return Some(f);
        }
        let imp = self.table.copy_impl(sym)?;
        let sig = &self.table.impls()[imp];
        let map: HashMap<u32, Ty> =
            sig.generics.iter().map(|g| g.param.id).zip(args.iter().cloned()).collect();
        self.impl_fn_name(imp, &map, "clone", &[])
    }

    /// The function that copies the `t` a pointer points at into a placement, its second
    /// parameter (spec §14.6, T-0140), as the C++ output's placed copy constructor: a type
    /// with a `copy` of its own runs it, which takes the placement; any other copies each
    /// field that keeps an allocator into it, and the rest as a plain copy does. `None`
    /// where a copy of `t` cannot be placed: it is the plain copy.
    pub fn placed_copy_glue(&mut self, t: &Ty) -> Option<String> {
        use dz_flow::placement::{placed_copy, placed_copy_kind, PlacedCopy};
        if self.placements.is_none() || !placed_copy(self.table, self.res, t) {
            return None;
        }
        let Ty::Named { sym, args } = t else { return None };
        let kind = placed_copy_kind(self.table, self.res, *sym)?;
        let name = format!("dz_pcopy__{}", self.mangle(t));
        if !self.helpers.insert(name.clone()) {
            return Some(name);
        }
        let c = self.c_ty(t);
        let alloc = self.allocator_ptr();
        let a = self.c_ty(&alloc);
        let _ = writeln!(self.helper_protos, "static {c} {name}({c}* src, {a} at);");
        let body = match kind {
            PlacedCopy::Written => match self.user_copy(*sym, args) {
                Some(f) if self.named_takes_result(&f) => {
                    let d = self.default_value(t);
                    format!("    {c} v = {};\n    {f}(&v, src, at);\n", d.text())
                }
                _ => {
                    let g = self.copy_glue(t).unwrap_or_default();
                    format!("    (void)at;\n    {c} v = {g}(src);\n")
                }
            },
            PlacedCopy::Memberwise => {
                let table = self.table;
                let s = table.struct_sig(*sym)?;
                let fields = self.table.field_types(*sym, args, &s.fields);
                let mut body = format!("    {c} v = *src;\n    (void)at;\n");
                body.push_str(&self.own_table("v", t).unwrap_or_default());
                for (f, ft) in s.fields.iter().zip(&fields) {
                    let f = field_name(f);
                    let copied = if let Some(g) = self.placed_copy_glue(ft) {
                        format!("{g}(&src->{f}, at)")
                    } else if let Some(g) = self.copy_glue(ft) {
                        format!("{g}(&src->{f})")
                    } else {
                        continue;
                    };
                    let put = self.store_text(ft, &format!("v.{f}"), &copied);
                    let _ = writeln!(body, "    {put};");
                }
                for (_, f) in self.arena_fields(*sym) {
                    let _ = writeln!(body, "    v.{} = NULL;", crate::arena_slot(&f));
                }
                body
            }
        };
        let _ = write!(
            self.helper_defs,
            "static {c} {name}({c}* src, {a} at) {{\n{body}    return v;\n}}\n\n"
        );
        Some(name)
    }

    /// The function that makes a copy of the `t` a pointer points at, made the first time
    /// it is needed; `None` for a type whose bytes are its copy. A type with an `impl Clone`
    /// is copied by running it on a value at its defaults, which is what C++'s copy
    /// constructor did; any other copies field by field (spec §6.3, §6.6).
    pub fn copy_glue(&mut self, t: &Ty) -> Option<String> {
        if self.table.trivially_copyable(t) {
            return None;
        }
        let m = self.mangle(t);
        let name = format!("dz_copy__{m}");
        if !self.helpers.insert(name.clone()) {
            return Some(name);
        }
        let c = self.c_ty(t);
        let _ = writeln!(self.helper_protos, "static {c} {name}({c}* src);");
        let mut body = format!("    {c} v = *src;\n");
        body.push_str(&self.own_table("v", t).unwrap_or_default());
        match t {
            Ty::Named { sym, args } => match self.table.get(*sym) {
                Some(ItemSig::Struct(s)) => {
                    let s = s.clone();
                    if s.copy.is_some() {
                        match self.user_copy(*sym, args) {
                            Some(f) => {
                                let d = self.default_value(t);
                                // A copy builds on the heap, as C++'s copy constructor
                                // did: a placed copy is the caller's (spec §14.6).
                                let heap = self.heap_arg(&f);
                                body =
                                    format!("    {c} v = {};\n    {f}(&v, src{heap});\n", d.text());
                            }
                            None => self.unsupported(format!("the `impl Clone` of {m}")),
                        }
                    } else {
                        let fields = self.table.field_types(*sym, args, &s.fields);
                        for (f, ft) in s.fields.iter().zip(&fields) {
                            if let Some(g) = self.copy_glue(ft) {
                                let f = field_name(f);
                                let copied = format!("{g}(&src->{f})");
                                let put = self.store_text(ft, &format!("v.{f}"), &copied);
                                let _ = writeln!(body, "    {put};");
                            }
                        }
                        // A copy starts with no owner arena: its elements are built
                        // elsewhere (T-0120).
                        for (_, f) in self.arena_fields(*sym) {
                            let _ = writeln!(body, "    v.{} = NULL;", crate::arena_slot(&f));
                        }
                    }
                }
                Some(ItemSig::Union { variants, .. }) => {
                    let variants = variants.clone();
                    body.push_str("    switch (src->tag) {\n");
                    for (i, var) in variants.iter().enumerate() {
                        let tys = self.table.payload_types(*sym, args, var);
                        let mut case = String::new();
                        let carried = var.carries.map(Ty::plain);
                        if let Some((ct, g)) =
                            carried.and_then(|ct| self.copy_glue(&ct).map(|g| (ct, g)))
                        {
                            let copied = format!("{g}(&src->u.v{i})");
                            let put = self.store_text(&ct, &format!("v.u.v{i}"), &copied);
                            let _ = writeln!(case, "        {put};");
                        }
                        for (f, ft) in var.fields.iter().zip(&tys) {
                            if let Some(g) = self.copy_glue(ft) {
                                let f = field_name(f);
                                let copied = format!("{g}(&src->u.v{i}.{f})");
                                let put = self.store_text(ft, &format!("v.u.v{i}.{f}"), &copied);
                                let _ = writeln!(case, "        {put};");
                            }
                        }
                        if !case.is_empty() {
                            let _ = write!(body, "    case {i}:\n{case}        break;\n");
                        }
                    }
                    body.push_str("    default: break;\n    }\n");
                }
                _ => self.unsupported(format!("copying a {m}")),
            },
            Ty::Optional(inner) => {
                if let Some(g) = self.copy_glue(inner) {
                    let put = self.store_text(inner, "v.value", &format!("{g}(&src->value)"));
                    let _ = writeln!(body, "    if (src->has) {{ {put}; }}");
                }
            }
            Ty::Tuple(ts) => {
                for (i, t) in ts.iter().enumerate() {
                    if let Some(g) = self.copy_glue(t) {
                        let copied = format!("{g}(&src->v{i})");
                        let put = self.store_text(t, &format!("v.v{i}"), &copied);
                        let _ = writeln!(body, "    {put};");
                    }
                }
            }
            Ty::Array { len, elem } => {
                if let Some(g) = self.copy_glue(elem) {
                    let put = self.store_text(elem, "v.v[i]", &format!("{g}(&src->v[i])"));
                    let _ = writeln!(body, "    for (size_t i = 0; i < {len}; ++i) {{ {put}; }}");
                }
            }
            _ => self.unsupported(format!("copying a {m}")),
        }
        let _ =
            write!(self.helper_defs, "static {c} {name}({c}* src) {{\n{body}    return v;\n}}\n\n");
        Some(name)
    }

    /// The value a `t` is at its default: what a `let x: T` with no initialiser holds, and
    /// a struct literal's field when it is left out (spec §7.1).
    pub fn default_value(&mut self, t: &Ty) -> Expr {
        match t {
            Ty::Bool => Expr::raw("false"),
            Ty::Int(_) | Ty::Char | Ty::Float(_) => Expr::raw("0"),
            Ty::Ptr { .. } | Ty::OwnPtr { .. } | Ty::RawCStr | Ty::CStr | Ty::ConstCStr => {
                self.null_of(t)
            }
            Ty::Named { sym, args } if matches!(self.table.get(*sym), Some(ItemSig::Struct(_))) => {
                let f = self.default_fn(*sym, args);
                Expr::call(f, vec![])
            }
            Ty::Named { sym, .. } if self.is_enum(*sym) => Expr::raw("0"),
            Ty::Builtin(dz_hir::ty::BuiltinTy::SourceLocation) => Expr::raw("(&dz_loc_none)"),
            Ty::Named { sym, args }
                if matches!(self.table.get(*sym), Some(ItemSig::Union { .. })) =>
            {
                let f = self.union_default_fn(*sym, args);
                Expr::call(f, vec![])
            }
            Ty::Array { .. } if !self.default_is_zero(t) => self.default_parts(t, None),
            Ty::Tuple(_) if !self.default_is_zero(t) => self.default_parts(t, None),
            // An array is a struct holding a C array, `{ int64_t v[10]; }`: zero is `{ { 0 }
            // }`, since gcc's `-Wmissing-braces` (in `-Wall`) takes `{ 0 }` for the
            // array's first element.
            Ty::Array { elem, .. } => {
                let c = self.c_ty(t);
                Expr::Compound(c, vec![Expr::raw(format!("{{ {} }}", self.zero_elem(elem)))])
            }
            _ => {
                let c = self.c_ty(t);
                Expr::Compound(c, vec![])
            }
        }
    }

    /// A `t` as `let x: T` builds it (spec §6.2): by its constructor that takes no arguments
    /// where it has one, which [`Self::default_value`], what such a constructor starts from,
    /// does not run. What is a part of a value at its default is built here (T-0798). In
    /// `placement`, C text for a `^mut Allocator`, where it takes one; the heap's when `None`.
    pub fn default_built(&mut self, t: &Ty, placement: Option<&str>) -> Expr {
        match t {
            Ty::Array { .. } | Ty::Tuple(_) if !self.default_is_zero(t) => {
                self.default_parts(t, placement)
            }
            Ty::Named { sym, args } => {
                if let Some(e) = self.default_ctor_call(*sym, args, placement) {
                    return e;
                }
                match placement {
                    Some(p)
                        if self.foreign_c_name(*sym).is_none()
                            && self.wrapped(*sym).is_none()
                            && self.defaults_take_placement(*sym, &[]) =>
                    {
                        let f = self.default_except_in(*sym, args, &[], true);
                        Expr::call(f, vec![Expr::raw(p)])
                    }
                    _ => self.default_value(t),
                }
            }
            _ => self.default_value(t),
        }
    }

    /// The constructor `sym` is default-built through, by its index, as `dz_check`'s
    /// `default_ctor` picks it: the program's own checks have judged that it is visible.
    pub(crate) fn default_ctor(&self, sym: SymbolId) -> Option<usize> {
        let sig = self.table.struct_sig(sym)?;
        let s = self.res.symbol(sym);
        // A handle is `null` at its default (spec §14.5), and a C++ class C++'s to make.
        let handle = s.module == self.res.prelude && matches!(&*s.name, "Box" | "Rc" | "Weak");
        if sig.is_union || handle || self.ws.module(s.module).foreign.is_some() {
            return None;
        }
        let first = |public: bool| {
            sig.ctors
                .iter()
                .position(|c| c.required() == 0 && (!public || c.vis == dz_ast::Vis::Public))
        };
        first(true).or_else(|| first(false))
    }

    fn default_ctor_call(
        &mut self,
        sym: SymbolId,
        args: &[Ty],
        placement: Option<&str>,
    ) -> Option<Expr> {
        let index = self.default_ctor(sym)?;
        let member = BodyOwner::Ctor { owner: sym, index };
        let ctor = self.member_name(sym, args, &member, &format!("new{index}"))?;
        let body = self.member_body(sym, args, &member)?;
        let name = if body.param_defaults.is_empty() {
            ctor
        } else {
            // Its parameters' defaults are the program's expressions, so the call is lowered
            // as a body of its own, which is asked for by name.
            let name = format!("{ctor}__made");
            if self.value_fns.insert(name.clone()) {
                let made = dz_check::lift::made_body(&body, Ty::Named { sym, args: args.to_vec() });
                let what = Self::what(&member, &[args, &[]]);
                self.request(name.clone(), what, made);
            }
            name
        };
        let at = match placement {
            Some(p) if self.named_takes_result(&name) => vec![Expr::raw(p)],
            _ => self.heap_args(&name),
        };
        Some(Expr::call(name, at))
    }

    /// The initialiser that zeroes an array's element, as `default_value` braces it: `0` for
    /// what C holds as a scalar, since clang and gcc warn of a brace around one (T-0864).
    fn zero_elem(&self, t: &Ty) -> String {
        let scalar = match t {
            Ty::Array { elem, .. } => return format!("{{ {{ {} }} }}", self.zero_elem(elem)),
            Ty::Builtin(dz_hir::ty::BuiltinTy::SourceLocation) => return "&dz_loc_none".to_owned(),
            Ty::Bool | Ty::Int(_) | Ty::Char | Ty::Float(_) => true,
            Ty::RawCStr | Ty::CStr | Ty::ConstCStr | Ty::Fn { view: false, .. } => true,
            Ty::Ptr { .. } | Ty::OwnPtr { .. } => self.trait_object(t).is_none(),
            Ty::Optional(inner) => self.niche(inner),
            Ty::Named { sym, .. } => self.is_enum(*sym),
            _ => false,
        };
        if scalar { "0" } else { "{ 0 }" }.to_owned()
    }

    /// Whether every byte of a `t` at its default is zero.
    fn default_is_zero(&self, t: &Ty) -> bool {
        match t {
            Ty::Builtin(dz_hir::ty::BuiltinTy::SourceLocation) => false,
            Ty::Array { elem, .. } => self.default_is_zero(elem),
            Ty::Tuple(parts) => parts.iter().all(|p| self.default_is_zero(p)),
            Ty::Named { sym, args } => match self.table.get(*sym) {
                // C's `{ 0 }` for one with a tag may leave the bytes past a union's first
                // member as they were (D-0237).
                Some(ItemSig::Struct(_)) => {
                    self.foreign_c_name(*sym).is_some() && !self.table.holds_tag(t)
                }
                Some(ItemSig::Union { variants, .. }) => variants.first().is_none_or(|v| {
                    v.carries.is_none()
                        && !v.fields.iter().any(|f| f.has_default)
                        && self
                            .table
                            .payload_types(*sym, args, v)
                            .iter()
                            .all(|p| self.default_is_zero(p))
                }),
                _ => true,
            },
            _ => true,
        }
    }

    /// `dz_default__t()` for an array or a tuple with a part that is not zero at its default:
    /// each such part is built as a value of its own is. `dz_default__t__in(at)` builds them in
    /// a placement.
    fn default_parts(&mut self, t: &Ty, placement: Option<&str>) -> Expr {
        let mut name = format!("dz_default__{}", self.mangle(t));
        if placement.is_some() {
            name.push_str("__in");
        }
        if self.helpers.insert(name.clone()) {
            let c = self.c_ty(t);
            let (param, at) = match placement {
                Some(_) => {
                    let alloc = self.allocator_ptr();
                    (format!("DZ_UNUSED {} dz_result", self.c_ty(&alloc)), Some("dz_result"))
                }
                None => ("void".to_owned(), None),
            };
            let mut body = format!("    {c} v;\n");
            match t {
                Ty::Array { len, elem } => {
                    let e = self.default_built(elem, at);
                    let put = self.store_text(elem, "v.v[i]", &e.text());
                    let _ = writeln!(body, "    for (size_t i = 0; i < {len}; ++i) {{ {put}; }}");
                }
                Ty::Tuple(parts) => {
                    body.push_str("    memset(&v, 0, sizeof v);\n");
                    for (i, p) in parts.iter().enumerate() {
                        let e = self.default_built(p, at);
                        if !is_zero(&e) {
                            let put = self.store_text(p, &format!("v.v{i}"), &e.text());
                            let _ = writeln!(body, "    {put};");
                        }
                    }
                }
                _ => {}
            }
            let _ = writeln!(self.helper_protos, "static {c} {name}({param});");
            let _ = write!(
                self.helper_defs,
                "static {c} {name}({param}) {{\n{body}    return v;\n}}\n\n"
            );
        }
        Expr::call(name, placement.map(Expr::raw).into_iter().collect())
    }

    /// `dz_default__T()`: a struct with every field at its default.
    fn default_fn(&mut self, sym: SymbolId, args: &[Ty]) -> String {
        self.default_except(sym, args, &[])
    }

    /// A struct with every field but those of `skip` at its default, and those empty: what
    /// a constructor starts from whose opening assignments build those fields (T-0263).
    pub fn default_except(&mut self, sym: SymbolId, args: &[Ty], skip: &[usize]) -> String {
        self.default_except_in(sym, args, skip, false)
    }

    /// [`Self::default_except`], and when `placed`, its form that takes the placement the
    /// struct is built in, `dz_default__T__in(dz_result)`, and builds there each field whose
    /// default takes one (T-0398): what a constructor that takes a placement starts from.
    pub fn default_except_in(
        &mut self,
        sym: SymbolId,
        args: &[Ty],
        skip: &[usize],
        placed: bool,
    ) -> String {
        let t = Ty::Named { sym, args: args.to_vec() };
        let mut name = format!("dz_default__{}", self.mangle(&t));
        if !skip.is_empty() {
            name.push_str("__but");
            for i in skip {
                let _ = write!(name, "_{i}");
            }
        }
        if placed {
            name.push_str("__in");
        }
        if !self.helpers.insert(name.clone()) {
            return name;
        }
        let c = self.c_ty(&t);
        let alloc = self.allocator_ptr();
        let alloc_c = self.c_ty(&alloc);
        // The parameter, its declaration, and the argument a field's default is given.
        let (param, extra, at) = if placed {
            (format!("{alloc_c} dz_result"), format!(", {alloc_c} dz_result"), Some("dz_result"))
        } else {
            ("void".to_owned(), String::new(), None)
        };
        let _ = writeln!(self.helper_protos, "static {c} {name}({param});");
        let Some(s) = self.table.struct_sig(sym) else { return name };
        // A large one is built where it goes, `{name}__o(&x)`: built in the function's own
        // `v` and returned, `format!`'s 664-byte `Formatter` was zeroed, filled in, then
        // copied whole into the local it was for (T-0341).
        let in_place = self.approx_size(&t) > crate::lower::LARGE_RETURN;
        let v = if in_place { "(*p)" } else { "v" };
        let n = s.fields.len();
        let names: Vec<String> = s.fields.iter().map(field_name).collect();
        let tys = self.table.field_types(sym, args, &s.fields);
        // `std`'s `Formatter`, made for every `format!`, ends in two buffers that nothing reads
        // before they are written: only what is before them is zeroed (T-1448).
        let formatter = self.res.lookup(self.res.prelude, "Formatter") == Some(sym);
        let mut body = if in_place && formatter {
            "    memset(p, 0, (size_t)((char*)&p->m_held - (char*)p));\n".to_owned()
        } else if in_place {
            "    memset(p, 0, sizeof *p);\n".to_owned()
        } else {
            format!("    {c} v;\n    memset(&v, 0, sizeof v);\n")
        };
        // A C header's struct is all zero at its default, as `{}` makes it in C (spec
        // §15.2).
        let n =
            if self.foreign_c_name(sym).is_some() || self.wrapped(sym).is_some() { 0 } else { n };
        // A C++ class C++ does not make by zeroing it, one with a vtable, a constructor or
        // a member's initialiser, is made by its default constructor over the zeroed bytes,
        // as `T()` makes it in C++ (T-0368). One that has none has no default, which the
        // checker refuses to build (`DZ0590`).
        if self.wrapped(sym).is_some() {
            if let Some(f) = self.wrapper_default(sym) {
                let at = if in_place { "p" } else { "&v" };
                let _ = writeln!(body, "    {f}({at}, NULL);");
            }
        }
        if self.is_poly(sym) {
            let table = self.poly_table(sym, args);
            let _ = writeln!(body, "    {v}.dz_vt = &{table};");
        }
        if let Some(table) = self.thin_table(sym) {
            let _ = writeln!(body, "    {v}.dz_vt = &{table};");
        }
        for (i, f) in names.iter().enumerate().take(n) {
            if skip.contains(&i) {
                continue;
            }
            let d = self.field_default_in(sym, args, i, at);
            if is_zero(&d) {
                continue;
            }
            match &d {
                Expr::Call(g, a) if a.is_empty() && self.in_place_defaults.contains(g) => {
                    let _ = writeln!(body, "    {g}__o(&{v}.{f});");
                }
                _ => {
                    let place = format!("{v}.{f}");
                    let put = match tys.get(i) {
                        Some(ft) => self.store_text(ft, &place, &d.text()),
                        None => format!("{place} = {}", d.text()),
                    };
                    let _ = writeln!(body, "    {put};");
                }
            }
        }
        // Unused where no field's default here takes the placement.
        if placed {
            body.insert_str(0, "    (void)dz_result;\n");
        }
        let pass = if placed { ", dz_result" } else { "" };
        if in_place {
            let _ = writeln!(self.helper_protos, "static void {name}__o({c}* p{extra});");
            let _ = write!(
                self.helper_defs,
                "static void {name}__o({c}* p{extra}) {{\n{body}}}\n\nstatic {c} {name}({param}) {{\n    {c} v;\n    {name}__o(&v{pass});\n    return v;\n}}\n\n"
            );
            // Only the form with no placement is built in place by its callers.
            if !placed {
                self.in_place_defaults.insert(name.clone());
            }
            return name;
        }
        let _ =
            write!(self.helper_defs, "static {c} {name}({param}) {{\n{body}    return v;\n}}\n\n");
        name
    }

    /// `dz_default__U()`: a union at its first variant, the payload at its defaults (spec
    /// §7.5): a carried struct built whole, or each field's initialiser or its type's.
    fn union_default_fn(&mut self, sym: SymbolId, args: &[Ty]) -> String {
        let t = Ty::Named { sym, args: args.to_vec() };
        let name = format!("dz_default__{}", self.mangle(&t));
        if !self.helpers.insert(name.clone()) {
            return name;
        }
        let c = self.c_ty(&t);
        let _ = writeln!(self.helper_protos, "static {c} {name}(void);");
        let Some(ItemSig::Union { variants, .. }) = self.table.get(sym) else { return name };
        let mut body = format!("    {c} v;\n    memset(&v, 0, sizeof v);\n    v.tag = 0;\n");
        if let Some(first) = variants.first().cloned() {
            if let Some(carried) = first.carries {
                let carried = Ty::plain(carried);
                let d = self.default_built(&carried, None);
                let put = self.store_text(&carried, "v.u.v0", &d.text());
                let _ = writeln!(body, "    {put};");
            } else {
                let tys = self.table.payload_types(sym, args, &first);
                for (i, (f, ft)) in first.fields.iter().zip(&tys).enumerate() {
                    let d = self.payload_default(sym, args, 0, i);
                    if is_zero(&d) {
                        continue;
                    }
                    let place = format!("v.u.v0.{}", field_name(f));
                    let put = self.store_text(ft, &place, &d.text());
                    let _ = writeln!(body, "    {put};");
                }
            }
        }
        let _ = write!(self.helper_defs, "static {c} {name}(void) {{\n{body}    return v;\n}}\n\n");
        name
    }

    /// What every enum has as `std`'s `Enum` with no `impl` (D-0130): `from_value` and
    /// `from_name`, each testing the variants in order, so where two share a value the first
    /// wins; `variants`, in the order they are declared; and `name`, a variant's, the first
    /// declared answering for a value two share. `ret` is the call's type.
    ///
    /// `from_value` is written once for the signed integers and once for the unsigned (D-0231):
    /// each takes the widest of its kind, so no value given is cut to one a variant has, and
    /// tests only the variants whose value that type holds. `given` is the value's type.
    pub fn enum_fn(&mut self, t: &Ty, which: &str, ret: &Ty, given: Option<&Ty>) -> Option<String> {
        let Ty::Named { sym, .. } = t else { return None };
        let sym = *sym;
        if !matches!(which, "from_value" | "from_name" | "variants" | "name") {
            return None;
        }
        let unsigned = matches!(given, Some(Ty::Int(i)) if !i.is_signed());
        let kind = if which == "from_value" && unsigned { "_unsigned" } else { "" };
        let name = format!("dz_enum_{which}{kind}__{}", self.mangle(t));
        if !self.helpers.insert(name.clone()) {
            return Some(name);
        }
        let c = self.c_ty(t);
        let names: Vec<String> = match self.table.get(sym) {
            Some(ItemSig::Enum { variants, .. }) => {
                variants.iter().map(|v| v.name.clone()).collect()
            }
            _ => Vec::new(),
        };
        if which == "variants" {
            let slice = self.c_ty(ret);
            let _ = writeln!(self.helper_protos, "static {slice} {name}(void);");
            let all: Vec<String> = (0..names.len())
                .map(|i| format!("({c})({})", self.enum_value(sym, i).text()))
                .collect();
            // C has no array of no elements.
            let body = if all.is_empty() {
                format!("    {slice} r = {{ NULL, 0 }};\n    return r;\n")
            } else {
                format!(
                    "    static const {c} all[] = {{ {} }};\n    {slice} r = {{ (void*)all, {} }};\n    return r;\n",
                    all.join(", "),
                    all.len()
                )
            };
            let _ = write!(self.helper_defs, "static {slice} {name}(void) {{\n{body}}}\n\n");
            return Some(name);
        }
        if which == "name" {
            let _ = writeln!(self.helper_protos, "static dz_str {name}({c} v);");
            let mut body = String::new();
            for (i, text) in names.iter().enumerate() {
                let v = self.enum_value(sym, i).text();
                let lit = self.string_literal(text);
                let _ = writeln!(
                    body,
                    "    if (v == ({c})({v})) {{ return dz_str_of({lit}, {}); }}",
                    text.len()
                );
            }
            let _ = write!(
                self.helper_defs,
                "static dz_str {name}({c} v) {{\n{body}    (void)v;\n    return dz_str_of(\"\", 0);\n}}\n\n"
            );
            return Some(name);
        }
        let opt = self.c_ty(&Ty::Optional(std::sync::Arc::new(t.clone())));
        // An enum with no variants tests nothing against it.
        let param = match which {
            "from_value" if unsigned => "DZ_UNUSED uint64_t v",
            "from_value" => "DZ_UNUSED int64_t v",
            _ => "DZ_UNUSED dz_str s",
        };
        let _ = writeln!(self.helper_protos, "static {opt} {name}({param});");
        let mut body = format!("    {opt} r;\n    memset(&r, 0, sizeof r);\n");
        for (i, text) in names.iter().enumerate() {
            let v = self.enum_value(sym, i).text();
            let test = if which == "from_value" {
                let n = self.table.enum_value(sym, i).unwrap_or(i as i128);
                let held =
                    if unsigned { u64::try_from(n).is_ok() } else { i64::try_from(n).is_ok() };
                if !held {
                    continue;
                }
                format!("v == {v}")
            } else {
                let lit = self.string_literal(text);
                format!("dz_str_eq(s, dz_str_of({lit}, {}))", text.len())
            };
            let _ = writeln!(
                body,
                "    if ({test}) {{ r.has = true; r.value = ({c})({v}); return r; }}"
            );
        }
        let _ = write!(
            self.helper_defs,
            "static {opt} {name}({param}) {{\n{body}    return r;\n}}\n\n"
        );
        Some(name)
    }

    /// A `#[flags]` enum's `Flags` function, written once per enum (D-0175): `has` takes the
    /// value, `insert` and `remove` its address.
    pub fn flags_fn(&mut self, t: &Ty, which: &str) -> Option<String> {
        let (proto, body) = match which {
            "has" => ("bool {name}({c} f, {c} e)", "    return (f & e) == e;"),
            "insert" => ("void {name}({c}* f, {c} e)", "    *f = ({c})(*f | e);"),
            "remove" => ("void {name}({c}* f, {c} e)", "    *f = ({c})(*f & ({c})~e);"),
            _ => return None,
        };
        let name = format!("dz_flags_{which}__{}", self.mangle(t));
        if !self.helpers.insert(name.clone()) {
            return Some(name);
        }
        let c = self.c_ty(t);
        let proto = proto.replace("{name}", &name).replace("{c}", &c);
        let body = body.replace("{c}", &c);
        let _ = writeln!(self.helper_protos, "static {proto};");
        let _ = write!(self.helper_defs, "static {proto} {{\n{body}\n}}\n\n");
        Some(name)
    }

    /// Field `index` of union `owner`'s variant `variant` at its default.
    pub fn payload_default(
        &mut self,
        owner: SymbolId,
        args: &[Ty],
        variant: usize,
        index: usize,
    ) -> Expr {
        let Some(ItemSig::Union { variants, .. }) = self.table.get(owner) else {
            return Expr::raw("0");
        };
        let Some(v) = variants.get(variant).cloned() else { return Expr::raw("0") };
        let Some(f) = v.fields.get(index) else { return Expr::raw("0") };
        if f.has_default {
            let member = BodyOwner::PayloadDefault { owner, variant, index };
            match self.member_name(owner, args, &member, &format!("default_v{variant}_{index}")) {
                Some(fname) => {
                    let heap = self.heap_args(&fname);
                    return Expr::call(fname, heap);
                }
                None => {
                    self.unsupported(format!("the default of field `{}`", f.name));
                    return Expr::raw("0");
                }
            }
        }
        let ft = self.table.payload_types(owner, args, &v)[index].clone();
        self.default_built(&ft, None)
    }

    /// Field `index` of `sym` at its default: the initialiser written for it, or its type's.
    pub fn field_default(&mut self, sym: SymbolId, args: &[Ty], index: usize) -> Expr {
        self.field_default_in(sym, args, index, None)
    }

    /// Whether field `index` of `sym` has a default, written or the checker's, that takes
    /// its struct's placement (T-0398): one that builds what keeps an allocator.
    fn field_default_placed(&self, sym: SymbolId, index: usize) -> bool {
        let Some(f) = self.table.struct_sig(sym).and_then(|s| s.fields.get(index)) else {
            return false;
        };
        let owner = f.declared_in.unwrap_or(sym);
        self.takes_result(&BodyOwner::FieldDefault { owner, index })
    }

    /// Whether a struct's default but the fields of `skip` builds anything in its placement:
    /// then a constructor that takes one starts from `default_except_in`'s placed form.
    pub fn defaults_take_placement(&self, sym: SymbolId, skip: &[usize]) -> bool {
        let n = self.table.struct_sig(sym).map_or(0, |s| s.fields.len());
        (0..n).any(|i| !skip.contains(&i) && self.field_default_placed(sym, i))
    }

    /// [`Self::field_default`], built in `placement`, C text for a `^mut Allocator`, where
    /// the default takes one; the heap's when `None`.
    pub(crate) fn field_default_in(
        &mut self,
        sym: SymbolId,
        args: &[Ty],
        index: usize,
        placement: Option<&str>,
    ) -> Expr {
        let Some(s) = self.table.struct_sig(sym) else { return Expr::raw("0") };
        let Some(f) = s.fields.get(index) else { return Expr::raw("0") };
        // A default written for it, or the one the checker writes for a field of a type with
        // constructors: a call of the one that takes no arguments (spec §6.2, D-0115).
        let declared = f.declared_in.unwrap_or(sym);
        if f.has_default
            || self.hir.find(&BodyOwner::FieldDefault { owner: declared, index }).is_some()
        {
            // The field may be declared in a base (spec §7.3): its default is the base's.
            let owner = declared;
            let member = BodyOwner::FieldDefault { owner, index };
            let owner_args =
                if owner == sym { args.to_vec() } else { self.table.args_as(sym, args, owner) };
            match self.member_name(owner, &owner_args, &member, &format!("default{index}")) {
                Some(fname) => {
                    let at = match placement {
                        Some(p) if self.named_takes_result(&fname) => vec![Expr::raw(p)],
                        _ => self.heap_args(&fname),
                    };
                    return Expr::call(fname, at);
                }
                None => {
                    self.unsupported(format!("the default of field `{}`", f.name));
                    return Expr::raw("0");
                }
            }
        }
        let ft = self.table.field_types(sym, args, &s.fields)[index].clone();
        self.default_built(&ft, None)
    }

    /// The function that resets a moved-from `t` in place (spec §6.4, D-0116), or `None`
    /// where all zero is the reset. Field by field, as the C++ output's move constructors
    /// reset them: one whose default is a constant goes back to it; one whose default runs
    /// code, or that is move-only, is left empty by its own type's rule; anything else is
    /// zero. A union whose default runs code keeps its variant, the payload reset by the same
    /// rule; one whose default is a constant goes back to it. A polymorphic struct keeps its
    /// table, which says what it was made as.
    pub fn reset_fn(&mut self, t: &Ty) -> Option<String> {
        let Ty::Named { sym, args } = t else { return None };
        let (sym, args) = (*sym, args.clone());
        if self.wrapped(sym).is_some() {
            return self.wrapper_reset(sym);
        }
        if self.foreign_c_name(sym).is_some() || self.res.symbol(sym).module == self.res.prelude {
            return None;
        }
        let name = format!("dz_reset__{}", self.mangle(t));
        if self.helpers.contains(&name) || self.resets_zero.contains(&name) {
            return self.helpers.contains(&name).then_some(name);
        }
        // Begun before the fields are looked at, so a type that holds itself through a
        // pointer does not recurse.
        self.resets_zero.insert(name.clone());
        let body = match self.table.get(sym).cloned() {
            Some(ItemSig::Struct(s)) => {
                let fields = self.table.field_types(sym, &args, &s.fields);
                let mut lines = String::new();
                let mut zero = true;
                for (i, (f, ft)) in s.fields.iter().zip(&fields).enumerate() {
                    let place = format!("v->{}", field_name(f));
                    let owner = f.declared_in.unwrap_or(sym);
                    let line = self.reset_member(&place, ft, || Some((owner, i)), sym, &args);
                    zero &= line.starts_with("    memset(");
                    lines.push_str(&line);
                }
                // The move took its owner arenas along, with the elements in them.
                for (_, f) in self.arena_fields(sym) {
                    let _ = writeln!(lines, "    v->{} = NULL;", crate::arena_slot(&f));
                }
                // A table pointer stays, the object's own as long as it lives.
                if zero && !self.is_poly(sym) && !self.is_thin_impl(sym) {
                    return None;
                }
                lines
            }
            Some(ItemSig::Union { variants, .. }) => {
                if !self.zero_value_is_seen(t) {
                    let d = self.union_default_fn(sym, &args);
                    let c = self.c_ty(t);
                    format!("    {};\n", self.put_text(&c, "*v", &format!("{d}()")))
                } else {
                    let mut cases = String::new();
                    for (vi, var) in variants.iter().enumerate() {
                        let tys = self.table.payload_types(sym, &args, var);
                        if tys.is_empty() {
                            continue;
                        }
                        let mut case = String::new();
                        match var.carries {
                            Some(c) => {
                                let ct = Ty::plain(c);
                                if let Some(r) = self.reset_fn(&ct) {
                                    let _ = writeln!(case, "        {r}(&v->u.v{vi});");
                                }
                            }
                            None => {
                                for (k, (f, ft)) in var.fields.iter().zip(&tys).enumerate() {
                                    let place = format!("v->u.v{vi}.{}", field_name(f));
                                    let seen = self.payload_default_seen(sym, vi, k, ft);
                                    let line = if seen || !self.table.copyable(ft) {
                                        match self.reset_fn(ft) {
                                            Some(r) => format!("    {r}(&{place});\n"),
                                            None => String::new(),
                                        }
                                    } else {
                                        let d = self.payload_default(sym, &args, vi, k);
                                        let c = self.c_ty(ft);
                                        format!("    {};\n", self.put_text(&c, &place, &d.text()))
                                    };
                                    case.push_str(&line.replacen("    ", "        ", 1));
                                }
                            }
                        }
                        if !case.is_empty() {
                            let _ = write!(cases, "    case {vi}:\n{case}        break;\n");
                        }
                    }
                    let mut b = String::from(
                        "    const uint32_t tag = v->tag;\n    memset(v, 0, sizeof *v);\n    v->tag = tag;\n",
                    );
                    if !cases.is_empty() {
                        let _ =
                            write!(b, "    switch (tag) {{\n{cases}    default: break;\n    }}\n");
                    }
                    b
                }
            }
            _ => return None,
        };
        self.resets_zero.remove(&name);
        self.helpers.insert(name.clone());
        let c = self.c_ty(t);
        let _ = writeln!(self.helper_protos, "static void {name}({c}* v);");
        let _ = write!(self.helper_defs, "static void {name}({c}* v) {{\n{body}}}\n\n");
        Some(name)
    }

    /// The reset of one field, `place`, of type `ft`: field `index` of `owner`, whose
    /// default is the struct `sym`'s at `args`.
    fn reset_member(
        &mut self,
        place: &str,
        ft: &Ty,
        field: impl Fn() -> Option<(SymbolId, usize)>,
        sym: SymbolId,
        args: &[Ty],
    ) -> String {
        let seen = match field() {
            Some((owner, i)) => self.default_is_seen(owner, i, ft),
            None => true,
        };
        if seen || (!self.table.copyable(ft) && !matches!(ft, Ty::OwnPtr { .. })) {
            if let Some(r) = self.reset_fn(ft) {
                return format!("    {r}(&{place});\n");
            }
            return format!("    memset(&{place}, 0, sizeof {place});\n");
        }
        let Some((_, i)) = field() else { return String::new() };
        let d = self.field_default(sym, args, i);
        if d.text() == "0" {
            return format!("    memset(&{place}, 0, sizeof {place});\n");
        }
        let c = self.c_ty(ft);
        format!("    {};\n", self.put_text(&c, place, &d.text()))
    }

    fn payload_default_seen(&self, owner: SymbolId, variant: usize, index: usize, ty: &Ty) -> bool {
        match self.hir.find(&BodyOwner::PayloadDefault { owner, variant, index }) {
            Some(body) => body_root(body).is_none_or(|v| self.runs_code(body, v)),
            None => self.zero_value_is_seen(ty),
        }
    }

    /// Whether field `index` of `owner`'s default runs code of the program's, as the C++
    /// output decides it (`default_is_seen`): then a reset leaves it empty.
    pub(crate) fn default_is_seen(&self, owner: SymbolId, index: usize, ty: &Ty) -> bool {
        match self.hir.find(&BodyOwner::FieldDefault { owner, index }) {
            Some(body) => body_root(body).is_none_or(|v| self.runs_code(body, v)),
            None => self.zero_value_is_seen(ty),
        }
    }

    fn zero_value_is_seen(&self, ty: &Ty) -> bool {
        match ty {
            Ty::Named { sym, args } => {
                if self.res.symbol(*sym).module == self.res.prelude {
                    return false;
                }
                if let Some(ItemSig::Union { variants, .. }) = self.table.get(*sym) {
                    let Some(v) = variants.first() else { return false };
                    if let Some(c) = v.carries {
                        return self.zero_value_is_seen(&Ty::plain(c));
                    }
                    let tys = self.table.payload_types(*sym, args, v);
                    return tys.iter().enumerate().any(|(i, t)| {
                        match self.hir.find(&BodyOwner::PayloadDefault {
                            owner: *sym,
                            variant: 0,
                            index: i,
                        }) {
                            Some(body) => body_root(body).is_none_or(|v| self.runs_code(body, v)),
                            None => self.zero_value_is_seen(t),
                        }
                    });
                }
                let Some(s) = self.table.struct_sig(*sym) else { return false };
                s.ctors.iter().any(|c| c.required() == 0)
                    || self.table.field_types(*sym, args, &s.fields).iter().enumerate().any(
                        |(i, t)| {
                            let owner = s.fields[i].declared_in.unwrap_or(*sym);
                            self.default_is_seen(owner, i, t)
                        },
                    )
            }
            Ty::Optional(inner) | Ty::Fallible(inner) | Ty::Array { elem: inner, .. } => {
                self.zero_value_is_seen(inner)
            }
            Ty::Tuple(parts) => parts.iter().any(|t| self.zero_value_is_seen(t)),
            _ => false,
        }
    }

    /// Whether `e` of `body` runs code of the program's (the C++ output's `runs_code`).
    fn runs_code(&self, body: &Body, e: ExprId) -> bool {
        let number = |t: &Ty| matches!(t, Ty::Int(_) | Ty::Float(_) | Ty::Bool | Ty::Char);
        match &body.expr(e).kind {
            ExprKind::Int(_)
            | ExprKind::Float(_)
            | ExprKind::Bool(_)
            | ExprKind::Char(_)
            | ExprKind::Str(_)
            | ExprKind::Null
            | ExprKind::NoneOpt
            | ExprKind::Const(_)
            | ExprKind::EnumVariant { .. } => false,
            ExprKind::Unary { operand, .. } => {
                !number(body.ty(e)) || self.runs_code(body, *operand)
            }
            ExprKind::Binary { lhs, rhs, .. } => {
                !number(body.ty(e)) || self.runs_code(body, *lhs) || self.runs_code(body, *rhs)
            }
            ExprKind::Cast { operand, .. } | ExprKind::Spread { base: operand, .. } => {
                self.runs_code(body, *operand)
            }
            ExprKind::Tuple(parts)
            | ExprKind::ArrayLit(parts)
            | ExprKind::Expanded(parts)
            | ExprKind::Closure { env: parts, .. } => {
                parts.iter().any(|p| self.runs_code(body, *p))
            }
            ExprKind::StructLit { ty, fields } => fields.iter().enumerate().any(|(i, f)| match f {
                Some(v) => self.runs_code(body, *v),
                None => self.default_runs_code(*ty, i),
            }),
            ExprKind::UnionVariant { payload, .. } => {
                payload.iter().any(|f| f.is_none_or(|v| self.runs_code(body, v)))
            }
            _ => true,
        }
    }

    /// Whether what a literal of `owner<args>` that leaves out field `index` puts there
    /// is the same whenever it is made: it runs no code of the program's and reads nothing the
    /// program may write. One that is not is made after what the literal writes (T-1236).
    pub(crate) fn default_is_quiet(&self, owner: SymbolId, args: &[Ty], index: usize) -> bool {
        let Some(sig) = self.table.struct_sig(owner) else { return false };
        let Some(field) = sig.fields.get(index) else { return false };
        let ty = &self.table.field_types(owner, args, &sig.fields)[index];
        let owner = field.declared_in.unwrap_or(owner);
        self.quiet_or_of_type(&BodyOwner::FieldDefault { owner, index }, field.has_default, ty)
    }

    /// [`Self::default_is_quiet`] of field `index` of a union's variant.
    pub(crate) fn payload_default_is_quiet(
        &self,
        owner: SymbolId,
        args: &[Ty],
        variant: usize,
        index: usize,
    ) -> bool {
        let Some(ItemSig::Union { variants, .. }) = self.table.get(owner) else { return false };
        let Some(v) = variants.get(variant) else { return false };
        if let Some(carried) = v.carries {
            return self.default_is_quiet(carried, &[], index);
        }
        let ty = &self.table.payload_types(owner, args, v)[index];
        let Some(field) = v.fields.get(index) else { return false };
        let of = BodyOwner::PayloadDefault { owner, variant, index };
        self.quiet_or_of_type(&of, field.has_default, ty)
    }

    fn quiet_or_of_type(&self, of: &BodyOwner, has_default: bool, ty: &Ty) -> bool {
        match self.hir.find(of) {
            Some(body) => body_root(body).is_some_and(|v| self.is_quiet(body, v)),
            None => !has_default && self.type_is_quiet(ty),
        }
    }

    /// Whether the default of the type `ty` is one [`Self::default_is_quiet`] speaks of.
    fn type_is_quiet(&self, ty: &Ty) -> bool {
        match ty {
            Ty::Int(_) | Ty::Float(_) | Ty::Bool | Ty::Char => true,
            Ty::Ptr { .. } | Ty::OwnPtr { .. } | Ty::Optional(_) => true,
            Ty::Array { elem, .. } => self.type_is_quiet(elem),
            Ty::Tuple(parts) => parts.iter().all(|t| self.type_is_quiet(t)),
            Ty::Named { sym, args } => match self.table.get(*sym) {
                Some(ItemSig::Enum { .. }) => true,
                Some(ItemSig::Struct(s)) if s.ctors.is_empty() => {
                    (0..s.fields.len()).all(|i| self.default_is_quiet(*sym, args, i))
                }
                Some(ItemSig::Struct(s)) => s
                    .ctors
                    .iter()
                    .position(|c| c.required() == 0)
                    .is_some_and(|index| self.ctor_is_quiet(*sym, index)),
                _ => false,
            },
            _ => false,
        }
    }

    /// Whether the constructor `index` of `owner`, given nothing, does nothing the program can
    /// see: one of `std`'s, an empty `List` or `String`, whose own defaults are quiet.
    fn ctor_is_quiet(&self, owner: SymbolId, index: usize) -> bool {
        if self.res.symbol(owner).module != self.res.prelude {
            return false;
        }
        let of = BodyOwner::Ctor { owner, index };
        self.hir.find(&of).is_some_and(|body| {
            body.param_defaults.iter().all(|d| d.is_some_and(|d| self.is_quiet(body, d)))
        })
    }

    /// Whether a constant, which is computed where it is named, runs none of the program's code
    /// there. One of a C header's has no body.
    pub(crate) fn constant_is_quiet(&self, of: &BodyOwner) -> bool {
        match self.hir.find(of) {
            Some(body) => body_root(body).is_some_and(|v| self.is_quiet(body, v)),
            None => matches!(of, BodyOwner::Const(_)),
        }
    }

    /// Whether `e`, in a default, is the same whenever it is computed.
    fn is_quiet(&self, body: &Body, e: ExprId) -> bool {
        let number = |t: &Ty| matches!(t, Ty::Int(_) | Ty::Float(_) | Ty::Bool | Ty::Char);
        let quiet = |e: &ExprId| self.is_quiet(body, *e);
        match &body.expr(e).kind {
            ExprKind::Int(_)
            | ExprKind::Float(_)
            | ExprKind::Bool(_)
            | ExprKind::Char(_)
            | ExprKind::Str(_)
            | ExprKind::Null
            | ExprKind::NoneOpt
            | ExprKind::FnItem { .. }
            | ExprKind::EnumVariant { .. }
            | ExprKind::Reflect { .. }
            | ExprKind::TypeQuery { .. } => true,
            ExprKind::Const(sym) => self.constant_is_quiet(&BodyOwner::Const(*sym)),
            ExprKind::AssocConst { owner, name } => {
                self.constant_is_quiet(&BodyOwner::AssocConst { owner: *owner, name: name.clone() })
            }
            ExprKind::Unary { operand, .. } => number(body.ty(*operand)) && quiet(operand),
            ExprKind::Cast { operand, .. } => quiet(operand),
            ExprKind::Binary { lhs, rhs, .. } => number(body.ty(*lhs)) && quiet(lhs) && quiet(rhs),
            ExprKind::Ref { place, .. } => quiet(place),
            ExprKind::Tuple(parts)
            | ExprKind::ArrayLit(parts)
            | ExprKind::Intrinsic { args: parts, .. } => parts.iter().all(quiet),
            ExprKind::StructLit { ty, fields } => {
                let args = match body.ty(e) {
                    Ty::Named { args, .. } => &args[..],
                    _ => &[],
                };
                fields.iter().enumerate().all(|(i, f)| match f {
                    Some(v) => quiet(v),
                    None => self.default_is_quiet(*ty, args, i),
                })
            }
            ExprKind::Defaults => self.type_is_quiet(body.ty(e)),
            ExprKind::Call { callee: dz_hir::Callee::Ctor { owner, index }, args } => {
                args.is_empty() && self.ctor_is_quiet(*owner, *index)
            }
            _ => false,
        }
    }

    fn default_runs_code(&self, owner: SymbolId, index: usize) -> bool {
        let Some(field) = self.table.struct_sig(owner).and_then(|s| s.fields.get(index)) else {
            return true;
        };
        if !field.has_default {
            return self.value_init_runs_code(&field.ty);
        }
        let decl = field.declared_in.unwrap_or(owner);
        match self.hir.find(&BodyOwner::FieldDefault { owner: decl, index }) {
            Some(body) => body_root(body).is_none_or(|v| self.runs_code(body, v)),
            None => true,
        }
    }

    fn value_init_runs_code(&self, ty: &Ty) -> bool {
        match ty {
            Ty::Int(_) | Ty::Float(_) | Ty::Bool | Ty::Char | Ty::Ptr { .. } => false,
            Ty::Array { elem, .. } => self.value_init_runs_code(elem),
            Ty::Named { sym, .. } => match self.table.get(*sym) {
                Some(ItemSig::Enum { .. }) => false,
                Some(ItemSig::Struct(s)) if s.ctors.is_empty() && s.base.is_none() => {
                    (0..s.fields.len()).any(|i| self.default_runs_code(*sym, i))
                }
                _ => true,
            },
            _ => true,
        }
    }

    /// `null` as a `t`: a trait object's handle is a pair, both null, or one word.
    pub fn null_of(&mut self, t: &Ty) -> Expr {
        match self.trait_object(t) {
            Some(sym) => {
                let words = if self.thin_trait(sym) { 1 } else { 2 };
                Expr::Compound(self.dyn_type(sym), vec![Expr::raw("NULL"); words])
            }
            // A handle of the program's own, `Rc<T>`: zero, which is how every drop reads
            // empty (spec §14.5).
            None if matches!(t, Ty::Named { .. }) => {
                Expr::Compound(self.c_ty(t), vec![Expr::raw("0")])
            }
            None => Expr::raw("NULL"),
        }
    }

    pub fn enum_value(&mut self, owner: SymbolId, index: usize) -> Expr {
        let value = self.table.enum_value(owner, index).unwrap_or(index as i128);
        // The two ends C has no plain number for: a decimal one past the largest signed type is
        // a warning, and `-9223372036854775808` is the minus of such a one.
        Expr::raw(match (i64::try_from(value), u64::try_from(value)) {
            (Ok(i64::MIN), _) => "INT64_MIN".to_owned(),
            (Err(_), Ok(n)) => format!("UINT64_C({n})"),
            _ => value.to_string(),
        })
    }

    /// A `static`, as a C global set before `main` runs (spec §7.7), by the function its
    /// initialiser becomes. They are set in the order the program first names them.
    /// The function that gives static `sym`'s storage, building it first if it is not yet
    /// (spec §7.7): `main` builds every static before its body, in a fixed order, and one
    /// read before its turn is built where it is read. A read while it is being built is a
    /// cycle, and panics naming it. Once dropped at exit it stays at its reset value.
    ///
    /// Gives the getter's name, or the global's for a static of literals with nothing to
    /// drop (`lower::constant_static`), which C sets before the program starts and so needs
    /// no getter and no check at each read, as the C++ output's plain static (T-0166).
    /// Nothing is skipped: a literal runs no code, so when it is built is not observable.
    pub fn static_place(&mut self, sym: SymbolId, ty: &Ty) -> Option<String> {
        let s = self.res.symbol(sym);
        let name = format!("{}__{}", self.module_c(s.module), names::item(&s.name));
        let get = format!("{name}__get");
        if self.constant_statics.contains(&name) || self.hot_places.contains_key(&name) {
            return Some(name);
        }
        if self.helpers.insert(format!("static {name}")) {
            let shown = format!("{}::{}", self.ws.module(s.module).name, s.name);
            let body = self.hir.find(&BodyOwner::Static(sym))?;
            let ty = match self.table.get(sym) {
                Some(ItemSig::Static(t)) => t.clone(),
                _ => ty.clone(),
            };
            let c = self.c_ty(&ty);
            // A thread's own copy of a constant starts as the constant, from the thread's
            // image of its statics, and with nothing to drop needs nothing as it ends: the
            // C++ output's `thread_local` of a literal. `RANDOM` is one, read four times in
            // each `Random::next_u64`.
            if self.drop_glue(&ty).is_none() {
                if let Some(init) = crate::lower::constant_static(self, body) {
                    let tls = if self.table.is_thread_local(sym) { "_Thread_local " } else { "" };
                    if self.ws.hot {
                        let at = self.hot_static(&name, &shown, &c, tls, &format!(" = {init}"));
                        if let Some(g) = self.reload_glue(&ty).filter(|_| tls.is_empty()) {
                            self.static_reloads.push((sym, format!("{g}(&{at});")));
                        }
                        self.hot_places.insert(name.clone(), (c, !tls.is_empty()));
                        return Some(name);
                    }
                    let _ = writeln!(self.static_globals, "{tls}{c} {name} = {init};");
                    self.static_externs.push(format!("extern {tls}{c} {name};"));
                    self.constant_statics.insert(name.clone());
                    return Some(name);
                }
            }
            // A `#[thread_local]` static is each thread's own, built where a thread first
            // reads it and dropped as that thread ends (spec §7.7).
            let (tls, register) = if self.table.is_thread_local(sym) {
                ("_Thread_local ", "\n        dz_thread_statics_register();")
            } else {
                ("", "")
            };
            let place = if self.ws.hot {
                let state = self.hot_static(
                    &format!("{name}__state"),
                    &format!("{shown}#state"),
                    "uint8_t",
                    tls,
                    "",
                );
                (self.hot_static(&name, &shown, &c, tls, ""), state)
            } else {
                self.own_static(&name, &c, tls)
            };
            self.built_once(&name, &place, &shown, &c, register, body);
            let (name, state) = place;
            if let Some(g) = self.reload_glue(&ty).filter(|_| tls.is_empty()) {
                let reload = format!("if ({state} == 2) {{ {g}(&{name}); }}");
                self.static_reloads.push((sym, reload));
            }
            let drop = self.drop_glue(&ty).map(|g| {
                format!(
                    "if ({state} == 2) {{ {state} = 3; {g}(&{name}); memset(&{name}, 0, sizeof {name}); }}"
                )
            });
            self.static_list.push((sym, get.clone(), drop));
        }
        Some(get)
    }

    /// The global `name`, of the C type `c`, and the byte that says whether it is built: each as
    /// C names it.
    fn own_static(&mut self, name: &str, c: &str, tls: &str) -> (String, String) {
        // The value and its state are the glue's globals, declared in the header, so each file
        // has the getter's check inline and calls out only to build it: a getter in the glue
        // was a call at every read, which no file could inline, and `random`'s `RANDOM` cost
        // as much to reach as the number did to make (T-0341).
        let _ = writeln!(self.static_globals, "{tls}{c} {name};\n{tls}uint8_t {name}__state;");
        self.static_externs.push(format!("extern {tls}{c} {name};"));
        self.static_externs.push(format!("extern {tls}uint8_t {name}__state;"));
        (name.to_owned(), format!("{name}__state"))
    }

    /// The value at `place`, of the C type `c`, built by `body` where it is first read, and its
    /// getter, `<name>__get`. `shown` is what a value that needs itself is named in the panic.
    fn built_once(
        &mut self,
        name: &str,
        (place, state): &(String, String),
        shown: &str,
        c: &str,
        register: &str,
        body: &'a Body,
    ) {
        let get = format!("{name}__get");
        let what = Self::what(&body.owner, &[]);
        let init = self.request(format!("{name}__init"), what, body);
        let _ = writeln!(self.helper_protos, "static {c}* {get}(void);");
        let _ = writeln!(self.helper_protos, "static void {get}_slow(void);");
        // The getter gives the value's own address whichever way it goes, so a body reading it
        // several times sees one place, and the check after the first folds away. At its own
        // line, not the last one written (T-0410).
        let store = self.put_text(c, place, &format!("{init}()"));
        let line = self.decl_line(body.file, body.span).unwrap_or_default();
        let _ = write!(
            self.helper_defs,
            "{line}static DZ_COLD void {get}_slow(void) {{\n    if ({state} < 2) {{\n        if ({state} == 1) {{ dz_static_cycle(\"{shown}\"); }}\n        {state} = 1;\n        {store};\n        {state} = 2;{register}\n    }}\n}}\n\n{line}static {c}* {get}(void) {{\n    if ({state} != 2) {{\n        {get}_slow();\n    }}\n    return &{place};\n}}\n\n"
        );
    }

    /// A constant declared in a type, as [`Gen::const_fn`] gives one, and the type of its
    /// value.
    pub fn assoc_const_fn(&mut self, owner: SymbolId, name: &str) -> Option<(String, Ty, bool)> {
        let body = self.hir.find(&BodyOwner::AssocConst { owner, name: name.to_owned() })?;
        let f = format!("{}__{}", self.owner_c(owner, &[]), names::assoc_const(name));
        let ty = crate::lower::body_value_ty(body);
        let shown = format!("{}::{name}", self.res.symbol(owner).name);
        let (f, in_place) = self.constant(owner, f, &shown, body);
        Some((f, ty, in_place))
    }

    /// `t`'s `Iterate` methods: `valid`, `get` and `advance` (spec §10.4), and the type they
    /// are written for, a base of `t` or `t`.
    pub fn iterate_fns(&mut self, t: &Ty) -> Option<(String, String, String, Ty)> {
        let tr = self.table.prelude_trait_named("Iterate")?;
        let (imp, map) = self.table.resolve_impl(tr, t, "valid", None, None)?;
        let valid = self.impl_fn_name(imp, &map, "valid", &[])?;
        let get = self.impl_fn_name(imp, &map, "get", &[])?;
        let advance = self.impl_fn_name(imp, &map, "advance", &[])?;
        Some((valid, get, advance, self.implementer(imp, &map)))
    }

    /// `ParallelIterate`'s `passes` and `part` for iterator `t` (spec §22.3), and the type
    /// they are written for, which a part is: a base of `t` or `t`.
    pub fn parallel_iterate_fns(&mut self, t: &Ty) -> Option<(String, String, Ty)> {
        let tr = self.table.prelude_trait_named("ParallelIterate")?;
        let (imp, map) = self.table.resolve_impl(tr, t, "passes", None, None)?;
        let passes = self.impl_fn_name(imp, &map, "passes", &[])?;
        let part = self.impl_fn_name(imp, &map, "part", &[])?;
        Some((passes, part, self.implementer(imp, &map)))
    }

    /// A constant, as the C function to call for it, and whether that gives its address: the
    /// one object an array built from constants alone is (`dz_check::storage`), which its uses
    /// read in place. Any other constant's function computes its value.
    pub fn const_fn(&mut self, sym: SymbolId) -> Option<(String, bool)> {
        let s = self.res.symbol(sym);
        let name = format!("{}__{}", self.module_c(s.module), names::item(&s.name));
        let shown = format!("{}::{}", self.ws.module(s.module).name, s.name);
        let body = self.hir.find(&BodyOwner::Const(sym))?;
        Some(self.constant(sym, name, &shown, body))
    }

    /// `body`, a constant, as [`Gen::const_fn`] gives one, under the C name `name`.
    ///
    /// C sets an object it can write out before the program starts. One it cannot, an array
    /// of optionals say, is built before `main`, or where a value built then reads it, as a
    /// static that takes code is (spec §7.7): it is made of constants, so when cannot be told.
    fn constant(
        &mut self,
        sym: SymbolId,
        name: String,
        shown: &str,
        body: &'a Body,
    ) -> (String, bool) {
        let in_place = crate::lower::constant_text(self, body).is_some();
        if in_place || !dz_check::storage::constant_object(self.hir, self.table, body) {
            let name = self.request(name, Self::what(&body.owner, &[]), body);
            return (name, in_place);
        }
        let get = format!("{name}__get");
        if self.helpers.insert(format!("static {name}")) {
            let c = self.c_ty(&crate::lower::body_value_ty(body));
            // The code's own, whichever version is running: a constant is what it says now.
            let place = self.own_static(&name, &c, "");
            self.built_once(&name, &place, shown, &c, "", body);
            self.static_list.push((sym, get.clone(), None));
        }
        (get, true)
    }

    /// Every constant array built before `main`, whether or not a module lowered now reads
    /// it: what starts the program names them all, as it does the statics.
    pub fn build_constants(&mut self) {
        let hir = self.hir;
        for (_, body) in hir.bodies() {
            if dz_check::storage::constant_object(hir, self.table, body) {
                match &body.owner {
                    BodyOwner::Const(sym) if self.is_built(body) => {
                        self.const_fn(*sym);
                    }
                    BodyOwner::AssocConst { owner, name } if self.is_built(body) => {
                        self.assoc_const_fn(*owner, name);
                    }
                    _ => {}
                }
            }
        }
    }

    fn is_built(&mut self, body: &Body) -> bool {
        crate::lower::constant_text(self, body).is_none()
    }

    /// The body of free function `sym` at `args`.
    pub(crate) fn fn_body(&self, sym: SymbolId, args: &[Ty]) -> Option<BodyRef<'a>> {
        let (hir, mono) = (self.hir, self.mono);
        let body = if args.is_empty() {
            hir.find(&BodyOwner::Fn(sym))
        } else {
            mono.instance(sym, args)?.find(&BodyOwner::Fn(sym))
        };
        body.map(BodyRef::from)
    }

    pub(crate) fn member_body(
        &self,
        owner: SymbolId,
        args: &[Ty],
        member: &BodyOwner,
    ) -> Option<BodyRef<'a>> {
        let (hir, mono) = (self.hir, self.mono);
        let body = if args.is_empty() || !self.table.is_generic(owner) {
            hir.find(member)
        } else {
            mono.instance(owner, args)?.find(member)
        };
        body.map(BodyRef::from)
    }

    /// The body asked for under C name `name`.
    pub(crate) fn requested_body(&self, name: &str) -> Option<BodyRef<'a>> {
        self.bodies.get(name).cloned()
    }
}

/// The expression a value body is: its root block's last statement.
fn body_root(body: &Body) -> Option<ExprId> {
    let block = body.block(body.root);
    match block.stmts.last().map(|s| &body.stmt(*s).kind) {
        Some(dz_hir::StmtKind::Expr(e)) => Some(*e),
        _ => None,
    }
}

/// Whether a default is all zero, which a value zeroed whole already holds: `0`, an empty
/// compound literal, or an array's, `{ { 0 } }` (`Gen::default_value`). Storing it again
/// was a second zeroing of `Formatter`'s 512-byte buffer (gcc's `frame` 14% slower).
fn is_zero(d: &Expr) -> bool {
    match d {
        Expr::Compound(_, parts) => match parts.as_slice() {
            [] => true,
            [p @ (Expr::Raw(_) | Expr::Braces(_))] => {
                p.text().chars().all(|c| matches!(c, '{' | '}' | '0' | ' '))
            }
            _ => false,
        },
        _ => d.text() == "0",
    }
}
