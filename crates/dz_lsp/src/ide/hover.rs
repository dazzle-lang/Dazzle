//! Hover.

use super::*;

impl<'a> Query<'a> {
    pub(super) fn target_hover(&self, t: &Target<'a>) -> Option<String> {
        match t {
            Target::Decl(file, d) => {
                let shown = render(d);
                Some(match self.decl_ref(*file, d).and_then(|r| self.memory_notes(&r)) {
                    Some(notes) => format!("{shown}\n\n{notes}"),
                    None => shown,
                })
            }
            Target::Ref(r) => self.hover(r),
        }
    }

    /// `f: Serialize in T::fields`, as its loop declares it.
    pub(super) fn field_header(&self, b: &'a Body, cond: ExprId) -> Option<String> {
        let ExprKind::Fields { bounds, .. } = &b.expr(cond).kind else { return None };
        let table = self.table?;
        let bounds: Vec<String> =
            bounds.iter().map(|t| dz_check::trait_ref_name(self.res, table, t)).collect();
        let bounds = match bounds.is_empty() {
            true => String::new(),
            false => format!(": {}", bounds.join(" + ")),
        };
        // As written: `Self` in a trait has the trait's name as a type.
        let over = self.a.map.get(b.file).text().get(b.expr(cond).span.range())?;
        Some(format!("{}{bounds} in {over}", self.field_name(b, cond)?))
    }

    pub(super) fn hover(&self, r: &Ref<'a>) -> Option<String> {
        let shown = self.declared_hover(r)?;
        Some(match self.memory_notes(r) {
            Some(notes) => format!("{shown}\n\n{notes}"),
            None => shown,
        })
    }

    /// What hover says of where a value is (T-0071, T-0605): a type's size and alignment as
    /// the C output lays it out, a field's offset in its struct, that a pointer to a trait is
    /// two words, and that an `own` field makes its struct the owner of what it points at.
    fn memory_notes(&self, r: &Ref<'a>) -> Option<String> {
        let mut notes = Vec::new();
        match r {
            // A name a closure captured is held by reference, which its hover says.
            Ref::Local(b, l) if !b.params[..b.captures].contains(l) => {
                let ty = &b.local(*l).ty;
                notes.extend(self.pointer_note(ty));
                notes.extend(self.size_note(ty));
            }
            Ref::Symbol(s) => {
                let kind = self.res.symbol(*s).kind;
                let typed =
                    matches!(kind, SymbolKind::Struct | SymbolKind::Union | SymbolKind::Enum);
                // A generic type has a size only once its arguments are given: its uses say it.
                if typed && self.table?.type_params(*s).is_empty() {
                    notes.extend(self.size_note(&Ty::plain(*s)));
                }
            }
            Ref::Field(s, i) => {
                let f = self.fields(*s)?.get(*i)?;
                notes.extend(self.own_note(*s, &f.ty));
                notes.extend(self.pointer_note(&f.ty));
                let at = (self.table?.type_params(*s).is_empty())
                    .then(|| self.layout(&Ty::plain(*s)))
                    .flatten()
                    .and_then(|l| l.field(&f.name).cloned());
                match at {
                    Some(at) => notes.push(format!("offset {}, size {}", at.offset, at.size)),
                    None => notes.extend(self.size_note(&f.ty)),
                }
            }
            _ => {}
        }
        (!notes.is_empty()).then(|| notes.join("\n\n"))
    }

    /// `ty` as the C output lays it out, for the machine the editor runs on (T-0071).
    pub(super) fn layout(&self, ty: &Ty) -> Option<dz_c::sizes::Layout> {
        let a = self.a;
        let target = dz_c::sizes::Target::host();
        let (ws, table, hir, mono) = (a.ws.as_ref()?, self.table?, self.hir?, a.mono.as_ref()?);
        dz_c::sizes::layout_of(ws, self.res, table, hir, mono, &a.map, placed(a), ty, target)
    }

