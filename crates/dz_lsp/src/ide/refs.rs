//! What the name under the cursor refers to.

use super::*;

impl<'a> Query<'a> {
    /// What an expression names, most specific first.
    pub(super) fn expr_refs(&self, body: &'a Body, e: ExprId) -> Vec<Ref<'a>> {
        match &body.expr(e).kind {
            ExprKind::Local(l) => vec![Ref::Local(body, *l)],
            // The loop may be in the body around a closure's.
            ExprKind::FieldIndex(id) | ExprKind::FieldName(id) => {
                let loops = self.bodies(body.file).field_loops.at(body.expr(e).span.start);
                let of = |(b, c): &(&'a Body, ExprId)| matches!(&b.expr(*c).kind, ExprKind::Fields { field, .. } if field.id == *id);
                let found = loops.into_iter().map(|(_, l)| l).rfind(of);
                found.map(|(b, c)| Ref::LoopField(b, c)).into_iter().collect()
            }
            ExprKind::Const(s) | ExprKind::Static(s) | ExprKind::FnItem { sym: s, .. } => {
                vec![Ref::Symbol(*s)]
            }
            ExprKind::Field { base, index } => match self.adt_in(body, body.ty(*base)) {
                Some(Adt::Struct(s)) => vec![Ref::Field(s, *index)],
                Some(Adt::Variant(s, v)) => vec![Ref::VariantField(s, v, *index)],
                None => Vec::new(),
            },
            ExprKind::StructLit { ty, fields } => {
                let mut refs = vec![Ref::Symbol(*ty)];
                refs.extend((0..fields.len()).map(|i| Ref::Field(*ty, i)));
                refs
            }
            ExprKind::EnumVariant { owner, index } => vec![Ref::Variant(*owner, *index)],
            ExprKind::AssocConst { owner, name } => vec![Ref::Method(*owner, name.clone())],
            // `Event::Sound(5)`: the value is the struct, whole, whose own call has its refs.
            ExprKind::UnionVariant { owner, index, whole: true, .. } => {
                vec![Ref::Variant(*owner, *index)]
            }
            ExprKind::UnionVariant { owner, index, payload, whole: false } => {
                let mut refs = vec![Ref::Variant(*owner, *index)];
                refs.extend((0..payload.len()).map(|i| Ref::VariantField(*owner, *index, i)));
                refs
            }
            ExprKind::Call { callee, .. } => match callee {
                Callee::Fn { sym, .. } => vec![Ref::Symbol(*sym)],
                Callee::Method { owner, name, .. }
                // `UiElement::draw(self)` names the base's method, and that is the one
                // hover, definition and references should all land on (spec §7.3).
                | Callee::BaseMethod { owner, name, .. }
                | Callee::Assoc { owner, name, .. }
                | Callee::TraitFn { trait_sym: owner, name, .. } => {
                    vec![Ref::Method(*owner, name.clone())]
                }
                // The constructor, or the type when it has none written.
                Callee::Ctor { owner, index } => vec![Ref::Ctor(*owner, *index), Ref::Symbol(*owner)],
                Callee::Value(_) => Vec::new(),
            },
            _ => Vec::new(),
        }
    }

    /// What the name token `tokens[i]` means.
    pub(super) fn target_at(
        &self,
        file: FileId,
        tokens: &[Token],
        text: &str,
        i: usize,
    ) -> Option<Target<'a>> {
        let tok = tokens[i];
        let name = tok.text(text);
        let offset = tok.span.start;

        // A declaration's own name.
        let here = self.outline(file);
        if let Some((d, _)) = here.named(tok.span, index::has_a_name) {
            return Some(Target::Decl(file, d.clone()));
        }

        // A name the typed tree keeps by its own span, or that no expression stands for: these
        // before the expressions, since one around it may use the same name for another thing.
        if let Some(r) = self.pattern_ref(file, tok.span, name) {
            return Some(Target::Ref(r));
        }

        // A local where it is bound.
        let locals = self.bodies(file).locals.at(offset);
        if let Some((_, (body, l))) = locals.iter().find(|(_, (b, l))| b.local(*l).name == name) {
            return Some(Target::Ref(Ref::Local(body, *l)));
        }

        // A `#for`'s field, where the loop names it.
        let loops = self.bodies(file);
        let mut loops = loops.field_loops.items();
        if let Some((b, c)) = loops.find(
            |(b, c)| matches!(b.expr(*c).kind, ExprKind::Fields { name, .. } if name == tok.span),
        ) {
            return Some(Target::Ref(Ref::LoopField(b, c)));
        }

        // A name inside checked code. The innermost expression containing the cursor is not
        // always the one the name belongs to — in `Buffer<Tracked>(3)` it is the constructor
        // call around `Tracked` — so an expression only answers for a name it actually uses.
        for (body, e) in self.exprs_at(file, offset) {
            for r in self.expr_refs(body, e) {
                if self.name(&r).as_deref() == Some(name) && self.definition(&r).is_some() {
                    return Some(Target::Ref(r));
                }
            }
        }

        // A name written where there is no expression: a type, an import, a `::` path.
        self.path_ref(file, tokens, i, text)
            .filter(|r| self.definition(r).is_some())
            .map(Target::Ref)
    }

    /// What the name at `span` means where it is a `case`'s variant, an argument's label, or
    /// part of a signature's clause, `kills xs@items`.
    fn pattern_ref(&self, file: FileId, span: Span, name: &str) -> Option<Ref<'a>> {
        let bodies = self.bodies(file);
        if let Some((body, l)) = bodies.labels.get(&span) {
            return self.labelled(body, l);
        }
        for (head, (body, subject, arm)) in bodies.cases.at(span.start) {
            // Before the arm's block, whose own names are its own.
            if head.end < span.end {
                continue;
            }
            let Some(Adt::Struct(owner)) = self.adt_in(body, body.ty(subject)) else { continue };
            let of_name = |v: &&usize| {
                self.variants(owner).and_then(|vs| vs.get(**v)).is_some_and(|v| v.name == name)
            };
            let bound = arm.binding.is_some_and(|b| body.local(b).span == span);
            if let Some(v) = arm.variants.iter().find(of_name).filter(|_| !bound) {
                return Some(Ref::Variant(owner, *v));
            }
        }
        let mut heads = bodies.heads.at(span.start).into_iter();
        heads
            .find_map(|(_, body)| self.clause_ref(body, span, name))
            .or_else(|| self.tie_ref(file, span, name))
    }

