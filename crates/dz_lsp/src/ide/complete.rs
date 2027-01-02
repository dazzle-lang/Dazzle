//! Completion.

use super::*;

impl<'a> Query<'a> {
    /// The type wanted where a `.` at byte `dot` begins a value, `.Variant` or `.NAME` (spec
    /// §7.3, §7.4, D-0175): the checker types the expression that starts there as what is
    /// wanted, a missing or unknown name included. An optional wanted is its value's type.
    pub(super) fn wanted_at_dot(&self, file: FileId, dot: u32) -> Option<Ty> {
        let hir = self.hir?;
        hir.bodies_and_closures()
            .map(|(_, b)| b)
            .filter(|b| b.file == file)
            .flat_map(|b| b.exprs.iter())
            .filter(|e| e.span.start == dot && e.span.end > dot)
            .min_by_key(|e| e.span.len())
            .map(|e| match &e.ty {
                Ty::Optional(inner) => (**inner).clone(),
                t => t.clone(),
            })
            .filter(|t| t.named().is_some())
    }

    /// What a `.` may name where a `want` is wanted: an enum's or a union's variants, or a
    /// struct's constants of its own type (D-0175).
    pub(super) fn dot_values(&self, want: &Ty, out: &mut Completions) {
        let Some(sym) = want.named() else { return };
        let owner = self.res.symbol(sym).name.clone();
        match self.table.and_then(|t| t.get(sym)) {
            Some(ItemSig::Enum { variants, .. }) | Some(ItemSig::Union { variants, .. }) => {
                for v in variants {
                    out.push(
                        &v.name,
                        CompletionKind::Variant,
                        Some(format!("{owner}::{}", v.name)),
                    );
                }
            }
            Some(ItemSig::Struct(st)) => {
                for c in st.consts.iter().filter(|c| c.vis != Vis::Private) {
                    if c.ty.named() == Some(sym) {
                        let detail = format!("{owner}::{}: {}", c.name, type_name(self.res, &c.ty));
                        out.push(&c.name, CompletionKind::Constant, Some(detail));
                    }
                }
            }
            _ => {}
        }
    }

    fn symbol_completion(&self, s: SymbolId, out: &mut Completions) {
        let (kind, detail) = self.symbol_kind_detail(s);
        let name = &self.res.symbol(s).name;
        // No code calls an event (spec §3.1).
        if name.starts_with(dz_ast::EVENT) {
            return;
        }
        if kind == CompletionKind::Macro {
            // Choosing a macro writes it as it is invoked: `max!` or `#machine` (spec §12.5).
            let written = dz_ast::macro_spelling(!is_decl_macro(detail.as_deref()), name);
            out.push_written(name, kind, detail, &written);
        } else {
            out.push(name, kind, detail);
        }
    }

    fn symbol_kind_detail(&self, s: SymbolId) -> (CompletionKind, Option<String>) {
        let sym = self.res.symbol(s);
        let kind = match sym.kind {
            SymbolKind::Struct => CompletionKind::Struct,
            SymbolKind::Union | SymbolKind::Enum => CompletionKind::Enum,
            SymbolKind::Trait => CompletionKind::Trait,
            SymbolKind::Fn => CompletionKind::Function,
            SymbolKind::Const => CompletionKind::Constant,
            SymbolKind::Static => CompletionKind::Variable,
            SymbolKind::Macro => CompletionKind::Macro,
            // A C++ namespace is a scope to reach through, which is what a module is here.
            SymbolKind::Namespace => CompletionKind::Module,
            SymbolKind::TypeAlias => CompletionKind::Type,
        };
        let detail = self.decl_at(sym.file, sym.span).map(|d| d.header);
        (kind, detail)
    }

    /// Fields and methods of a struct, or a union's methods (spec §7.5); its private ones
    /// only from inside it (spec §4).
    /// `values`: only what is called on a value, `list.push`, and not `List::with_capacity`.
    fn type_members(&self, owner: SymbolId, private: bool, values: bool, out: &mut Completions) {
        let Some(sig) = self.table.and_then(|t| t.methods_sig(owner)) else { return };
        for f in &sig.fields {
            if private || f.vis != Vis::Private {
                out.push(&f.name, CompletionKind::Field, Some(type_name(self.res, &f.ty)));
            }
        }
        for key in &sig.method_keys {
            let Some(m) = sig.methods.get(key) else { continue };
            if (private || m.vis != Vis::Private) && !(values && m.takes_self.is_none()) {
                let name = ident_prefix(key);
                out.push(name, CompletionKind::Method, Some(self.signature(name, m)));
            }
        }
    }

