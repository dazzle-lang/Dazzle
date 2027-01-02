//! Struct, variant, array and flags literals (spec §5.3, §7.3, §7.4).

use super::*;
use crate::bounds::Given;

impl Body<'_, '_> {
    pub(super) fn struct_literal(
        &mut self,
        ty: &Ty,
        written: Option<&Path>,
        fields: &[FieldInit],
        span: Span,
    ) -> hir::ExprKind {
        // The struct the language provides is built by it: a location is `#location`'s.
        // An `Error` is `std`'s, and a literal of it is an ordinary one (T-0617).
        if let Ty::Builtin(b) = ty {
            let (name, how) = match b {
                ty::BuiltinTy::SourceLocation => {
                    ("SourceLocation", "take one with `#location` (spec §12.7)")
                }
            };
            self.cx.error_help(
                codes::BUILTIN_LITERAL,
                span,
                format!("`{name}` is provided by the language, and is not built with a literal"),
                "not a literal the language accepts",
                how.to_owned(),
            );
        }
        let built = ty.named().filter(|&s| self.cx.res.symbol(s).kind != SymbolKind::Trait);
        let Some((sym, sig)) = built.and_then(|s| Some((s, self.cx.table.struct_sig(s).cloned()?)))
        else {
            for f in fields {
                self.expr(&f.value, None);
            }
            self.refuse_no_fields(ty, span);
            return hir::ExprKind::Error;
        };
        // A literal of an instantiation checks its fields against the instantiated types:
        // `Pair<f32>{ first: 1.5 }` wants an `f32`, not the `T` the declaration wrote
        // (spec §8.4). Empty arguments leave a plain struct's fields as they are.
        let args = match ty {
            Ty::Named { args, .. } => args.clone(),
            _ => Vec::new(),
        };
        let instantiated: Vec<crate::FieldSig> = sig
            .fields
            .iter()
            .zip(self.cx.table.field_types(sym, &args, &sig.fields))
            .map(|(f, t)| crate::FieldSig { ty: t, ..f.clone() })
            .collect();
        let owner = self.cx.res.symbol(sym).name.clone();
        self.refuse_abstract(sym, span);
        // A type with a constructor is built through it, never field by field: the
        // constructor is what establishes whatever invariant the type has, and a literal
        // would step around it. A base's constructor counts, since building the derived
        // type builds the base (spec §7.2, §7.3, 18.32). An imported C or C++ struct is
        // exempt: its "constructor" is the C++ one, and a C struct's literal is how §15.2
        // says to write one.
        if !sig.is_union && self.cx.ws.module(self.cx.res.symbol(sym).module).foreign.is_none() {
            let with_ctor = self
                .cx
                .table
                .with_bases(sym)
                .into_iter()
                .find(|s| self.cx.table.struct_sig(*s).is_some_and(|x| !x.ctors.is_empty()));
            if let Some(c) = with_ctor {
                let cname = self.cx.res.symbol(c).name.clone();
                let help = if c == sym {
                    format!("call it: `{owner}(…)` (spec §7.2)")
                } else {
                    format!(
                        "`{owner}` inherits from `{cname}`, which has one, so a `{owner}` \
                         is built through a constructor of its own — give `{owner}` one, \
                         written `{owner}(…) : {cname}(…) {{ … }}` (spec §7.3)"
                    )
                };
                self.cx.error_help(
                    codes::MISSING_BASE_INIT,
                    span,
                    format!("`{owner}` has a constructor, so it is not built with a literal"),
                    format!("`{cname}` declares a constructor"),
                    help,
                );
            }
        }
        // A C++ class only a constructor makes is no aggregate, or holds a member C++ builds
        // by running code: a literal would write its fields and leave out a vtable, so a
        // virtual call on it would crash, or step around what a constructor does (spec
        // §15.2, T-0367, T-0375).
        if sig.ctor_only {
            // Named as the literal wrote it, `pr::Poly` through a namespace the recipe
            // opens, which is what the constructor's call is written with too.
            let name = match written {
                Some(p) => {
                    p.segments.iter().map(|s| s.name.name.as_str()).collect::<Vec<_>>().join("::")
                }
                None => crate::type_name_in_file(self.cx.res, self.cx.file, ty),
            };
            let why = "a C++ class with virtual functions, a `virtual` base, a constructor of \
                       its own, a reference, private or protected member, or a member or base \
                       that is such a class or has no default constructor, is made only by \
                       running a constructor";
            let help = if sig.ctors.is_empty() {
                format!(
                    "{why}, and this one has none Dazzle can call: write a C++ function that \
                     makes one, in a file the recipe's `sources` build, and import it \
                     (spec §15.2, §15.6)"
                )
            } else {
                // `Poly()` where that is all there is, and `ImVec2(…)` where the fields the
                // literal meant to set are the arguments of one.
                let args = if sig.ctors.iter().all(|c| c.params.is_empty()) { "" } else { "…" };
                format!("{why}; call one: `{name}({args})` (spec §15.2)")
            };
            self.cx.error_help(
                codes::CPP_CLASS_LITERAL,
                span,
                format!("`{name}` is built by a C++ constructor, not with a literal"),
                "a literal skips its constructor",
                help,
            );
        }
        // An imported C union's members are one piece of memory, so writing two of them
        // writes the same bytes twice and only the last survives (spec §15.2, §18.41).
        if sig.is_union && fields.len() > 1 {
            self.cx.error_help(
                codes::UNION_LITERAL,
                span,
                format!("`{owner}` is a C union, so this sets {} of its members", fields.len()),
                "they are the same memory",
                "set the one you mean; the others are whatever those bytes then hold \
                 (spec §15.2)",
            );
        }
        for (i, f) in fields.iter().enumerate() {
            let name = f.name.as_ref().map_or_else(
                || instantiated.get(i).map(|x| x.name.clone()),
                |n| Some(n.name.clone()),
            );
            if let Some(name) = name.filter(|n| self.cx.table.tag_vouches_for(sym, n)) {
                let at = f.name.as_ref().map_or(f.value.span, |n| n.span);
                let help = super::places::tagged_write_help(&owner);
                self.require_unsafe_because(at, &format!("writing `{name}`"), help);
            }
        }
        let values = self.field_values(&instantiated, Some(sym), &owner, fields, span);
        for f in fields {
            let Some(name) = &f.name else { continue };
            let field = instantiated.iter().find(|x| x.name == name.name && x.bit_width > 0);
            if let Some(field) = field.cloned() {
                self.check_bitfield_constant(&field, &f.value);
            }
        }
        hir::ExprKind::StructLit { ty: sym, fields: values }
    }