    /// The parameter an argument's label names.
    fn labelled(&self, body: &'a Body, label: &dz_hir::ArgLabel) -> Option<Ref<'a>> {
        let call = label.call?;
        let ExprKind::Call { callee, .. } = &body.expr(call).kind else { return None };
        let key = body.method_key(call);
        let is = |owner: &BodyOwner| match (callee, owner) {
            (Callee::Fn { sym, .. }, BodyOwner::Fn(s)) => sym == s,
            (Callee::Ctor { owner, index }, BodyOwner::Ctor { owner: o, index: i }) => {
                owner == o && index == i
            }
            (
                Callee::Method { owner, name, .. }
                | Callee::BaseMethod { owner, name, .. }
                | Callee::Assoc { owner, name, .. }
                | Callee::TraitFn { trait_sym: owner, name, .. },
                BodyOwner::Method { owner: o, name: n }
                | BodyOwner::TraitDefaults { owner: o, name: n },
            ) => owner == o && key.unwrap_or(name) == n,
            _ => false,
        };
        let (_, callee) = self.hir?.bodies().find(|(_, b)| is(&b.owner))?;
        let first = callee.params.first().is_some_and(|l| callee.local(*l).name == "self");
        let param = callee.params.get(label.param as usize + usize::from(first))?;
        (callee.local(*param).name == label.name).then_some(Ref::Local(callee, *param))
    }

    /// A parameter, or a field of one, in a clause of the function `body` is.
    fn clause_ref(&self, body: &'a Body, span: Span, name: &str) -> Option<Ref<'a>> {
        // Written before the function's block; a function with none has no place to compare.
        let block = body.block(body.root).span;
        let past = body.span.start < block.start && block.start <= span.start;
        if matches!(body.owner, BodyOwner::Closure { .. }) || span.start < body.span.start || past {
            return None;
        }
        let (sig, _) = dz_flow::ties::declared(body, self.table?, self.res)?;
        let path = dz_flow::ties::clause_paths(&sig)
            .find(|p| p.span.start <= span.start && span.end <= p.span.end)?;
        let mut params = body.params.iter().copied();
        if let Some(l) = params.find(|l| body.local(*l).name == path.root.name) {
            if path.root.span == span {
                return path.module.is_empty().then_some(Ref::Local(body, l));
            }
            let ty = match peel(&body.local(l).ty) {
                Ty::SelfTy => Ty::plain(self.self_type(body)?),
                ty => ty.clone(),
            };
            return self.step_ref(path, ty, span, name);
        }
        // A static, whose own name is a name like any other.
        if !path.module.is_empty() || path.root.span == span {
            return None;
        }
        let module = self.module_of(body.file)?;
        let at = self.res.lookup_in_file(module, body.file, &path.root.name)?;
        match self.table?.get(at)? {
            ItemSig::Static(ty) => self.step_ref(path, ty.clone(), span, name),
            _ => None,
        }
    }

    /// The field a step of `path` names, `ty` being what its root is.
    fn step_ref(
        &self,
        path: &dz_ast::TiePath,
        mut ty: Ty,
        span: Span,
        name: &str,
    ) -> Option<Ref<'a>> {
        for step in &path.steps {
            match step {
                dz_ast::TieStep::Field(f) => {
                    let Adt::Struct(owner) = adt_of(&ty)? else { return None };
                    let i = self.fields(owner)?.iter().position(|x| x.name == f.name)?;
                    if f.span == span {
                        return (f.name == name).then_some(Ref::Field(owner, i));
                    }
                    ty = self.fields(owner)?[i].ty.clone();
                }
                // What a container of one type holds, `units[*]` of a `List<Unit>`.
                dz_ast::TieStep::Elements(_) => {
                    ty = match peel(&ty) {
                        Ty::Slice { elem, .. } | Ty::Array { elem, .. } => (**elem).clone(),
                        Ty::Named { args, .. } if args.len() == 1 => args[0].clone(),
                        _ => return None,
                    }
                }
                _ => return None,
            }
        }
        None
    }

    /// A field named by a `tie` of the type declared around it, `tie @items = m_data` (spec
    /// §6.7).
    fn tie_ref(&self, file: FileId, span: Span, name: &str) -> Option<Ref<'a>> {
        let table = self.table?;
        for &owner in &self.bodies(file).tied {
            let Some(sig) = table.struct_sig(owner) else { continue };
            let mut paths = sig.ties.iter().chain(&sig.keyed_tie).flat_map(|t| &t.paths);
            let around =
                |p: &&dz_ast::TiePath| p.span.start <= span.start && span.end <= p.span.end;
            if let Some(path) = paths.find(around) {
                let i = sig.fields.iter().position(|f| f.name == path.root.name)?;
                if path.root.span == span {
                    return Some(Ref::Field(owner, i));
                }
                return self.step_ref(path, sig.fields[i].ty.clone(), span, name);
            }
        }
        None
    }