    /// The locals of `body` a name typed at `offset` may mean, latest first, so a shadowing `let`
    /// wins the one slot per name: declared before it, in a block not ended yet. Every local
    /// declared above was offered, those of the loop just closed among them (T-0859).
    fn locals_at(&self, body: &'a Body, offset: u32) -> Vec<&'a Local> {
        // What a pattern binds lives in the block after it, not in the one it is written in.
        let mut bound: HashMap<LocalId, BlockId> = HashMap::new();
        for s in &body.stmts {
            if let StmtKind::For { bindings, body: block, .. } = &s.kind {
                bound.extend(bindings.iter().flatten().map(|l| (*l, *block)));
            }
        }
        for e in &body.exprs {
            match &e.kind {
                ExprKind::IfLet { binding, then, .. } => {
                    bound.insert(*binding, *then);
                }
                ExprKind::Switch { arms, .. } => {
                    bound.extend(arms.iter().filter_map(|a| Some((a.binding?, a.body))));
                }
                ExprKind::Or { clause: OrClause::Block { binding: Some(l), body }, .. } => {
                    bound.insert(*l, *body);
                }
                _ => {}
            }
        }
        let within = |s: Span, at: u32| s.start <= at && at <= s.end;
        let alive = |i: usize, l: &Local| {
            if l.kind == LocalKind::Param {
                return true;
            }
            let block = match bound.get(&LocalId(i as u32)) {
                Some(b) => Some(body.block(*b).span),
                None => body
                    .blocks
                    .iter()
                    .map(|b| b.span)
                    .filter(|s| within(*s, l.span.start))
                    .min_by_key(|s| s.len()),
            };
            block.is_none_or(|s| within(s, offset))
        };
        let locals = body.locals.iter().enumerate().rev();
        locals.filter(|(i, l)| l.span.start <= offset && alive(*i, l)).map(|(_, l)| l).collect()
    }

    /// The type parameters in scope at `offset`: those of the declarations around it.
    fn type_params_at(&self, file: FileId, offset: u32, out: &mut Completions) {
        let Some(parsed) = self.a.files.values().flatten().find(|f| f.file == file) else { return };
        let within = |s: Span| s.start <= offset && offset <= s.end;
        let mut add = |g: &dz_ast::Generics| {
            for p in &g.params {
                out.push(&p.name.name, CompletionKind::Type, None);
            }
        };
        let mut items = Vec::new();
        for item in &parsed.ast.items {
            every_branch(
                item,
                &|i: &Item| match &i.kind {
                    ItemKind::CfgIf(c) => Some(c),
                    _ => None,
                },
                &mut items,
            );
        }
        for item in items.into_iter().filter(|i| within(i.span)) {
            let members = match &item.kind {
                ItemKind::Fn(f) => {
                    add(&f.generics);
                    continue;
                }
                ItemKind::Struct(s) => {
                    add(&s.generics);
                    &s.members
                }
                ItemKind::Union(u) => {
                    add(&u.generics);
                    &u.methods
                }
                ItemKind::Trait(t) => {
                    add(&t.generics);
                    &t.items
                }
                ItemKind::Impl(i) => {
                    add(&i.generics);
                    &i.items
                }
                _ => continue,
            };
            for m in members.iter().filter(|m| m.file.is_none() && within(m.span)) {
                if let MemberKind::Fn(f) | MemberKind::Ctor(f) = &m.kind {
                    add(&f.generics);
                }
            }
        }
    }

    /// The fields a struct literal, or a union variant's, has yet to be given (spec §17.4).
    pub(super) fn literal_fields(
        &self,
        file: FileId,
        lit: &context::Literal,
        offset: u32,
        out: &mut Completions,
    ) {
        let Some(module) = self.module_of(file) else { return };
        let path: Vec<&str> = lit.path.iter().map(String::as_str).collect();
        let own = self.enclosing_type(file, offset);
        let named = |path: &[&str]| -> Option<SymbolId> {
            let (mut sym, rest) = match self.res.module_prefix(file, path) {
                Some((_, used)) if used == path.len() => return None,
                Some((m, used)) => (self.res.lookup(m, path[used]), &path[used + 1..]),
                None if path[0] == "Self" => (own, &path[1..]),
                None => (self.res.lookup_in_file(module, file, path[0]), &path[1..]),
            };
            for seg in rest {
                sym = sym.and_then(|s| self.res.inner(s, seg));
            }
            sym
        };
        let variant_fields = || {
            let (name, owner) = path.split_last().filter(|(_, owner)| !owner.is_empty())?;
            let variant = self.variants(named(owner)?)?.iter().find(|v| v.name == *name)?;
            match variant.carries {
                Some(s) => self.fields(s),
                None => Some(variant.fields.as_slice()),
            }
        };
        let sym = named(&path);
        let fields = sym.and_then(|s| self.fields(s)).or_else(variant_fields);
        for f in fields.unwrap_or_default() {
            let shown = f.vis != Vis::Private || sym.is_none() || sym == own;
            if shown && !lit.given.contains(&f.name) {
                out.push(&f.name, CompletionKind::Field, Some(type_name(self.res, &f.ty)));
            }
        }
    }

    /// The variants a `case` may still name (spec §10.3, §17.4). `text` is the text completed: the
    /// `switch`'s subject is read where this analysis has it, which is the same place as long as
    /// nothing before it changed since.
    pub(super) fn case_variants(
        &self,
        file: FileId,
        text: &str,
        arm: &context::CaseArm,
        out: &mut Completions,
    ) -> bool {
        let (start, end) = arm.subject;
        let seen = self.a.map.get(file).text();
        if seen.as_bytes().get(..end as usize) != text.as_bytes().get(..end as usize) {
            return false;
        }
        let Some(hir) = self.hir else { return false };
        let written: Vec<_> = hir
            .bodies_and_closures()
            .map(|(_, b)| b)
            .filter(|b| b.file == file)
            .flat_map(|b| b.exprs.iter().map(move |e| (b, e)))
            .filter(|(_, e)| start <= e.span.start && e.span.end <= end && !e.span.is_empty())
            .collect();
        // A C type with a tag has the members its recipe names, and `other` (spec §15.2): the
        // `switch` reads its tag, so the type is that of a part of the subject.
        let tagged = self.table.and_then(|t| {
            let whole = written.iter().filter(|(_, e)| e.span.end == end);
            whole
                .filter_map(|(_, e)| e.ty.peeled().named())
                .find_map(|s| t.foreign_tags.get(&s).map(|tags| (s, tags)))
        });
        if let Some((sym, tags)) = tagged {
            let owner = &self.res.symbol(sym).name;
            let names = tags.members.iter().map(|m| m.name()).chain([dz_project::OTHER_CASE]);
            for name in names.filter(|n| !arm.given.iter().any(|g| g == n)) {
                out.push(name, CompletionKind::Variant, Some(format!("{owner}, by its tag")));
            }
            return true;
        }
        let subject = written.into_iter().max_by_key(|(_, e)| e.span.len());
        let Some((body, e)) = subject else { return false };
        let Some(Adt::Struct(sym)) = self.adt_in(body, &e.ty) else { return false };
        let Some(variants) = self.variants(sym) else { return false };
        let owner = &self.res.symbol(sym).name;
        for v in variants.iter().filter(|v| !arm.given.contains(&v.name)) {
            let detail = Some(format!("{owner}::{}", v.name));
            out.push(&v.name, CompletionKind::Variant, detail);
        }
        true
    }

    /// What a value of a type with no declaration, `str` or `f32`, can be called with: the traits
    /// the language gives it, and the `impl`s written for it (T-0414, T-0859).
    fn builtin_methods(&self, ty: &Ty, out: &mut Completions) {
        fn reached(ty: &Ty) -> &Ty {
            match ty {
                Ty::Ref { inner, .. } | Ty::Ptr { inner, .. } | Ty::OwnPtr { inner, .. } => {
                    reached(inner)
                }
                _ => ty,
            }
        }
        let ty = reached(ty);
        let Some(table) = self.table else { return };
        let mut offer = |d: &Decl| {
            if d.kind == DeclKind::Method && takes_self(&d.header) && d.name != "drop" {
                out.push(&d.name, CompletionKind::Method, Some(d.header.clone()));
            }
        };
        let name = type_name(self.res, ty);
        for &given in api::GIVEN {
            if dz_check::language_implements(&name, given) {
                let decl = table.prelude_trait_named(given).and_then(|t| self.decl_of(t));
                decl.iter().flat_map(|(_, d)| &d.children).for_each(&mut offer);
            }
        }
        for imp in table.impls() {
            let same = match (reached(&imp.self_ty), ty) {
                (
                    Ty::Slice { elem: of, .. } | Ty::Array { elem: of, .. },
                    Ty::Slice { elem, .. } | Ty::Array { elem, .. },
                ) => matches!(**of, Ty::Param(_)) || of == elem,
                (Ty::Named { .. } | Ty::Param(_), _) => false,
                (of, ty) => of == ty,
            };
            // `impl Mul<Vec2> for f32` is an operator, written as one.
            if !same || !imp.trait_ref.args.is_empty() {
                continue;
            }
            let written = self.impl_decl(imp);
            let defaults = self.decl_of(imp.trait_ref.trait_sym).map(|(_, d)| d);
            for d in written.iter().chain(&defaults).flat_map(|d| &d.children) {
                offer(d);
            }
        }
    }

    /// Everything reachable with `.` on a value of type `ty`, seen from inside `body`.
    pub(super) fn members_of(&self, body: &Body, ty: &Ty, out: &mut Completions) {
        let start = body.block(body.root).span.start;
        let owner = self.self_type(body).or_else(|| self.enclosing_type(body.file, start));
        match self.adt_in(body, ty) {
            Some(Adt::Struct(s)) => {
                self.type_members(s, owner == Some(s), true, out);
                for m in self.callable(s, owner == Some(s)) {
                    if takes_self(&m.header) {
                        out.push(&m.name, CompletionKind::Method, Some(m.header));
                    }
                }
            }
            Some(Adt::Variant(s, v)) => {
                if let Some(variant) = self.variants(s).and_then(|vs| vs.get(v)) {
                    for f in &variant.fields {
                        out.push(&f.name, CompletionKind::Field, Some(type_name(self.res, &f.ty)));
                    }
                }
            }
            None => match peel(ty) {
                // A generic parameter can do what its bounds say (spec §8.1).
                Ty::Param(p) => {
                    let Some(table) = self.table else { return };
                    for b in table.trait_closure(table.bounds_of(p), peel(ty)) {
                        for (_, d) in self.methods_of(b.trait_sym).iter() {
                            if takes_self(&d.header) {
                                out.push(&d.name, CompletionKind::Method, Some(d.header.clone()));
                            }
                        }
                    }
                }
                Ty::Array { .. } | Ty::Slice { .. } => {
                    out.push("len", CompletionKind::Field, Some("usize".to_owned()));
                    out.push("ptr", CompletionKind::Field, None);
                    self.builtin_methods(ty, out);
                }
                _ => self.builtin_methods(ty, out),
            },
        }
    }

    /// After `recv.`, finding `recv` by name — for when the text being completed is not the
    /// text this analysis saw. Says whether it found the receiver.
    pub(super) fn members_by_name(
        &self,
        file: FileId,
        recv: &str,
        offset: u32,
        out: &mut Completions,
    ) -> bool {
        let Some(body) = self.body_at(file, offset) else { return false };
        let local = self.locals_at(body, offset).into_iter().find(|l| l.name == recv);
        // `f.` on a `#for`'s field, but for a local of its name declared inside the loop.
        if let Some((b, c)) = self.loop_field(file, offset, recv) {
            let ExprKind::Fields { name, .. } = b.expr(c).kind else { return false };
            if local.is_none_or(|l| l.span.start < name.start) {
                out.push("name", CompletionKind::Method, Some("fn name() -> &str".to_owned()));
                return true;
            }
        }
        let ty = match local {
            Some(l) => l.ty.clone(),
            None => {
                let owner = self.self_type(body);
                let field = owner.and_then(|o| self.fields(o)?.iter().find(|f| f.name == recv));
                match field {
                    Some(f) => f.ty.clone(),
                    None => return false,
                }
            }
        };
        self.members_of(body, &ty, out);
        true
    }

    pub(super) fn complete_scope(&self, file: FileId, offset: u32, out: &mut Completions) {
        let Some(module) = self.module_of(file) else { return };
        if let Some(body) = self.body_at(file, offset) {
            for l in self.locals_at(body, offset) {
                out.push(&l.name, CompletionKind::Variable, Some(type_name(self.res, &l.ty)));
            }
            for (_, (b, c)) in self.bodies(file).field_loops.at(offset).into_iter().rev() {
                if let Some(name) = self.field_name(b, c) {
                    out.push(name, CompletionKind::Variable, self.field_header(b, c));
                }
            }
            if let Some(owner) = self.self_type(body) {
                self.type_members(owner, true, false, out);
            }
        }
        self.type_params_at(file, offset, out);
        // In the order a bare name is looked for (spec §3.2), so the one it means takes the
        // single slot a label gets.
        for (_, s) in self.res.module_items(module) {
            self.symbol_completion(s, out);
        }
        if let Some(imports) = self.res.imports.get(&file) {
            for &s in imports.unqualified.values() {
                self.symbol_completion(s, out);
            }
            for alias in imports.module_aliases.keys() {
                out.push(alias, CompletionKind::Module, None);
            }
        }
        let Some(names) = self.res.names.get(&module) else { return };
        for &s in names.picks.values() {
            self.symbol_completion(s, out);
        }
        for key in names.deps.keys() {
            out.push(key, CompletionKind::Module, None);
        }
        for m in &names.opened {
            for s in self.exports(*m, module) {
                // A name two opened dependencies export means neither; offering it would
                // offer an error (DZ0310).
                let name = &self.res.symbol(s).name;
                if matches!(
                    self.res.find_opened(module, &names.opened, name),
                    dz_resolve::Opened::One(_)
                ) {
                    self.symbol_completion(s, out);
                }
            }
        }
    }

    /// What `module` exports that `viewer` may name, in a stable order.
    fn exports(&self, module: ModuleId, viewer: ModuleId) -> Vec<SymbolId> {
        let mut out: Vec<SymbolId> = self
            .res
            .module_items(module)
            .into_iter()
            .map(|(_, s)| s)
            .filter(|s| {
                let sym = self.res.symbol(*s);
                dz_resolve::visible_from(sym.vis, sym.module, viewer)
            })
            .collect();
        out.sort();
        out.dedup();
        out
    }

    /// The names of dependencies the manifest does not open, matching `typed`, each to be
    /// written with its key: typing `DrawLi` offers `rl::DrawLine` (spec §3.2, §17.4). A
    /// name already in scope bare is not offered again.
    pub(super) fn complete_through_keys(&self, file: FileId, typed: &str, out: &mut Completions) {
        let Some(module) = self.module_of(file) else { return };
        let Some(names) = self.res.names.get(&module) else { return };
        let mut keys: Vec<(&String, &ModuleId)> = names.deps.iter().collect();
        keys.sort();
        for (key, m) in keys {
            let opened = names.opened.contains(m);
            for s in self.exports(*m, module) {
                let sym = self.res.symbol(s);
                if !fuzzy_match(typed, &sym.name) || sym.kind == SymbolKind::Namespace {
                    continue;
                }
                // An opened dependency's name is offered bare already — unless another opened
                // one exports it too, when only the qualified spellings compile (DZ0310).
                if opened
                    && !matches!(
                        self.res.find_opened(module, &names.opened, &sym.name),
                        dz_resolve::Opened::Ambiguous(_)
                    )
                {
                    continue;
                }
                let (kind, detail) = self.symbol_kind_detail(s);
                out.push_qualified(key, &sym.name.clone(), kind, detail);
            }
        }
    }

    /// After `on sdl::`: the library's events, each written as its handler, for the state the
    /// program's `on start` makes (spec §3.1).
    pub(super) fn complete_handlers(&self, file: FileId, lib: &[&str], out: &mut Completions) {
        let Some((module, used)) = self.res.module_prefix(file, lib) else { return };
        let (Some(table), true) = (self.table, used == lib.len()) else { return };
        let root = self.a.ws.as_ref().map(|ws| ws.root);
        let start = root.and_then(|r| self.res.lookup(r, dz_ast::EVENT_START));
        let state = match start.and_then(|s| table.get(s)) {
            Some(ItemSig::Fn(f)) => type_name_in_file(self.res, file, &f.ret),
            _ => "State".to_owned(),
        };
        for (name, s) in self.res.module_items(module) {
            let Some(event) = name.strip_prefix(dz_ast::EVENT) else { continue };
            let Some(sig) = table.struct_sig(s).and_then(|t| t.methods.get(name)) else { continue };
            // The one that makes the state is not lent it.
            let makes = matches!(sig.ret, Ty::Param(_));
            let to_read =
                matches!(sig.params.first().map(|p| &p.ty), Some(Ty::Ref { mutable: false, .. }));
            let form = if to_read { "&" } else { "&mut " };
            let lent = (!makes).then(|| format!("state: {form}{state}"));
            let mut params = Vec::from_iter(lent);
            params.extend(
                sig.params
                    .iter()
                    .skip(usize::from(!makes))
                    .map(|p| format!("{}: {}", p.name, type_name_in_file(self.res, file, &p.ty))),
            );
            let ret = match (&sig.ret, sig.fallible) {
                (Ty::Void, false) => String::new(),
                (Ty::Void, true) => " !->".to_owned(),
                (t, fails) => {
                    let arrow = if fails { "!->" } else { "->" };
                    let t =
                        if makes { state.clone() } else { type_name_in_file(self.res, file, t) };
                    format!(" {arrow} {t}")
                }
            };
            let written = format!("{event}({}){ret}", params.join(", "));
            let detail = Some(format!("{}{written}", dz_ast::EVENT));
            let insert = format!("{written} {{\n}}");
            out.push_written(event, CompletionKind::Function, detail, &insert);
        }
    }

    /// After `head::` — a module's items, or a type's members and compile-time queries.
    /// What can follow a `::`, given every segment written before it.
    ///
    /// The whole prefix, not just the last segment: `rl::MouseButton::` has to find
    /// `MouseButton` in the module `rl` names rather than in this file's own scope, and
    /// `shp::shapes::geom::` walks a C++ namespace per segment (spec §15.2).
    pub(super) fn complete_path(&self, file: FileId, segments: &[&str], out: &mut Completions) {
        let Some(module) = self.module_of(file) else { return };
        let Some(head) = segments.first() else { return };

        // Modules first: a dependency key, then its public dependencies (spec §3.2).
        let (sym, rest) = match self.res.module_prefix(file, segments) {
            Some((m, used)) if used == segments.len() => {
                // `rl::` — everything the module exports, and what it re-exports.
                for s in self.exports(m, module) {
                    self.symbol_completion(s, out);
                }
                if let Some(names) = self.res.names.get(&m) {
                    for key in names.public.keys() {
                        out.push(key, CompletionKind::Module, None);
                    }
                }
                return;
            }
            Some((m, used)) => (self.res.lookup(m, segments[used]), &segments[used + 1..]),
            None => (self.res.lookup_in_file(module, file, head), &segments[1..]),
        };
        // Each remaining segment is a step into a C++ namespace. A head that resolves to
        // nothing still reaches the type queries below: `T::` on a generic parameter names
        // no symbol and answers them all the same (spec §5.5).
        let mut walked = sym;
        for seg in rest {
            walked = walked.and_then(|s| self.res.inner(s, seg));
        }
        let Some(sym) = walked else {
            // `i32::`: an integer type's limits come first (spec §5.1, D-0230).
            if rest.is_empty() && dz_hir::ty::IntTy::from_name(head).is_some() {
                out.push("MAX", CompletionKind::Constant, None);
                out.push("MIN", CompletionKind::Constant, None);
            }
            for q in TYPE_QUERIES {
                out.push(q, CompletionKind::Constant, None);
            }
            return;
        };
        if self.res.symbol(sym).kind == SymbolKind::Namespace {
            // A namespace holds declarations, which keep their own kinds.
            let names: Vec<String> =
                self.res.symbol(sym).members.iter().map(|m| m.name.clone()).collect();
            for name in names {
                if let Some(inner) = self.res.inner(sym, &name) {
                    self.symbol_completion(inner, out);
                }
            }
            return;
        }
        {
            for m in &self.res.symbol(sym).members {
                let kind = match m.sort {
                    MemberSort::Variant => CompletionKind::Variant,
                    MemberSort::Method => CompletionKind::Method,
                    MemberSort::AssocType => CompletionKind::Type,
                    MemberSort::Const => CompletionKind::Constant,
                    MemberSort::Field | MemberSort::Ctor => continue,
                };
                out.push(&m.name, kind, None);
            }
        }
        // Every type answers these, a generic parameter included (spec §5.5).
        for q in TYPE_QUERIES {
            out.push(q, CompletionKind::Constant, None);
        }
    }
}
