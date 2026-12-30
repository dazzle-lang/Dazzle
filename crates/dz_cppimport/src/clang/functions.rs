//! Functions, operators and their parameters.

use super::*;

impl Walker {
    pub(super) unsafe fn function(&mut self, c: CXCursor, loc: Loc) {
        let name = string(clang_getCursorSpelling(c));
        if is_operator(&name) {
            return self.free_operator(c, name, loc);
        }
        // A second declaration of a name is a redeclaration when clang gives it the same
        // USR, and an overload when it does not; every overload is imported, and the call
        // chooses among them (spec §15.3).
        let usr = string(clang_getCursorUSR(c));
        if !self.fn_usrs.insert(usr) {
            return; // a redeclaration
        }
        let qualified = self.qualified(&name);
        if !self.fn_names.contains(&qualified) && !self.claim(&name) {
            return;
        }
        self.fn_names.insert(qualified);
        if let Some(kind) = self.function_kind(c, &name, loc) {
            self.push_at(c, name, loc, kind);
        }
    }

    /// A function's parameters and result, or `None`, its reason recorded, when the import
    /// cannot take it: what a declaration and a function template's instance share.
    pub(super) unsafe fn function_kind(
        &mut self,
        c: CXCursor,
        name: &str,
        loc: Loc,
    ) -> Option<DeclKind> {
        let name = name.to_owned();
        // A variadic function is imported only when it is `printf`'s kind, its last fixed
        // parameter the format: Dazzle then passes one text argument there and the call
        // writes `"%s"` in its place, so no text is read as specifiers and nothing unchecked
        // crosses (spec §15.2, T-0008, D-0111). Any other is left out.
        let printf = clang_isFunctionTypeVariadic(clang_getCursorType(c)) != 0;
        if printf && !printf_format(c) {
            self.skip(
                name,
                loc,
                "a variadic function that is not printf-style; spec §15.2 imports those and \
                 fixed-arity ones",
            );
            return None;
        }
        let params = self.parameters(c, &name, loc)?;
        if printf && !params.last().is_some_and(|p| p.ty == CType::CStr) {
            self.skip(name, loc, "a printf-style function whose format is not a `const char*`");
            return None;
        }
        let result = clang_getCursorResultType(c);
        let ret = self.map_type(result);
        if let Some(reason) = refused(&ret, Place::Result) {
            let help = (matches!(ret, CType::Std(_)) || ret.is_view()).then(|| self.shim_help(c));
            self.skip_with(name, loc, reason, help);
            return None;
        }
        let ret_cast = self.mismatched_spelling(result).is_some();
        // A function with C++ linkage has a mangled name, which only C++ can call: `_Z` by
        // the Itanium ABI (`__Z` where symbols take an underscore), `?` by Microsoft's.
        let mangled = string(clang_Cursor_getMangling(c));
        self.cpp |=
            mangled.starts_with("_Z") || mangled.starts_with("__Z") || mangled.starts_with('?');
        Some(DeclKind::Fn { params, ret, ret_cast, printf })
    }

    /// `Vec2 operator+(const Vec2& a, const Vec2& b)` outside the class: an operator of the
    /// class its first operand is, that operand its receiver, once the walk has met the
    /// class (spec §11.2, T-0358).
    unsafe fn free_operator(&mut self, c: CXCursor, name: String, loc: Loc) {
        let operands = clang_Cursor_getNumArguments(c).max(0) as usize;
        let kind = match pending_operator(operator_symbol(&name), operands) {
            Ok(kind) => kind,
            Err(reason) => return self.skip(name, loc, reason),
        };
        let first = clang_getCursorType(clang_Cursor_getArgument(c, 0));
        let (class_ty, mutable) = match first.kind {
            CXType_LValueReference => {
                let r = clang_getPointeeType(first);
                (r, clang_isConstQualifiedType(r) == 0)
            }
            CXType_RValueReference => (clang_getPointeeType(first), false),
            _ => (first, false),
        };
        let decl = clang_getTypeDeclaration(clang_getCanonicalType(class_ty));
        let class_cpp = match clang_getCursorKind(decl) {
            CXCursor_StructDecl | CXCursor_ClassDecl | CXCursor_UnionDecl => self.cpp_path(decl),
            _ => None,
        };
        let Some(class_cpp) = class_cpp else {
            return self.skip(name, loc, "an operator whose first operand is not a class");
        };
        let Some(mut params) = self.parameters(c, &name, loc) else { return };
        params.remove(0);
        let result = clang_getCursorResultType(c);
        let ret = self.map_type(result);
        if let Some(reason) = refused(&ret, Place::Result) {
            return self.skip(name, loc, reason);
        }
        let same =
            operands == 2 && names_class(clang_getCursorType(clang_Cursor_getArgument(c, 1)), decl);
        let method = Method {
            name: name.clone(),
            loc,
            params,
            ret_cast: self.mismatched_spelling(result).is_some(),
            ret,
            receiver: Some(if mutable { Receiver::MutRef } else { Receiver::Ref }),
            docs: doc_comment(c),
            is_ctor: false,
            op: None,
            cpp_name: None,
        };
        let scope = self.ns.clone();
        let class = OpClass::Cpp(class_cpp);
        self.operators.push(PendingOp { class, kind, method, same, full: name, scope });
    }