    fn size_note(&self, ty: &Ty) -> Option<String> {
        let l = self.layout(ty)?;
        Some(format!("size {}, align {}", l.size, l.align))
    }

    /// A pointer to a trait is the value's address and its trait's table, two words, where a
    /// pointer to a type is one (spec §7.6); a thin trait's, as `^Allocator`, is one word, its
    /// table the first thing in the value (D-0103).
    fn pointer_note(&self, ty: &Ty) -> Option<String> {
        let (Ty::Ptr { inner, .. } | Ty::OwnPtr { inner, .. } | Ty::Ref { inner, .. }) = ty else {
            return None;
        };
        let Ty::Named { sym, args } = &**inner else { return None };
        if !args.is_empty() || self.res.symbol(*sym).kind != SymbolKind::Trait {
            return None;
        }
        let pointer = dz_c::sizes::Target::host().pointer;
        Some(match self.layout(ty) {
            Some(l) if l.size == pointer => {
                "one word: the value's address; its trait's table is the first thing in the value"
                    .to_owned()
            }
            _ => "two words: the value's address and its trait's table".to_owned(),
        })
    }

    /// An `own` field is one pointer; what it says is that the struct holding it owns what
    /// it points at, frees it in its `drop`, and so moves rather than copies (spec §6.2).
    fn own_note(&self, owner: SymbolId, ty: &Ty) -> Option<String> {
        if !matches!(ty, Ty::OwnPtr { .. }) {
            return None;
        }
        let name = &self.res.symbol(owner).name;
        Some(format!(
            "own: one pointer, and `{name}` owns what it points at: its `drop` frees it, so \
             the struct moves and is not copied"
        ))
    }

    /// The hover as the declaration reads: a local's type, or what the declaration says.
    fn declared_hover(&self, r: &Ref<'a>) -> Option<String> {
        if let Ref::LoopField(b, c) = r {
            let f = self.field_name(b, *c)?;
            let header = code(&format!("#for {}", self.field_header(b, *c)?));
            return Some(format!(
                "{header}\n\nEach field in turn: `{f}.name()` is its name, `{f}::Type` its type, \
                 and `x[{f}]` the field of `x` (spec §13.6)."
            ));
        }
        if let Ref::Local(b, l) = r {
            let local = b.local(*l);
            // A name a closure captured is the binding around it, held by reference.
            if b.params[..b.captures].contains(l) {
                let held = match &local.ty {
                    Ty::Ref { inner, .. } => (**inner).clone(),
                    other => other.clone(),
                };
                let ty = type_name(self.res, &held);
                let note = format!("captured by the closure as {}", capture_name(local));
                return Some(format!("{}\n\n{note}", code(&format!("{}: {ty}", local.name))));
            }
            let ty = type_name(self.res, &local.ty);
            return Some(code(&match local.kind {
                LocalKind::Param => format!("{}: {ty}", local.name),
                _ if local.mutable => format!("let mut {}: {ty}", local.name),
                _ => format!("let {}: {ty}", local.name),
            }));
        }
        // An imported declaration is not written in Dazzle anywhere, so there is no source
        // to quote: its signature is rebuilt from the types the checker gave it, and its
        // documentation comes from the header (spec §15.2).
        if let Ref::Symbol(s) = r {
            if let Some(h) = self.foreign_hover(*s) {
                return Some(h);
            }
        }
        let (file, span) = self.definition(r)?;
        self.decl_at(file, span).map(|d| render(&d))
    }

    /// What an imported C or C++ name is, as Dazzle sees it, with the header's own comment.
    fn foreign_hover(&self, sym: SymbolId) -> Option<String> {
        let (head, docs, cpp, module) = self.foreign_decl(sym)?;
        // Where it came from, since the file it is "declared" in is a C header.
        let mut out = code(&format!("{head}\n// {cpp}, from {module}"));
        if !docs.is_empty() {
            out.push_str("\n\n---\n\n");
            out.push_str(&doxygen(&docs));
        }
        Some(out)
    }
}