    /// `E{}` of an `enum`, a `union`, a trait, a type parameter or a number: none has fields for a
    /// literal to give (T-1514). A type that is wrong already has been said so.
    fn refuse_no_fields(&mut self, ty: &Ty, span: Span) {
        if matches!(ty, Ty::Error | Ty::Builtin(_)) {
            return;
        }
        let shown = crate::type_name_in_file(self.cx.res, self.cx.file, ty);
        let kind = ty.named().map(|sym| self.cx.res.symbol(sym).kind);
        let (what, help) = match kind {
            Some(SymbolKind::Enum) if self.cx.table.is_flags_enum(ty) => (
                "an enum",
                format!(
                    "several of its flags are `.{{ .…, .… }}` where a `{shown}` is wanted, and one is \
                     `{shown}::…` (spec §7.4)"
                ),
            ),
            Some(SymbolKind::Enum) => {
                ("an enum", format!("name one of its variants, `{shown}::…` (spec §7.4)"))
            }
            Some(SymbolKind::Union) => {
                ("a union", format!("build one of its variants, `{shown}::…{{ … }}` (spec §7.5)"))
            }
            Some(SymbolKind::Trait) => (
                "a trait",
                "build a type that implements it, and take a reference to that (spec §7.6)"
                    .to_owned(),
            ),
            _ if matches!(ty, Ty::Param(_)) => (
                "a type parameter",
                "take the value from the caller, or have a trait's function make it (spec §8.1)"
                    .to_owned(),
            ),
            _ => ("not a struct", "write a value of it, as `0` is one of an `i32`".to_owned()),
        };
        self.cx.error_help(
            codes::TYPE_MISMATCH,
            span,
            format!("`{shown}` is {what}, and has no fields to build it from"),
            "a literal is a struct's",
            help,
        );
    }

