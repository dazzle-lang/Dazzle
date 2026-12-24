//! A C or C++ type, and Dazzle's for it (spec §15.2).

use super::*;

impl Walker {
    /// A type of C++'s standard library as D-0147 lets it cross: `std::string_view` as
    /// [`CType::StrView`], a `std::span` of a type that crosses as [`CType::Span`], and any
    /// other as [`CType::Std`], named as the header wrote it. `None` for any other type.
    pub(super) unsafe fn standard(&self, t: CXType) -> Option<CType> {
        let canonical = clang_getCanonicalType(t);
        if canonical.kind != CXType_Record {
            return None;
        }
        let decl = clang_getTypeDeclaration(canonical);
        if !in_std(decl) {
            return None;
        }
        let arg = |i: c_uint| clang_Type_getTemplateArgumentAsType(canonical, i);
        match string(clang_getCursorSpelling(decl)).as_str() {
            "basic_string_view"
                if matches!(clang_getCanonicalType(arg(0)).kind, CXType_Char_S | CXType_Char_U) =>
            {
                return Some(CType::StrView);
            }
            "span" => {
                let elem_t = arg(0);
                let elem = self.map_type(elem_t);
                // What a slice holds: a number, a `bool`, or a struct or enum the import has.
                if matches!(
                    elem,
                    CType::Bool
                        | CType::Int(_)
                        | CType::Size { .. }
                        | CType::Float { .. }
                        | CType::Named(_)
                ) {
                    let mutable = clang_isConstQualifiedType(elem_t) == 0;
                    return Some(CType::Span { mutable, elem: Box::new(elem) });
                }
            }
            _ => {}
        }
        Some(CType::Std(written(t)))
    }

    /// `t`, a standard library template's instance, as the handle D-0150 names it: the
    /// template's path and the arguments the header wrote, `std::vector<int>` as
    /// `::std::vector` of `int`. libclang gives the written arguments of the type as the
    /// header spells it, typedefs included, and the canonical type's would add the
    /// defaults, `std::allocator<int>`. `None` where an argument is not a type or is one
    /// Dazzle cannot name, or the template is a class's member.
    unsafe fn std_instance(&self, t: CXType) -> Option<CType> {
        let canonical = clang_getCanonicalType(t);
        if canonical.kind != CXType_Record {
            return None;
        }
        let decl = clang_getTypeDeclaration(canonical);
        if !in_std(decl) {
            return None;
        }
        let template = std_template_path(clang_getSpecializedCursorTemplate(decl))?;
        let n = clang_Type_getNumTemplateArguments(t);
        if n <= 0 {
            return None;
        }
        let mut args = Vec::new();
        for i in 0..n as c_uint {
            let a = clang_Type_getTemplateArgumentAsType(t, i);
            if a.kind == CXType_Invalid {
                return None;
            }
            args.push(self.std_arg(a)?);
        }
        // `const std::vector<int>` behind a pointer is the same instance: the pointer says
        // whether it is read only.
        let mut cpp = spelling(canonical);
        while let Some(rest) = cpp.strip_prefix("const ").or_else(|| cpp.strip_prefix("volatile "))
        {
            cpp = rest.to_owned();
        }
        Some(CType::Instance { template, args, cpp })
    }

    /// A standard library instance's argument as Dazzle writes it: a number, `bool`, an
    /// enum or a class the import has, a pointer, or another standard library type, which
    /// is named as a handle is (D-0150).
    unsafe fn std_arg(&self, a: CXType) -> Option<CType> {
        let canonical = clang_getCanonicalType(a);
        if canonical.kind == CXType_Record && in_std(clang_getTypeDeclaration(canonical)) {
            let x = written(a);
            if plain_std_name(&x) {
                return Some(CType::Named(format!("::{x}")));
            }
            return self.std_instance(a);
        }
        match self.map_type(a) {
            CType::Ptr { pointee, .. } if matches!(*pointee, CType::Fn { .. }) => None,
            t @ (CType::Bool
            | CType::Int(_)
            | CType::Size { .. }
            | CType::Float { .. }
            | CType::CStr
            | CType::Named(_)
            | CType::Ptr { .. }) => Some(t),
            _ => None,
        }
    }

