//! Constants, variables, enums, typedefs and macros.

use super::*;

impl Walker {
    /// The types a C struct declares inside it, `struct Out { struct In { int k; } in_; }`:
    /// each is at the file's scope in C, whatever it is written in, so it is imported under
    /// its own name, `In`, and an `enum`'s enumerators under theirs (T-0956, T-0965, spec
    /// §15.2).
    pub(super) unsafe fn file_scope_types(&mut self, c: CXCursor) {
        for n in children(c) {
            let kind = clang_getCursorKind(n);
            if clang_isCursorDefinition(n) == 0 {
                continue;
            }
            let record = matches!(kind, CXCursor_StructDecl | CXCursor_UnionDecl);
            if record && is_anonymous(n) {
                self.file_scope_types(n);
                continue;
            }
            if !record && kind != CXCursor_EnumDecl {
                continue;
            }
            self.c_nested |= !is_anonymous(n);
            let Some(loc) = self.place(n) else { continue };
            if record {
                self.record(n, loc);
            } else {
                self.enumeration(n, loc);
            }
        }
    }

    /// A class's public `static constexpr` and `static const` data members of a number,
    /// `bool` or enum type, with the value libclang folds them to. A static member that is
    /// not constant is a global variable, and is left out with the reason (spec §15.2).
    pub(super) unsafe fn collect_consts(&mut self, c: CXCursor, owner: &str) -> Vec<StaticConst> {
        let mut out = Vec::new();
        for v in children(c) {
            if clang_getCursorKind(v) != CXCursor_VarDecl
                || clang_getCXXAccessSpecifier(v) != CX_CXXPublic
            {
                continue;
            }
            let Some(vloc) = self.place(v) else { continue };
            let name = string(clang_getCursorSpelling(v));
            let full = format!("{owner}::{name}");
            let t = clang_getCursorType(v);
            if !read_only(t) {
                self.skip(
                    full,
                    vloc,
                    "a static data member that is not constant; a class's variables are not \
                     imported, a namespace's are (spec §15.2)",
                );
                continue;
            }
            let Some((ty, value)) = self.constant(v) else {
                self.skip(
                    full,
                    vloc,
                    "a static constant whose value is not a number, `bool` or enumerator \
                     the import can read",
                );
                continue;
            };
            out.push(StaticConst { name, loc: vloc, ty, value, docs: doc_comment(v) });
        }
        out
    }

    /// A `const` variable's type and value, when its type is a number, `bool` or enum and
    /// libclang can evaluate it: what a class's `static constexpr` member and a namespace's
    /// `constexpr` both become (spec §15.2).
    pub(super) unsafe fn constant(&mut self, v: CXCursor) -> Option<(CType, ConstValue)> {
        let t = clang_getCursorType(v);
        let canonical = clang_getCanonicalType(t).kind;
        let scalar = matches!(canonical, CXType_Bool | CXType_Enum)
            || (CXType_Char_U..=CXType_LongDouble).contains(&canonical);
        if !scalar {
            return None;
        }
        let ty = self.map_type(t);
        if ty.is_blocked() {
            return None;
        }
        Some((ty, evaluate(v)?))
    }

    /// A variable at a namespace's or the file's scope (T-0359, T-0364). A constant whose
    /// value the import can read is a Dazzle `const` of its declared type, `pr::LIMIT`; any
    /// other constant is left out with its reason, since a `static` may be written. A global
    /// variable is a Dazzle `static` of its type, `pr::counter`, when its type crosses. One a
    /// header keeps to itself, `static int n;`, is its own business and is passed over.
    pub(super) unsafe fn variable(&mut self, c: CXCursor, loc: Loc) {
        let name = string(clang_getCursorSpelling(c));
        let t = clang_getCursorType(c);
        let constant = read_only(t);
        if constant {
            if let Some((ty, value)) = self.constant(c) {
                // `extern const int N;` and then `const int N = 4;`: one constant.
                if self.claim(&name) {
                    let kind = DeclKind::Const { value, from_macro: false, ty: Some(ty) };
                    self.push_at(c, name, loc, kind);
                }
                return;
            }
        }
        // A C++ constant at a namespace's scope is internal too, and is still the header's
        // offer: only a variable is passed over for it.
        if (!constant && clang_getCursorLinkage(c) != CXLinkage_External)
            || self.skipped.iter().any(|s| s.name == name && s.scope == self.ns)
        {
            return;
        }
        if constant {
            let reason =
                "a constant whose value is not a number, `bool` or enumerator the import can read";
            return self.skip(name, loc, reason);
        }
        let ty = self.map_type(t);
        let refusal = match &ty {
            // A static is a place of its own; a reference is another's.
            CType::Ref { .. } => Some(format!("its type is `{}`, a reference", spelling(t))),
            _ => refused(&ty, Place::Field),
        };
        if let Some(reason) = refusal {
            let help = (matches!(ty, CType::Std(_)) || ty.is_view()).then(|| {
                "reach it through functions of your own that read and write it, in a C++ file \
                 the recipe's `sources` build, declared in a header the recipe imports (spec \
                 §15.6)"
                    .to_owned()
            });
            return self.skip_with(name, loc, reason, help);
        }
        // `extern int counter;` and then `int counter = 0;`: one variable.
        if self.claim(&name) {
            self.push_at(c, name, loc, DeclKind::Static { ty });
        }
    }