    /// Check a brace-initialiser against a declared field list, returning one slot per
    /// field in **declaration** order with `None` where the declared default applies.
    ///
    /// Shared by struct literals and union-variant literals, which differ only in where
    /// the field list comes from (spec §7.3, §7.5).
    fn field_values(
        &mut self,
        decl: &[crate::FieldSig],
        vis_owner: Option<SymbolId>,
        owner: &str,
        fields: &[FieldInit],
        span: Span,
    ) -> Vec<Option<hir::ExprId>> {
        let decl = decl.to_vec();
        let mut values: Vec<Option<hir::ExprId>> = vec![None; decl.len()];

        let positional = fields.iter().all(|f| f.name.is_none()) && !fields.is_empty();
        if positional {
            // `Vec3{1, 2, 3}` is allowed only when every field is listed (spec §7.3).
            if fields.len() != decl.len() {
                let (want, got) = (decl.len(), fields.len());
                self.cx.error_help(
                    codes::MISSING_FIELD,
                    span,
                    format!("`{owner}` has {want} fields, found {got}"),
                    "wrong number of values",
                    "positional initialisation requires every field; use `name: value` \
                     otherwise (spec §7.3)",
                );
            }
            for (i, (f, d)) in fields.iter().zip(&decl).enumerate() {
                let want = self.subst(&d.ty);
                let c = self.expr(&f.value, Some(&want));
                self.expect(&want, &c.ty, f.value.span);
                self.own_store(&want, &f.value, c.id);
                values[i] = Some(c.id);
            }
            return values;
        }

        let mut seen: Vec<&str> = Vec::new();
        let mut mixed = false;
        let mut written: Vec<usize> = Vec::with_capacity(fields.len());
        for f in fields {
            let Some(name) = &f.name else {
                if !mixed {
                    self.refuse_unnamed_value(&decl, owner, &f.value);
                }
                mixed = true;
                self.expr(&f.value, None);
                continue;
            };
            let found = decl.iter().position(|x| x.name == name.name);
            let Some(field) = found.map(|i| &decl[i]) else {
                let names: Vec<String> = decl.iter().map(|x| x.name.clone()).collect();
                let suggestion = dz_resolve::closest(&name.name, names.iter().map(String::as_str));
                let mut d = dz_diag::Diagnostic::error(
                    codes::NO_SUCH_FIELD,
                    format!("`{owner}` has no field `{}`", name.name),
                )
                .at(self.cx.file, name.span, "unknown field");
                if let Some(s) = suggestion {
                    d = d.did_you_mean(&s);
                }
                self.cx.diags.push(d);
                self.expr(&f.value, None);
                continue;
            };
            if seen.contains(&name.name.as_str()) {
                self.cx.error(
                    codes::DUPLICATE_FIELD,
                    name.span,
                    format!("field `{}` is initialised twice", name.name),
                    "duplicate initialiser",
                );
            }
            seen.push(&name.name);
            let (decl_name, decl_vis, decl_span, decl_ty) =
                (field.name.clone(), field.vis, field.span, field.ty.clone());
            if let Some(sym) = vis_owner {
                let sym = self.cx.table.field_declarer(sym, &decl_name);
                self.check_member_visible(sym, &decl_name, decl_vis, decl_span, name.span, "field");
            }
            let want = self.subst(&decl_ty);
            let c = self.expr(&f.value, Some(&want));
            self.expect(&want, &c.ty, f.value.span);
            self.own_store(&want, &f.value, c.id);
            if let Some(i) = found {
                if values[i].replace(c.id).is_none() {
                    written.push(i);
                }
            }
        }
        // They run as written, and are held as declared (spec §7.2).
        if !written.is_sorted() {
            let given: Vec<usize> = (0..values.len()).filter(|&i| values[i].is_some()).collect();
            let place = |i: &usize| given.iter().position(|g| g == i).unwrap_or(0) as u32;
            let order = written.iter().map(place).collect();
            self.hir.mark_arg_order(values.iter().flatten().copied().collect(), order);
        }

        // What the value with no name was for is not known, so nothing is said to be missing.
        if mixed {
            return values;
        }

        // Anything omitted must have a default: its declared one, or its type's where the
        // literal is written, as `let x: T` asks of a type (spec §6.2, §7.3, D-0132). A
        // reference has none, nor a type whose only constructors take arguments.
        let omitted: Vec<crate::FieldSig> = decl
            .iter()
            .filter(|d| !d.has_default && !seen.contains(&d.name.as_str()))
            .cloned()
            .collect();
        let missing: Vec<String> = omitted
            .iter()
            .filter(|d| {
                let ty = self.subst(&d.ty);
                // What is wrong with such a field's type has been said.
                if ty.is_error() {
                    return false;
                }
                ty.is_wildcard()
                    || self.cx.table.holds_reference(&ty)
                    || matches!(ty, Ty::Ref { .. })
                    || self
                        .cx
                        .table
                        .missing_default(self.cx.res, &ty, self.cx.module, self.self_ty)
                        .is_some()
            })
            .map(|d| format!("`{}`", d.name))
            .collect();
        for d in &omitted {
            let ty = self.subst(&d.ty);
            self.note_default_ctors(span, &ty, 0);
        }
        if !missing.is_empty() {
            let list = missing.join(", ");
            self.cx.error_help(
                codes::MISSING_FIELD,
                span,
                format!(
                    "missing {} in `{owner}`",
                    if missing.len() == 1 { "field" } else { "fields" }
                ),
                format!("{list} not initialised"),
                "a field may be left out when it has a default: its own `= …`, or its \
                 type's, which a reference, a function value, an enum with no variant that is 0 and \
                 a type whose constructors all take arguments do not have; one that may be \
                 missing is optional, `(fn())?` (spec §5.4, §6.2)",
            );
        }
        values
    }