    pub(super) unsafe fn map_type(&self, t: CXType) -> CType {
        // Inside a template being instantiated, a parameter is whatever it was bound to:
        // `T` reached through `Pair<int>` is `int` (spec §15.4). Pointers and arrays get
        // here by recursion, so binding the leaf is enough for `T`, `T*` and `T[4]` alike.
        if !self.template_args.is_empty() {
            if let Some(arg) = self.template_args.get(&spelling(t)) {
                return self.map_type(*arg);
            }
        }
        // C++'s standard library (D-0147), taken before a typedef is seen through, so a
        // reason names the `std::string` the header wrote and not what it stands for.
        if let Some(std) = self.standard(t) {
            return std;
        }
        // A template's instance, `Pair<int>`, by the spelling `instantiate` gives the one
        // `[cpp.instantiate]` names: both canonical, so default arguments are written out
        // in each. Without that entry, `drop_dangling` takes what uses it away.
        if matches!(t.kind, CXType_Record | CXType_Unexposed) {
            let canonical = clang_getCanonicalType(t);
            if canonical.kind == CXType_Record && clang_Type_getNumTemplateArguments(canonical) > 0
            {
                return CType::Named(format!("::{}", spelling(canonical).trim_start_matches("::")));
            }
        }
        match t.kind {
            CXType_Elaborated => return self.map_type(clang_Type_getNamedType(t)),
            // Two sugars libclang does not expose. A typedef reached through a
            // using-declaration, as MSVC's `<cstddef>` gives `std::size_t` (`using
            // ::size_t;`), is a `UsingType`: its spelling still names it, where the canonical
            // type would make `size_t` a `u64` on Windows alone. A function template's
            // instance has its parameters as the template wrote them, `T` substituted by
            // `int`: the type they stand for is the canonical one (T-0361).
            CXType_Unexposed => {
                let spelled = spelling(t);
                let name = spelled.rsplit("::").next().unwrap_or_default();
                if let Some(size) = size_type(name.rsplit(' ').next().unwrap_or_default()) {
                    return size;
                }
                if clang_getCanonicalType(t).kind != CXType_Unexposed {
                    return self.map_type(clang_getCanonicalType(t));
                }
            }
            CXType_Typedef => {
                let name = string(clang_getCursorSpelling(clang_getTypeDeclaration(t)));
                // A `va_list` form is left out (D-0111): Dazzle cannot make one. Taken by its
                // name, since what it stands for differs: GCC's `__va_list_tag[1]` on x86-64
                // Linux, a `char *` on Apple's arm64 and with MSVC, which would import it as
                // a pointer any program could pass (T-0708).
                if matches!(
                    name.as_str(),
                    "va_list" | "__builtin_va_list" | "__gnuc_va_list" | "__darwin_va_list"
                ) {
                    return CType::Unsupported("va_list".to_owned());
                }
                // A callback type is mapped as it is written, so its parameters keep their
                // typedefs' names, a `va_list` among them, which its canonical type has lost
                // (T-0709).
                let canonical = clang_getCanonicalType(t);
                if canonical.kind == CXType_Pointer
                    && matches!(
                        clang_getCanonicalType(clang_getPointeeType(canonical)).kind,
                        CXType_FunctionProto | CXType_FunctionNoProto
                    )
                {
                    let written = clang_getTypedefDeclUnderlyingType(clang_getTypeDeclaration(t));
                    if written.kind != CXType_Invalid {
                        return self.map_type(written);
                    }
                }
                // A typedef of a typedef, `typedef size_t cgltf_size;`: its own name says
                // nothing, the one it names may, `size_t` or `int64_t` (T-0715).
                if size_type(&name).is_none() && !fixed_width(&name) {
                    let named = clang_getTypedefDeclUnderlyingType(clang_getTypeDeclaration(t));
                    let peeled = match named.kind {
                        CXType_Elaborated => clang_Type_getNamedType(named),
                        _ => named,
                    };
                    if peeled.kind == CXType_Typedef {
                        return self.map_type(peeled);
                    }
                }
                let mapped = size_type(&name).unwrap_or_else(|| self.map_type(canonical));
                // `int64_t` is a `long` on Linux, and 64 bits everywhere: its name fixes it.
                return match mapped {
                    CType::Int(int) if fixed_width(&name) => {
                        CType::Int(CInt { varies: false, ..int })
                    }
                    other => other,
                };
            }
            _ => {}
        }
        let varies = matches!(t.kind, CXType_Long | CXType_ULong);
        let int = |signed: bool| {
            CType::Int(CInt { bits: (clang_Type_getSizeOf(t) * 8) as u8, signed, varies })
        };
        match t.kind {
            CXType_Void => CType::Void,
            CXType_Bool => CType::Bool,
            CXType_Char_S | CXType_SChar | CXType_Short | CXType_Int | CXType_Long
            | CXType_LongLong => int(true),
            CXType_Char_U | CXType_UChar | CXType_UShort | CXType_UInt | CXType_ULong
            | CXType_ULongLong => int(false),
            CXType_Float => CType::Float { bits: 32 },
            CXType_Double => CType::Float { bits: 64 },
            CXType_Pointer => {
                let pointee = clang_getPointeeType(t);
                let mutable = !read_only(pointee);
                let canonical = clang_getCanonicalType(pointee);
                match canonical.kind {
                    CXType_Char_S | CXType_Char_U if !mutable => CType::CStr,
                    // `char *` and `long *`: Dazzle's `^mut i8` and `^mut i32` are the right
                    // types, but `int8_t` is `signed char` and `int32_t` is `int`, which are
                    // distinct C++ types that pointers do not convert between. The mapping
                    // stands and the crossing is cast — see `mismatched_spelling` (§15.2).
                    CXType_WChar => CType::Unsupported(spelling(t)),
                    // A callback: the pointer is the type, as it is in C (spec §15.2).
                    // Its parameters are read as written, through any parentheses or typedef
                    // the pointee is spelt with, so a `va_list` is seen as one (T-0709).
                    CXType_FunctionProto | CXType_FunctionNoProto => {
                        self.function_pointer(pointee, t)
                    }
                    _ => match self.map_type(pointee) {
                        // `std::string*`: a handle, which Dazzle holds and passes back and
                        // never looks inside (D-0147, §18.40), through the import's key,
                        // `lib::std::string`. A template's instance has no name Dazzle can
                        // write, so a pointer to one is left out.
                        CType::Std(x) if plain_std_name(&x) => CType::Ptr {
                            mutable,
                            pointee: Box::new(CType::Named(format!("::{x}"))),
                        },
                        // `std::vector<int>*`: a handle too, its type the template's with the
                        // arguments the header wrote, `^lib::std::vector<i32>` (D-0150).
                        CType::Std(_) => match self.std_instance(pointee) {
                            Some(instance) => CType::Ptr { mutable, pointee: Box::new(instance) },
                            None => CType::Unsupported(spelling(t)),
                        },
                        inner if inner.is_blocked() || inner.is_view() => {
                            CType::Unsupported(spelling(t))
                        }
                        inner => CType::Ptr { mutable, pointee: Box::new(inner) },
                    },
                }
            }
            // `const Vector3&` is a `&Vector3` and `Vector3&` a `&mut Vector3` (§15.2).
            // An rvalue reference is not a Dazzle type: `T&&` is C++'s way of spelling a
            // move, and §6.4 spells a move its own way, so it is left out.
            CXType_LValueReference => {
                let referent = clang_getPointeeType(t);
                let mutable = !read_only(referent);
                match self.map_type(referent) {
                    // A standard library type by reference is one by value (D-0147).
                    CType::Std(x) => CType::Std(x),
                    // `const std::string_view&` is the view; one C++ may write to is not.
                    view if view.is_view() && !mutable => view,
                    inner if inner.is_blocked() || inner.is_view() => {
                        CType::Unsupported(spelling(t))
                    }
                    inner => CType::Ref { mutable, referent: Box::new(inner) },
                }
            }
            CXType_RValueReference => match self.map_type(clang_getPointeeType(t)) {
                CType::Std(x) => CType::Std(x),
                _ => CType::Unsupported(spelling(t)),
            },
            // `float m[16]` in a struct. A parameter written as an array is a pointer in C,
            // and `array_parameter` takes it before it gets here (spec §15.2).
            CXType_ConstantArray => {
                let len = clang_getArraySize(t);
                let elem = self.map_type(clang_getArrayElementType(t));
                match (u64::try_from(len), elem) {
                    (Ok(len), elem) if !elem.is_blocked() && !elem.is_view() => {
                        CType::Array { len, elem: Box::new(elem) }
                    }
                    _ => CType::Unsupported(spelling(t)),
                }
            }
            CXType_Record | CXType_Enum => {
                let decl = clang_getTypeDeclaration(t);
                match self.cpp_path(decl) {
                    Some(n) => CType::Named(n),
                    None => CType::Unsupported(spelling(t)),
                }
            }
            _ => CType::Unsupported(spelling(t)),
        }
    }
}
