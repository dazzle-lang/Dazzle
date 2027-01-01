//! Every place one thing is named.

use super::*;

impl<'a> Query<'a> {
    /// One identity per thing a name can mean: its declaration, with a constructor standing
    /// for its struct and an implementing method for the trait method it implements.
    pub(super) fn key(&self, t: &Target<'a>) -> Option<(FileId, Span)> {
        if let Target::Ref(Ref::Local(body, l)) = t {
            if let Some(outside) = self.gathered_in(body, *l) {
                return self.key(&Target::Ref(outside));
            }
        }
        // A variant that carries the struct of its name is written with that name alone, so the
        // two are one name (spec §7.5).
        let carried = match t {
            Target::Ref(Ref::Variant(s, v)) => self.variants(*s)?.get(*v)?.carries,
            Target::Decl(f, d) if d.kind == DeclKind::Variant => self.carried(*f, d),
            _ => None,
        };
        if let Some(s) = carried {
            let sym = self.res.symbol(s);
            return Some((sym.file, sym.span));
        }
        let (file, span) = match t {
            Target::Ref(Ref::Ctor(s, _)) => {
                let sym = self.res.symbol(*s);
                (sym.file, sym.span)
            }
            _ => self.target_definition(t)?,
        };
        let decls = self.outline(file);
        let Some((d, parent)) = decls.named(span, index::has_a_name) else {
            return Some((file, span));
        };
        match (d.kind, parent) {
            (DeclKind::Ctor, Some(p)) => Some((file, p.name_span)),
            (DeclKind::Method, Some(p)) if p.kind == DeclKind::Struct => {
                Some(self.first_declared(file, p.name_span, &d.name).unwrap_or((file, span)))
            }
            (DeclKind::Method, Some(p)) if p.kind == DeclKind::Impl => {
                // The trait the checker resolved for this `impl`, not one of its name
                // (T-0024).
                let resolved = self.table.and_then(|t| {
                    t.impls().iter().find(|i| i.file == file && i.span == p.name_span)
                });
                if let Some(imp) = resolved {
                    let found = self.decl_of(imp.trait_ref.trait_sym).and_then(|(f, td)| {
                        let m = td.children.iter().find(|c| c.name == d.name)?;
                        Some((f, m.name_span))
                    });
                    return Some(found.unwrap_or((file, span)));
                }
                let Some(trait_name) = &p.impl_trait else { return Some((file, span)) };
                for f in self.all_files() {
                    for td in self.decls(f).iter() {
                        if td.kind == DeclKind::Trait && &td.name == trait_name {
                            if let Some(m) = td.children.iter().find(|c| c.name == d.name) {
                                return Some((f, m.name_span));
                            }
                        }
                    }
                }
                Some((file, span))
            }
            _ => Some((file, span)),
        }
    }

    /// What `into` names, of the local each thread has by that name: they are one name, written once
    /// (spec §22.3).
    fn gathered_in(&self, body: &'a Body, l: LocalId) -> Option<Ref<'a>> {
        let local = body.local(l);
        for (b, e) in self.exprs_at(body.file, local.span.start) {
            if b.expr(e).span != local.span {
                continue;
            }
            let other = |r: &Ref<'a>| match r {
                Ref::Local(b, o) => !(std::ptr::eq(*b, body) && *o == l),
                _ => true,
            };
            let mut named = self.expr_refs(b, e).into_iter();
            if let Some(r) =
                named.find(|r| other(r) && self.name(r).as_deref() == Some(local.name.as_str()))
            {
                return Some(r);
            }
        }
        None
    }

    /// The struct the variant declared by `d` carries.
    fn carried(&self, file: FileId, d: &Decl) -> Option<SymbolId> {
        let symbols = self.res.symbols.iter().enumerate();
        symbols
            .filter(|(_, s)| s.file == file && s.kind == SymbolKind::Union)
            .filter_map(|(i, _)| self.variants(SymbolId(i as u32)))
            .flatten()
            .find(|v| d.span.start <= v.span.start && v.span.end <= d.span.end)?
            .carries
    }

    /// Where the method an `override` replaces is first declared: they are one name, up to the
    /// base that says `virtual` (spec §7.3).
    fn first_declared(&self, file: FileId, owner: Span, name: &str) -> Option<(FileId, Span)> {
        let table = self.table?;
        let symbols = self.res.symbols.iter();
        let at = symbols.enumerate().find(|(_, s)| s.file == file && s.span == owner)?.0;
        let mut sig = table.struct_sig(SymbolId(at as u32))?;
        let dispatch = |sig: &dz_check::StructSig, wanted: dz_ast::Dispatch| {
            sig.methods.iter().any(|(n, m)| base_name(n) == name && m.dispatch == wanted)
        };
        if !dispatch(sig, dz_ast::Dispatch::Override) {
            return None;
        }
        // A cycle of bases is reported elsewhere.
        for _ in 0..64 {
            let base = sig.base?;
            sig = table.struct_sig(base)?;
            if dispatch(sig, dz_ast::Dispatch::Virtual) {
                let (file, d) = self.methods_of(base).iter().find(|(_, d)| d.name == name)?.clone();
                return Some((file, d.name_span));
            }
        }
        None
    }

    pub(super) fn occurrences(
        &self,
        key: (FileId, Span),
        name: &str,
        include_declaration: bool,
    ) -> Vec<(FileId, Span)> {
        let mut out = Vec::new();
        for f in self.all_files() {
            let source = self.a.map.get(f);
            // The prelude is only searched for its own names.
            if is_pseudo(source.path()) && f != key.0 {
                continue;
            }
            let text = source.text();
            let tokens = dz_lex::lex(f, text).tokens;
            for (j, t) in tokens.iter().enumerate() {
                if !is_name(t.kind) || t.text(text) != name {
                    continue;
                }
                let same =
                    self.target_at(f, &tokens, text, j).and_then(|t| self.key(&t)) == Some(key);
                if same && (include_declaration || (f, t.span) != key) {
                    out.push((f, t.span));
                }
            }
        }
        out
    }
}