    /// `Hero{ hp, name: n }`: a value with no name among named ones, whose place nothing says
    /// (spec §7.3, T-1201). A call refuses the same of its arguments.
    fn refuse_unnamed_value(&mut self, decl: &[crate::FieldSig], owner: &str, value: &Expr) {
        let mut d = dz_diag::Diagnostic::error(
            codes::BAD_NAMED_ARG,
            format!("a value without a name in `{owner}{{ … }}`, whose others have one"),
        )
        .at(self.cx.file, value.span, "for which field?");
        let field = match &value.kind {
            ExprKind::Path(p) if p.segments.len() == 1 && p.segments[0].generics.is_empty() => {
                let name = &p.segments[0].name.name;
                decl.iter().any(|f| f.name == *name).then(|| name.clone())
            }
            _ => None,
        };
        d = match field {
            Some(name) => {
                let named = format!("{name}: {name}");
                let d = d.with_help(format!(
                    "write `{named}`: a field is named even where its value has the same name \
                     (spec §7.3)"
                ));
                match self.cx.written_fix(value.span, &name, &named) {
                    Some(edit) => d.with_fix(format!("write `{named}`"), vec![edit]),
                    None => d,
                }
            }
            None => d.with_help(
                "a literal gives every value a name, `x: 1`, or none and lists every field in \
                 order (spec §7.3)",
            ),
        };
        self.cx.diags.push(d);
    }

    /// `Shape::Circle{ radius: 2 }` — a union variant's payload, which is a field list of
    /// the variant's own rather than of any struct (spec §7.5).
    pub(super) fn union_variant_literal(
        &mut self,
        owner: SymbolId,
        args: &[Ty],
        index: usize,
        fields: &[FieldInit],
        span: Span,
    ) -> hir::ExprKind {
        let variant = match self.cx.table.get(owner) {
            Some(ItemSig::Union { variants, .. }) => variants.get(index).cloned(),
            _ => None,
        };
        let Some(variant) = variant else { return hir::ExprKind::Error };
        // A variant carrying a struct is built as that struct is: its fields, its defaults,
        // its visibility, and none of it when it has a constructor (spec §7.5, 18.45).
        if let Some(carried) = variant.carries {
            return match self.struct_literal(&Ty::plain(carried), None, fields, span) {
                hir::ExprKind::StructLit { fields: payload, .. } => {
                    hir::ExprKind::UnionVariant { owner, index, payload, whole: false }
                }
                _ => hir::ExprKind::Error,
            };
        }
        let name = format!("{}::{}", self.cx.res.symbol(owner).name, variant.name);
        // A `Maybe<i32>::Some{ value: 4 }` checks `value` against `i32`, not `T` (spec §8.4).
        let instantiated: Vec<crate::FieldSig> = variant
            .fields
            .iter()
            .zip(self.cx.table.field_types(owner, args, &variant.fields))
            .map(|(f, t)| crate::FieldSig { ty: t, ..f.clone() })
            .collect();
        // Visibility is the union's, not a per-field thing: a variant's fields are as
        // public as the variant is, so nothing is checked per field here.
        let payload = self.field_values(&instantiated, None, &name, fields, span);
        hir::ExprKind::UnionVariant { owner, index, payload, whole: false }
    }

    /// The type arguments a variant path gives its union: `Maybe<i32>::Some` says them,
    /// `let m: Maybe<i32> = Maybe::Nothing` takes them from what is expected, and inside
    /// `Maybe<T>`'s own body a bare `Maybe` is `Maybe<T>`. Failing those, the payload says
    /// them, as a generic call's arguments do: `Choice::One{ value: 4 }` is a `Choice<i32>`
    /// (spec §8.1). A variant with nothing to infer from is DZ0534.
    pub(super) fn variant_args(
        &mut self,
        p: &Path,
        owner: SymbolId,
        expected: Option<&Ty>,
        payload: Option<(usize, &[FieldInit])>,
    ) -> Vec<Ty> {
        let params: Vec<u32> =
            self.cx.table.type_params(owner).iter().map(|d| d.param.id).collect();
        if params.is_empty() || p.segments.len() < 2 {
            return Vec::new();
        }
        let seg = &p.segments[p.segments.len() - 2];
        if seg.generics.is_empty() {
            if let Some(Ty::Named { sym, args }) = expected.map(|t| self.subst(t)) {
                if sym == owner && !args.is_empty() && !args.iter().any(Ty::has_params) {
                    return args;
                }
            }
            if let Some(args) = self.infer_variant_args(owner, &params, payload) {
                let given = (0..args.len()).map(|i| Given::whole(i, seg.span)).collect();
                self.cx.hold_to_bounds(owner, &args, given);
                return args;
            }
        }
        self.owner_args(owner, seg)
    }