    pub(super) unsafe fn enumeration(&mut self, c: CXCursor, loc: Loc) {
        if clang_isCursorDefinition(c) == 0 {
            return;
        }
        // `enum { MAX = 4 };` names no type, and is there for its enumerators (T-0956).
        let name = self.decl_name(c);
        if name.as_ref().is_some_and(|name| !self.claim_type(name)) {
            return;
        }
        let backing = match self.map_type(clang_getEnumDeclIntegerType(c)) {
            CType::Int(i) => i,
            _ => CInt { bits: 32, signed: true, varies: false },
        };
        let scoped = clang_EnumDecl_isScoped(c) != 0;
        let mut variants = Vec::new();
        for v in children(c) {
            if clang_getCursorKind(v) != CXCursor_EnumConstantDecl {
                continue;
            }
            let Some(vloc) = self.place(v) else { continue };
            let value = if backing.signed {
                i128::from(clang_getEnumConstantDeclValue(v))
            } else {
                i128::from(clang_getEnumConstantDeclUnsignedValue(v))
            };
            variants.push(Enumerator {
                name: string(clang_getCursorSpelling(v)),
                value,
                loc: vloc,
            });
        }
        // C code uses an unscoped enum's enumerators as plain integers — raylib's
        // `IsKeyDown(int key)` takes a `KEY_A` — so each is also a constant of its own
        // (spec §15.2). An `enum class` keeps them behind its name.
        if !scoped {
            for v in &variants {
                if self.claim(&v.name) {
                    let value = ConstValue::Int(v.value);
                    let kind = DeclKind::Const { value, from_macro: false, ty: None };
                    self.push(v.name.clone(), v.loc, kind);
                }
            }
        }
        if let Some(name) = name {
            let loc = Loc { end: loc.start + name.len() as u32, ..loc };
            self.push_at(c, name, loc, DeclKind::Enum { scoped, backing, variants });
        }
    }

    /// A typedef naming a struct or enum under a second name becomes an alias, and one naming a
    /// function pointer or a number a name for that type. One naming anything else needs no
    /// symbol: every use of it is mapped through to the type itself. Its name is kept with why
    /// it is not one a program can write (T-1186).
    pub(super) unsafe fn typedef(&mut self, c: CXCursor, loc: Loc) {
        let name = string(clang_getCursorSpelling(c));
        let under = clang_getCanonicalType(clang_getTypedefDeclUnderlyingType(c));
        // `typedef void (*GLADloadfunc)(const char*)`: the `fn` type it names (T-0094), its
        // parameters as written, so one taking a `va_list` is left out (T-0709).
        if under.kind == CXType_Pointer {
            match self.map_type(clang_getTypedefDeclUnderlyingType(c)) {
                ty @ CType::Fn { .. } => {
                    if self.claim_type(&name) {
                        self.push_at(c, name, loc, DeclKind::TypeName { ty });
                    }
                }
                ty => self.nameless(name, loc, c, &ty),
            }
            return;
        }
        // `typedef long GLsizeiptr;`: the number it is on this target, as a parameter of it is
        // read, so a `size_t` behind it is still one (D-0239).
        let own = self.map_type(clang_getCursorType(c));
        if matches!(own, CType::Bool | CType::Int(_) | CType::Size { .. } | CType::Float { .. }) {
            if self.claim_type(&name) {
                self.push_at(c, name, loc, DeclKind::TypeName { ty: own });
            }
            return;
        }
        let decl = clang_getTypeDeclaration(under);
        if !matches!(
            clang_getCursorKind(decl),
            CXCursor_StructDecl | CXCursor_EnumDecl | CXCursor_ClassDecl | CXCursor_UnionDecl
        ) {
            self.nameless(name, loc, c, &own);
            return;
        }
        let Some(target) = self.cpp_path(decl) else { return };
        if target == self.qualified(&name) || !self.claim_type(&name) {
            return;
        }
        self.push_at(c, name, loc, DeclKind::Alias { target });
    }