    /// Each operator the walk met, onto its class: as the trait it stands for, `Ord`
    /// from `<` and `==` together, and `!=`, `<=`, `>`, `>=` as nothing at all, since
    /// Dazzle makes them from `Eq` and `Ord` (spec §11.2). What does not fit its trait's
    /// shape is left out, saying why.
    pub(super) fn finish_operators(&mut self) {
        let pending = std::mem::take(&mut self.operators);
        let find = |decls: &[Decl], class: &OpClass| {
            decls.iter().position(|d| {
                matches!(d.kind, DeclKind::Struct { .. })
                    && match class {
                        OpClass::Named(scope, name) => d.scope == *scope && d.name == *name,
                        OpClass::Cpp(cpp) => d.cpp == *cpp,
                    }
            })
        };
        let mut later = Vec::new();
        for p in pending {
            let Some(at) = find(&self.decls, &p.class) else {
                self.skipped.push(Skipped {
                    name: p.full,
                    scope: p.scope,
                    loc: p.method.loc,
                    reason: "an operator of a class the import does not have".into(),
                    help: None,
                });
                continue;
            };
            match p.kind {
                Pending::Op(op) => match shape_operator(op, p.method.clone(), p.same) {
                    Ok(m) => self.attach(at, m),
                    Err(reason) => self.skipped.push(Skipped {
                        name: p.full,
                        scope: p.scope,
                        loc: p.method.loc,
                        reason,
                        help: None,
                    }),
                },
                _ => later.push((at, p)),
            }
        }
        let has = |decls: &[Decl], at: usize, op: Operator| match &decls[at].kind {
            DeclKind::Struct { methods, .. } => methods.iter().any(|m| m.op == Some(op)),
            _ => false,
        };
        // `<` first, so `Ord` is there when `<=` asks for it.
        later.sort_by_key(|(_, p)| matches!(p.kind, Pending::Derived(_)));
        for (at, p) in later {
            let reason = match &p.kind {
                Pending::Lt if !p.same => Some(
                    "an `operator<` with another type; `Ord` compares a type with itself \
                          (spec §11.2)"
                        .to_owned(),
                ),
                Pending::Lt if !has(&self.decls, at, Operator::Eq) => Some(
                    "an `operator<` with no `operator==`; Dazzle's `Ord` is made from the two \
                     (spec §11.2)"
                        .to_owned(),
                ),
                Pending::Lt if has(&self.decls, at, Operator::Cmp) => None,
                Pending::Lt => {
                    let mut m = p.method.clone();
                    m.ret = CType::Int(CInt { bits: 8, signed: true, varies: false });
                    m.ret_cast = false;
                    m.receiver = Some(Receiver::Ref);
                    m.op = Some(Operator::Cmp);
                    self.attach(at, m);
                    None
                }
                Pending::Derived(symbol) => {
                    let (base, op) = match symbol.as_str() {
                        "!=" => ("==", Operator::Eq),
                        _ => ("<` and `==", Operator::Cmp),
                    };
                    (!has(&self.decls, at, op)).then(|| {
                        format!(
                            "Dazzle makes `{symbol}` from `{base}`, which the class does not \
                             have (spec §11.2)"
                        )
                    })
                }
                Pending::Op(_) => None,
            };
            if let Some(reason) = reason {
                let loc = p.method.loc;
                self.skipped.push(Skipped {
                    name: p.full,
                    scope: p.scope,
                    loc,
                    reason,
                    help: None,
                });
            }
        }
    }

    /// `m` onto the class at `at` in [`Walker::decls`].
    fn attach(&mut self, at: usize, m: Method) {
        if let DeclKind::Struct { methods, .. } = &mut self.decls[at].kind {
            methods.push(m);
            // Only C++ has an operator, so the header is C++'s.
            self.cpp = true;
        }
    }