    /// Solve a generic union's parameters from a variant literal's field values.
    fn infer_variant_args(
        &mut self,
        owner: SymbolId,
        params: &[u32],
        payload: Option<(usize, &[FieldInit])>,
    ) -> Option<Vec<Ty>> {
        let (index, fields) = payload?;
        let variant = match self.cx.table.get(owner) {
            Some(ItemSig::Union { variants, .. }) => variants.get(index)?.clone(),
            _ => return None,
        };
        let mut map = HashMap::new();
        let mut told = Vec::new();
        for (i, f) in fields.iter().enumerate() {
            let decl = match &f.name {
                Some(n) => variant.fields.iter().find(|d| d.name == n.name),
                None => variant.fields.get(i),
            };
            let Some(decl) = decl else { continue };
            told.push((decl.ty.clone(), self.own_quiet(&f.value)));
        }
        self.solve_told(&told, &[], None, &mut map);
        params.iter().map(|id| map.get(id).cloned()).collect()
    }

    /// If `p` names a union variant, the union and the variant's position.
    pub(super) fn union_variant_path(&self, p: &Path) -> Option<(SymbolId, usize)> {
        if p.segments.len() < 2 {
            return None;
        }
        let sym = self.path_symbol(p)?;
        let ItemSig::Union { variants, .. } = self.cx.table.get(sym)? else {
            return None;
        };
        let last = &p.segments.last()?.name.name;
        let index = variants.iter().position(|v| v.name == *last)?;
        Some((sym, index))
    }

    /// Whether `&[]`, or `&mut []` if `mutable`, is wanted as a slice, and so is one of nothing.
    pub(super) fn wants_slice(&self, expected: Option<&Ty>, mutable: bool) -> bool {
        let want = expected.map(|t| self.subst(t));
        match want.as_ref().and_then(slice_wanted) {
            Some(Ty::Slice { mutable: written, .. }) => mutable || !written,
            Some(_) => !mutable,
            None => false,
        }
    }

    /// The type a tuple or an array written out, or a closure, has where `expected` is wanted: `(5, 7)` where an
    /// `(i64, f32)?` is wanted is an `(i64, f32)`, which is then there (spec §9.1, T-1528).
    pub(super) fn wanted_inside(&self, expected: Option<&Ty>) -> Option<Ty> {
        match expected.map(|t| self.subst(t))? {
            Ty::Optional(inner) => Some((*inner).clone()),
            t => Some(t),
        }
    }