    /// A typedef, `name`, of what a name is not imported for: a type Dazzle has none of, or one
    /// with a spelling of its own, a pointer or an array.
    unsafe fn nameless(&mut self, name: String, loc: Loc, c: CXCursor, ty: &CType) {
        let written = spelling(clang_getTypedefDeclUnderlyingType(c));
        let (why, help) = match ty {
            CType::Unsupported(_) => ("which Dazzle has no type for", None),
            CType::Std(_) => ("which Dazzle does not import (D-0147)", None),
            _ => (
                "and only a struct, a union, an enum, a number and a function pointer have a name \
                 of the header's here",
                Some("write the type itself: a pointer is `^mut T` or `^T`, an array `[n]T` (spec §15.2)"),
            ),
        };
        let reason = format!("{TYPEDEF}`{written}`, {why}");
        self.skip_with(name, loc, reason, help.map(str::to_owned));
    }

    pub(super) unsafe fn macro_def(&mut self, tu: CXTranslationUnit, c: CXCursor, loc: Loc) {
        let name = string(clang_getCursorSpelling(c));
        if clang_Cursor_isMacroFunctionLike(c) != 0 {
            let help = "write what it does as a function of your own, or call a C function that \
                        uses it, in a file the recipe's `sources` build (spec §15.6)";
            return self.skip_with(name, loc, MACRO_CALL.to_owned(), Some(help.to_owned()));
        }
        let tokens = tokens(tu, clang_getCursorExtent(c));
        // The first token is the macro's own name; an empty body is an include guard.
        let body: Vec<&str> = tokens.iter().skip(1).map(String::as_str).collect();
        if body.is_empty() {
            return;
        }
        match number(&body) {
            Some(value) if self.claim(&name) => {
                self.push_at(c, name, loc, DeclKind::Const { value, from_macro: true, ty: None })
            }
            Some(_) => {}
            // Not a number: a second parse decides whether it is anything else Dazzle can
            // name, and records the skip if it is not.
            None => {
                let body = body.into_iter().map(str::to_owned).collect();
                self.macro_candidates.push((name, loc, body));
            }
        }
    }

    /// The C spelling of a pointer whose pointee Dazzle spells as a different C++ type:
    /// `char *` against `int8_t *`, `long *` against `int32_t *`. Only these need a cast at
    /// the boundary; `int *`, `float *` and a struct's are already the same type (§15.2). A
    /// pointer to one is mismatched too, `char **` against `int8_t **`: raygui's
    /// `GuiListViewEx` takes its entries so, and GCC refuses the call.
    pub(super) unsafe fn mismatched_spelling(&self, t: CXType) -> Option<String> {
        // Through a typedef, `LoadFileTextCallback`, whose name is then what the cast spells.
        let canonical = clang_getCanonicalType(t);
        if canonical.kind != CXType_Pointer {
            return None;
        }
        let pointee = clang_getPointeeType(canonical);
        if clang_getCanonicalType(pointee).kind == CXType_Pointer
            && self.mismatched_spelling(clang_getCanonicalType(pointee)).is_some()
        {
            return Some(spelling(t));
        }
        // A function pointer whose result or parameters are such a pointer: a Dazzle function
        // given for it has the signature in Dazzle's types, which C counts another function
        // type, as raylib's `char *(*)(const char *)` is to `int8_t *(*)(const char *)` (T-0702).
        let signature = clang_getCanonicalType(pointee);
        if signature.kind == CXType_FunctionProto {
            let params = clang_getNumArgTypes(signature).max(0) as c_uint;
            if self.mismatched_spelling(clang_getResultType(signature)).is_some()
                || (0..params)
                    .any(|i| self.mismatched_spelling(clang_getArgType(signature, i)).is_some())
            {
                return Some(spelling(t));
            }
        }
        // `float (*m)[4]`: Dazzle's array is a struct in C, whose pointer is another (T-0955).
        if signature.kind == CXType_ConstantArray {
            return Some(spelling(t));
        }
        // `const char *` is `cstr`, which is that type already.
        if clang_isConstQualifiedType(pointee) != 0
            && matches!(clang_getCanonicalType(pointee).kind, CXType_Char_S | CXType_Char_U)
        {
            return None;
        }
        mismatched(pointee).then(|| spelling(t))
    }

    /// A reference whose referent is another C++ type than the one Dazzle has for it, spelled
    /// as the header spells it: `long &`, or `int (&)[4]`, since an array is a struct in C
    /// (T-0981).
    pub(super) unsafe fn mismatched_reference(&self, t: CXType) -> Option<String> {
        let canonical = clang_getCanonicalType(t);
        if canonical.kind != CXType_LValueReference {
            return None;
        }
        let referent = clang_getCanonicalType(clang_getPointeeType(canonical));
        (referent.kind == CXType_ConstantArray
            || mismatched(referent)
            || self.mismatched_spelling(referent).is_some())
        .then(|| spelling(t))
    }
}