    /// One function's parameters, or `None` when any of them is a type Dazzle cannot name —
    /// which takes the whole function out of the import, with the reason recorded.
    pub(super) unsafe fn parameters(
        &mut self,
        c: CXCursor,
        what: &str,
        loc: Loc,
    ) -> Option<Vec<Param>> {
        let mut params = Vec::new();
        let count = clang_Cursor_getNumArguments(c).max(0) as usize;
        let nonnull = nonnull_params(c, count);
        for i in 0..count as c_uint {
            let p = clang_Cursor_getArgument(c, i);
            let mut pname = string(clang_getCursorSpelling(p));
            if pname.is_empty() {
                pname = format!("arg{i}");
            }
            let param_ty = clang_getCursorType(p);
            let array = self.array_parameter(param_ty);
            let whole = clang_getCanonicalType(param_ty);
            let (ty, c_cast) = match array {
                Some(found) => found,
                // `char *argv[]` is a pointer to its first, as C has it. What that is spelled as is
                // in the canonical signature; the element is read as it is written (T-1586).
                None if whole.kind == CXType_IncompleteArray => {
                    let written = match param_ty.kind {
                        CXType_IncompleteArray => param_ty,
                        _ => whole,
                    };
                    let of = clang_getCanonicalType(clang_getCursorType(c));
                    let cast = self.mismatched_spelling(clang_getArgType(of, i));
                    (self.pointer(clang_getArrayElementType(written), param_ty), cast)
                }
                None => {
                    let cast = self.mismatched_spelling(param_ty);
                    (self.map_type(param_ty), cast.or_else(|| self.mismatched_reference(param_ty)))
                }
            };
            if let Some(reason) = refused(&ty, Place::Param(&pname)) {
                let help = matches!(ty, CType::Std(_)).then(|| self.shim_help(c));
                self.skip_with(what.to_owned(), loc, reason, help);
                return None;
            }
            // A default argument is an expression below the parameter; its type is not
            // (spec §15.2). Nor is an array's length, `float rgb[3]`, which is an expression
            // below it too, one for each dimension written.
            let exprs = children(p)
                .into_iter()
                .filter(|e| clang_isExpression(clang_getCursorKind(*e)) != 0)
                .count();
            let has_default = exprs > lengths_written(param_ty);
            let nonnull = matches!(ty, CType::Ptr { .. } | CType::CStr)
                && (nonnull[i as usize] || nonnull_param(p));
            params.push(Param { name: pname, ty, c_cast, has_default, nonnull });
        }
        Some(params)
    }

    /// `float col[3]` as a parameter: C++ passes a pointer to the first element, which the
    /// header says is the first of three. Dazzle takes the whole array by reference,
    /// `&mut [3]f32` (`&[3]f32` for `const float[3]`), so the length is checked where the
    /// argument is made, and the call casts it to the element pointer C++ expects
    /// (spec §15.2). `float v[]` says no length and stays a pointer.
    pub(super) unsafe fn array_parameter(&self, t: CXType) -> Option<(CType, Option<String>)> {
        let t = match t.kind {
            CXType_ConstantArray => t,
            _ => {
                let c = clang_getCanonicalType(t);
                if c.kind != CXType_ConstantArray {
                    return None;
                }
                c
            }
        };
        let elem = clang_getArrayElementType(t);
        let mutable = !read_only(t);
        let ty = match self.map_type(t) {
            CType::Unsupported(w) => CType::Unsupported(w),
            array => CType::Ref { mutable, referent: Box::new(array) },
        };
        Some((ty, Some(pointer_to(elem))))
    }

    /// `signature` is the function type a pointer points at; `whole` is the pointer, whose
    /// spelling names the type if any part of it cannot be mapped.
    pub(super) unsafe fn function_pointer(&self, signature: CXType, whole: CXType) -> CType {
        if clang_isFunctionTypeVariadic(signature) != 0 {
            return CType::Unsupported(spelling(whole));
        }
        // A callback's parameters are values a C function pointer passes, which a view or
        // a standard library type is not (D-0147).
        let crosses = |ty: &CType| !ty.is_blocked() && !ty.is_view();
        let mut params = Vec::new();
        let canonical = clang_getCanonicalType(signature);
        for i in 0..clang_getNumArgTypes(signature).max(0) as c_uint {
            // A parameter is read as written, a `size_t` or a `va_list` by its name (T-0709),
            // but one written as an array, `char *argv[]`, is the pointer C makes of it,
            // which only the canonical signature has. A `va_list` is an array on x86-64
            // Linux, `__va_list_tag[1]`, so it is known by its name first.
            let written = clang_getArgType(signature, i);
            let as_written = self.map_type(written);
            let va_list = matches!(&as_written, CType::Unsupported(r) if r == "va_list");
            let mapped = match clang_getCanonicalType(written).kind {
                CXType_ConstantArray | CXType_IncompleteArray | CXType_VariableArray
                    if !va_list =>
                {
                    self.map_type(clang_getArgType(canonical, i))
                }
                _ => as_written,
            };
            match mapped {
                ty if crosses(&ty) => params.push(ty),
                _ => return CType::Unsupported(spelling(whole)),
            }
        }
        match self.map_type(clang_getResultType(signature)) {
            ret if crosses(&ret) => CType::Fn { params, ret: Box::new(ret) },
            _ => CType::Unsupported(spelling(whole)),
        }
    }
}