    /// `[1, 2, 3]` (spec §5.3).
    ///
    /// The element type comes from the annotation when there is one — including from a
    /// slice annotation, since a literal may be *passed* where a slice is wanted — so
    /// `[4]f32 = [1, 2, 3, 4]` gives four `f32`s rather than four `i32`s that would then
    /// need a conversion Dazzle does not have (§5.1). With no annotation the elements must
    /// agree with each other and an untyped one defaults as §2.5 says.
    pub(super) fn array_literal(
        &mut self,
        elems: &[Expr],
        e: &Expr,
        expected: Option<&Ty>,
    ) -> Checked {
        let want = self.wanted_inside(expected);
        if let Some(Ty::Named { sym, args }) = &want {
            if let Some(kind) = self.collection_kind(*sym) {
                return self.collection_literal(*sym, args, kind, elems, e);
            }
        }
        if let Some(entry) = elems.iter().find(|x| matches!(x.kind, ExprKind::Pair { .. })) {
            return self.entries_of_no_map(entry, want.as_ref(), elems, e);
        }
        // `[]` where a slice is wanted is a slice of nothing, not of an array that is about to
        // go: it views no memory, so it may be kept and returned (spec §5.3, D-0228).
        if let (true, Some(ty)) = (elems.is_empty(), want.as_ref().and_then(slice_wanted)) {
            return self.mk(e, ty.clone(), hir::ExprKind::ArrayLit(Vec::new()));
        }
        if let (true, Some(t)) = (elems.is_empty(), &want) {
            if self.no_empty_array(t, e) {
                return self.mk(e, Ty::Error, hir::ExprKind::ArrayLit(Vec::new()));
            }
        }
        let want_elem = match &want {
            Some(Ty::Array { elem, .. } | Ty::Slice { elem, .. }) => Some((**elem).clone()),
            _ => None,
        };
        let want_len = match &want {
            Some(Ty::Array { len, .. }) => Some(*len),
            _ => None,
        };

        let mut ids = Vec::new();
        let mut found: Option<Ty> = None;
        for x in elems {
            let mut c = self.own_expr(x, want_elem.as_ref());
            if want_elem.is_none() {
                c = self.part_value(x, c);
            }
            match &want_elem {
                Some(w) if !w.mentions_error() => self.expect(w, &c.ty, x.span),
                // No annotation: the first element sets the type and the rest must join
                // with it. One diagnostic per disagreeing element, at that element. Nor does a
                // type that is wrong say anything: it may be this very array's, found when a
                // generic call asked it quietly what its parameter is (T-1517).
                _ => {
                    found = match found {
                        None => Some(c.ty.clone()),
                        Some(prev) => match self.joined(&prev, &c.ty) {
                            Some(j) => Some(j),
                            None if prev.mentions_error() || c.ty.mentions_error() => {
                                Some(Ty::Error)
                            }
                            None => {
                                // Shown defaulted: an unannotated `[1, "two"]` is settling
                                // on `i32`, and `{integer}` would name a thing the user
                                // cannot write (spec §2.5).
                                let (a, b) = (
                                    self.cx.name_of(&prev.defaulted()),
                                    self.cx.name_of(&c.ty.defaulted()),
                                );
                                self.cx.error_help(
                                    codes::TYPE_MISMATCH,
                                    x.span,
                                    format!("this array's elements disagree: `{a}` and `{b}`"),
                                    format!("expected `{a}`, found `{b}`"),
                                    "every element of an array has the same type; annotate \
                                     the binding to say which (spec §5.3)",
                                );
                                Some(Ty::Error)
                            }
                        },
                    }
                }
            }
            ids.push(c.id);
        }

        let elem = want_elem.or(found).map(|t| t.defaulted()).unwrap_or_else(|| {
            // `[]` with nothing to read an element type from.
            self.cx.error_help(
                codes::NO_CONTEXT_FOR_LITERAL,
                e.span,
                "cannot infer the element type of an empty array",
                "no expected type here",
                "annotate the binding, e.g. `let a: [0]i32 = []` (spec §5.3)",
            );
            Ty::Error
        });

        // The length is exactly what is written (spec §5.3). On a mismatch the *expected*
        // length is reported back, so the outer check does not restate the same mistake.
        let len = match want_len {
            Some(n) if n != elems.len() as u64 => {
                let shown = self.cx.name_of(want.as_ref().expect("want_len implies want"));
                let got = elems.len();
                self.cx.error_help(
                    codes::TYPE_MISMATCH,
                    e.span,
                    format!("expected `{shown}`, found {got} {}", plural(got, "element")),
                    format!("this array has {got} {}", plural(got, "element")),
                    "an array literal lists exactly as many elements as its type has; \
                     `let mut a: [N]T` gives a zeroed one instead (spec §5.3, §6.2)",
                );
                n
            }
            _ => elems.len() as u64,
        };

        // With no annotation, a literal element takes the type the others settled on:
        // `[x.cos(), -1.0]` with `x: f32` is two `f32`s, not an `f32` and an `f64` (T-0739).
        for &id in &ids {
            self.settle_literal_arm(id, &elem, "elements");
        }

        let ty = Ty::Array { len, elem: Arc::new(elem) };
        self.mk(e, ty, hir::ExprKind::ArrayLit(ids))
    }

    /// `[]` where a type that is no array is wanted, `let xs: SlotMap<i32> = []`: the one mistake is
    /// the type, and not also that nothing says what an element is. Whether it is one.
    fn no_empty_array(&mut self, want: &Ty, e: &Expr) -> bool {
        let inner = match want {
            Ty::Optional(t) => &**t,
            t => t,
        };
        let holds = match inner {
            Ty::Named { .. } => crate::ties::path_element(&self.cx.table, inner).is_some(),
            Ty::Int(_) | Ty::Float(_) | Ty::Bool | Ty::Str | Ty::Tuple(_) => false,
            _ => return false,
        };
        let (want, made) = (self.cx.name_of(want), self.cx.name_of(inner));
        let help = match holds {
            true => {
                format!("an empty one is `{made}()`; `[]` is an empty array or slice (spec §5.3)")
            }
            false => "`[]` is an empty array or slice (spec §5.3)".to_owned(),
        };
        self.cx.error_help(
            codes::TYPE_MISMATCH,
            e.span,
            format!("expected `{want}`, found an empty array"),
            "this is an empty array",
            help,
        );
        true
    }