    /// What a declaration's own name means, as a use of it would: a type, or a field of the
    /// struct around it.
    pub(super) fn decl_ref(&self, file: FileId, d: &Decl) -> Option<Ref<'a>> {
        let symbol_at = |span: Span| {
            (0..self.res.symbols.len() as u32).map(SymbolId).find(|s| {
                let sym = self.res.symbol(*s);
                sym.file == file && sym.span == span
            })
        };
        match d.kind {
            DeclKind::Struct | DeclKind::Union | DeclKind::Enum => {
                Some(Ref::Symbol(symbol_at(d.name_span)?))
            }
            DeclKind::Field => {
                let decls = self.outline(file);
                let (_, parent) = decls.named(d.name_span, index::has_a_name)?;
                let owner = symbol_at(parent?.name_span)?;
                let i = self.fields(owner)?.iter().position(|f| f.name == d.name)?;
                Some(Ref::Field(owner, i))
            }
            _ => None,
        }
    }

    /// A name found only as a token: `Foo`, `alias::Foo`, `Foo::member`.
    fn path_ref(&self, file: FileId, tokens: &[Token], i: usize, text: &str) -> Option<Ref<'a>> {
        let module = self.module_of(file)?;
        let name = tokens[i].text(text);
        // A declaration of the body around it is the module's under another name (D-0172).
        let written = |j: usize| {
            let lifted = self.a.local_uses.get(&(file, tokens[j].span));
            lifted.map_or_else(|| tokens[j].text(text), String::as_str)
        };
        // `f::Type`, the type of a `#for`'s field.
        if tokens.get(i + 1).map(|t| t.kind) == Some(TokenKind::ColonColon)
            && tokens.get(i + 2).is_some_and(|t| t.text(text) == "Type")
        {
            if let Some((b, c)) = self.loop_field(file, tokens[i].span.start, name) {
                return Some(Ref::LoopField(b, c));
            }
        }
        if i >= 2 && tokens[i - 1].kind == TokenKind::ColonColon && is_name(tokens[i - 2].kind) {
            // Every segment before this one, so `rl::shapes::Rectangle` walks the public
            // dependency `shapes` of `rl` (spec §3.2).
            let mut start = i - 2;
            while start >= 2
                && tokens[start - 1].kind == TokenKind::ColonColon
                && is_name(tokens[start - 2].kind)
            {
                start -= 2;
            }
            let mut path: Vec<&str> = (start..i - 1).step_by(2).map(written).collect();
            path.push(name);
            return self.segments_ref(module, file, &path);
        }
        // A `.member` the checker did not resolve has no answer a name lookup could give.
        if i >= 1 && tokens[i - 1].kind == TokenKind::Dot {
            return None;
        }
        self.segments_ref(module, file, &[written(i)])
    }

    /// What `path`, written in `file`, names.
    pub(super) fn segments_ref(
        &self,
        module: ModuleId,
        file: FileId,
        path: &[&str],
    ) -> Option<Ref<'a>> {
        let (name, before) = path.split_last()?;
        if before.is_empty() {
            return self.res.lookup_in_file(module, file, name).map(Ref::Symbol);
        }
        if let Some((m, used)) = self.res.module_prefix(file, before) {
            if used == before.len() {
                return self.res.lookup(m, name).map(Ref::Symbol);
            }
        }
        // `rl::Color::Red`, `Layer::Ui`: whatever the segments before name, then its member —
        // or, inside a C++ namespace, the declaration it holds.
        let (owner, used) = self.res.path_item(module, file, before)?;
        if used != before.len() {
            return None;
        }
        if let Some(inner) = self.res.inner(owner, name) {
            return Some(Ref::Symbol(inner));
        }
        Some(self.member_ref(owner, name))
    }

    fn member_ref(&self, owner: SymbolId, name: &str) -> Ref<'a> {
        if let Some(i) = self.variants(owner).and_then(|vs| vs.iter().position(|v| v.name == name))
        {
            return Ref::Variant(owner, i);
        }
        if let Some(i) = self.fields(owner).and_then(|fs| fs.iter().position(|f| f.name == name)) {
            return Ref::Field(owner, i);
        }
        Ref::Method(owner, name.to_owned())
    }

    /// The innermost `#for` around `offset` whose field is called `name`, by its condition.
    pub(super) fn loop_field(
        &self,
        file: FileId,
        offset: u32,
        name: &str,
    ) -> Option<(&'a Body, ExprId)> {
        let around = self.bodies(file).field_loops.at(offset);
        let called = |(b, c): &(&'a Body, ExprId)| self.field_name(b, *c) == Some(name);
        around.into_iter().map(|(_, l)| l).rfind(called)
    }

    /// What the `#for` with this condition calls its field.
    pub(super) fn field_name(&self, b: &'a Body, cond: ExprId) -> Option<&'a str> {
        let ExprKind::Fields { name, .. } = &b.expr(cond).kind else { return None };
        self.a.map.get(b.file).text().get(name.range())
    }
}