    /// An array that is not a place cannot be *stored* as a slice (spec §5.3).
    ///
    /// The slice would point at a temporary that is gone by the end of the statement. Keyed
    /// on placehood rather than on the syntax, so it also catches an array coming out of an
    /// `if` or a call, and still allows slicing a local or a field — those outlive the
    /// binding. Storing sites call this; an argument does not, because a temporary passed to
    /// a call outlives the call.
    pub(super) fn reject_temporary_slice(&mut self, target: &Ty, value: &Expr, value_ty: &Ty) {
        let (Ty::Slice { .. }, Ty::Array { .. }) = (&self.subst(target), &self.subst(value_ty))
        else {
            return;
        };
        // `&a` and `&mut a` are the array `a` as a slice, as `a` is (T-0582): whether it is a
        // place is asked of `a`, so `&[1, 2]` stays refused.
        let array = match &value.kind {
            ExprKind::Ref { expr, .. } => expr.as_ref(),
            _ => value,
        };
        // A name is never a temporary the checker can see: a constant declared in a type or
        // named through its module, `Tab::ROWS`, is one object where it is built from
        // constants, and the ownership checks end any other with its block (T-0769).
        if matches!(array.kind, ExprKind::Path(_)) || self.place_mutability(array).is_some() {
            return;
        }
        let shown = self.cx.name_of(target);
        self.cx.error_help(
            codes::NOT_MUTABLE,
            value.span,
            format!("cannot store a temporary array as `{shown}`"),
            "this array does not outlive the statement",
            "a slice is a view, so it would point at storage that is already gone — bind \
             the array first, then take a slice of the binding (spec §5.3)",
        );
    }

    pub(super) fn dot_infer(
        &mut self,
        want: &Ty,
        name: &Ident,
        init: Option<&[FieldInit]>,
        span: Span,
    ) -> hir::ExprKind {
        let Some(sym) = want.named() else {
            // `.Variant` takes its variant from an enum or a union; an expected type that is
            // neither leaves nothing to infer from. Saying nothing here let the mistake
            // through in silence — `.NotAThing` where a `u32` was wanted checked clean.
            if !want.is_wildcard() {
                let shown = self.cx.name_of(want);
                self.cx.error_help(
                    codes::NO_SUCH_FIELD,
                    name.span,
                    format!("`{shown}` has no variants"),
                    format!("`.{}` needs an enum or a union", name.name),
                    format!(
                        "what is wanted here is a `{shown}`; write the value itself, or name \
                         the type it belongs to: `SomeEnum::{}` (spec §7.4)",
                        name.name
                    ),
                );
            }
            return hir::ExprKind::Error;
        };
        let is_enum = matches!(self.cx.table.get(sym), Some(ItemSig::Enum { .. }));
        let found = match self.cx.table.get(sym) {
            Some(ItemSig::Enum { variants, .. }) | Some(ItemSig::Union { variants, .. }) => {
                variants.iter().position(|v| v.name == name.name)
            }
            _ => None,
        };
        if found.is_none() {
            let owner = self.cx.res.symbol(sym).name.clone();
            // A struct's `.NAME` is one of its constants (D-0175).
            let (names, what): (Vec<String>, _) = match self.cx.table.get(sym) {
                Some(ItemSig::Enum { variants, .. }) | Some(ItemSig::Union { variants, .. }) => {
                    (variants.iter().map(|v| v.name.clone()).collect(), "variant")
                }
                Some(ItemSig::Struct(st)) => {
                    (st.consts.iter().map(|c| c.name.clone()).collect(), "constant")
                }
                _ => (Vec::new(), "variant"),
            };
            let suggestion = dz_resolve::closest(&name.name, names.iter().map(String::as_str));
            let mut d = dz_diag::Diagnostic::error(
                codes::NO_SUCH_FIELD,
                format!("`{owner}` has no {what} `{}`", name.name),
            )
            .at(self.cx.file, name.span, format!("unknown {what}"));
            if let Some(s) = suggestion {
                d = d.did_you_mean(&s);
            }
            self.cx.diags.push(d);
        }
        // A variant with a payload is written `.Circle{ radius: 1 }`; the payload is the
        // variant's own field list, which the union's signature carries (spec §7.5).
        match found {
            Some(index) if is_enum => {
                for f in init.unwrap_or(&[]) {
                    self.expr(&f.value, None);
                }
                hir::ExprKind::EnumVariant { owner: sym, index }
            }
            Some(index) => {
                let args = match want {
                    Ty::Named { args, .. } => args.clone(),
                    _ => Vec::new(),
                };
                self.union_variant_literal(sym, &args, index, init.unwrap_or(&[]), span)
            }
            None => {
                for f in init.unwrap_or(&[]) {
                    self.expr(&f.value, None);
                }
                hir::ExprKind::Error
            }
        }
    }

    /// `.NAME` as a constant of the struct wanted, `Color::MAROON` where a `Color` is wanted
    /// (D-0175). `None` where the type has no constant by that name, which leaves `.NAME` to
    /// be a variant, or the error that it is neither.
    pub(super) fn dot_const(&mut self, want: &Ty, name: &Ident, span: Span) -> Option<Checked> {
        let sym = want.named()?;
        let Some(ItemSig::Struct(st)) = self.cx.table.get(sym) else { return None };
        let c = st.consts.iter().find(|c| c.name == name.name).cloned()?;
        self.check_member_visible(sym, &c.name, c.vis, c.span, name.span, "constant");
        let kind = hir::ExprKind::AssocConst { owner: sym, name: c.name };
        Some(self.hir.expr(span, c.ty, kind))
    }

    /// `.{…}`: a struct literal whose type is the one wanted (D-0175), as `.Variant` is a
    /// variant of the enum wanted. Where nothing is wanted it is `DZ0521`, as `let s =
    /// .Selected` is.
    pub(super) fn dot_literal(
        &mut self,
        fields: &[FieldInit],
        e: &Expr,
        expected: Option<&Ty>,
    ) -> Checked {
        let want = match expected.map(|t| self.subst(t)) {
            Some(Ty::Optional(inner)) => Some((*inner).clone()),
            other => other,
        };
        let struct_wanted = want
            .as_ref()
            .and_then(|t| t.named())
            .is_some_and(|sym| self.cx.table.struct_sig(sym).is_some());
        if let Some(flags) = want.as_ref().filter(|t| self.cx.table.is_flags_enum(t)) {
            return self.flags_literal(flags, fields, e);
        }
        match want {
            Some(want) if struct_wanted => {
                let kind = self.struct_literal(&want, None, fields, e.span);
                self.mk(e, want, kind)
            }
            Some(want) if want.is_wildcard() => {
                for f in fields {
                    self.expr(&f.value, None);
                }
                self.mk(e, Ty::Error, hir::ExprKind::Error)
            }
            Some(want) => {
                let shown = self.cx.name_of(&want);
                self.cx.error_help(
                    codes::TYPE_MISMATCH,
                    e.span,
                    format!("`.{{…}}` builds a struct, but `{shown}` is wanted here"),
                    "not a struct",
                    format!(
                        "`.{{…}}` is a literal of the struct wanted where it is written; for a \
                         `{shown}`, write the value itself (spec §7.3)"
                    ),
                );
                for f in fields {
                    self.expr(&f.value, None);
                }
                self.mk(e, Ty::Error, hir::ExprKind::Error)
            }
            None => {
                self.cx.error_help(
                    codes::NO_CONTEXT_FOR_LITERAL,
                    e.span,
                    "cannot infer the type of `.{…}`",
                    "no expected type here",
                    "name the type, `Vec2{ x: 1, y: 2 }`, or annotate the binding, `let v: \
                     Vec2 = .{ x: 1, y: 2 }` (spec §7.3)",
                );
                for f in fields {
                    self.expr(&f.value, None);
                }
                self.mk(e, Ty::Error, hir::ExprKind::Error)
            }
        }
    }

    /// `.{ .A, .B }` where a `#[flags]` enum is wanted: every member's bits together, `.{}`
    /// none of them (D-0175). Written as the members cast to the backing type, combined with
    /// `|` and cast back, which is all C needs: the enum is its backing integer there.
    fn flags_literal(&mut self, flags: &Ty, fields: &[FieldInit], e: &Expr) -> Checked {
        let backing = match flags.named().and_then(|s| self.cx.table.get(s)) {
            Some(ItemSig::Enum { backing, .. }) => Ty::Int(*backing),
            _ => Ty::Int(IntTy::I32),
        };
        let mut bits: Option<hir::ExprId> = None;
        for f in fields {
            if let Some(name) = &f.name {
                self.cx.error_help(
                    codes::TYPE_MISMATCH,
                    name.span,
                    format!("`{}:` names a field, and a set of flags has none", name.name),
                    "not a field",
                    "a set of flags lists its members, `.{ .A, .B }` (spec §7.4)",
                );
            }
            let member = self.expr(&f.value, Some(flags));
            self.expect(flags, &member.ty, f.value.span);
            let cast = hir::ExprKind::Cast { operand: member.id, explicit: false };
            let member = self.hir.expr(f.value.span, backing.clone(), cast).id;
            bits = Some(match bits {
                None => member,
                Some(lhs) => {
                    let or = hir::ExprKind::Binary { op: BinaryOp::BitOr, lhs, rhs: member };
                    self.hir.expr(f.span, backing.clone(), or).id
                }
            });
        }
        let bits = bits.unwrap_or_else(|| self.hir.expr(e.span, backing, hir::ExprKind::Int(0)).id);
        self.mk(e, flags.clone(), hir::ExprKind::Cast { operand: bits, explicit: false })
    }
}

/// The slice type that `want` is, or is an optional of, where its element is known.
fn slice_wanted(want: &Ty) -> Option<&Ty> {
    let slice = if let Ty::Optional(inner) = want { &**inner } else { want };
    match slice {
        Ty::Slice { elem, .. } | Ty::ConstSlice(elem) if !elem.is_wildcard() => Some(slice),
        _ => None,
    }
}
