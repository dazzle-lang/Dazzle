//! The C functions that stand in front of C++ (spec §15.6).

use super::*;

impl Walker {
    /// A C++ class implementing `c`'s virtual functions, its bases' too, each forwarding to
    /// a function pointer that takes the object's `self` first: what a program writes to
    /// give a C++ library its own listener, since a Dazzle struct does not inherit a C++
    /// class (D-0148). `None` for a class with no virtual function but its destructor.
    pub(super) unsafe fn forwarder(&self, c: CXCursor, cpp: &str) -> Option<String> {
        let mut virtuals = Vec::new();
        collect_virtuals(c, &mut virtuals, &mut HashSet::new(), 0);
        if virtuals.is_empty() {
            return None;
        }
        let class = cpp.trim_start_matches("::");
        let short = class.rsplit("::").next().unwrap_or(class);
        let mut out = format!(
            "class Dz{short} final : public {class} {{\npublic:\n    void* state = nullptr;\n"
        );
        for v in &virtuals {
            let params: String = v.params.iter().map(|(t, _)| format!(", {t}")).collect();
            let _ = writeln!(out, "    {} (*{}_fn)(void* state{params}) = nullptr;", v.ret, v.name);
        }
        for v in &virtuals {
            let params: Vec<String> = v.params.iter().map(|(t, n)| format!("{t} {n}")).collect();
            let args: String = v.params.iter().map(|(_, n)| format!(", {n}")).collect();
            let _ = writeln!(
                out,
                "    {} {}({}){} override {{ return {}_fn(state{args}); }}",
                v.ret,
                v.name,
                params.join(", "),
                if v.read_only { " const" } else { "" },
                v.name,
            );
        }
        out.push_str("};");
        Some(out)
    }

    /// The help of a function, method or constructor left out because of a standard library
    /// type: a shim to put in front of it, declared with what crosses (D-0147, spec §15.6).
    /// A string goes in as a `std::string_view` and comes back as a handle with its text
    /// beside it; a vector goes in as a `std::span` and comes back as a handle of the shim's
    /// own with its count and elements; a `std::unique_ptr` comes back as what it owned.
    /// Something to start from: the conversion, and its copy, are the program's to write.
    pub(super) unsafe fn shim_help(&self, c: CXCursor) -> String {
        let kind = clang_getCursorKind(c);
        let name = string(clang_getCursorSpelling(c));
        // The class by its namespaces, since the shim is in a namespace of its own.
        let parent = clang_getCursorSemanticParent(c);
        let class = || {
            let cpp = self.cpp_path(parent).unwrap_or_default();
            cpp.trim_start_matches("::").to_owned()
        };
        let (mut before, mut after) = (Vec::new(), Vec::new());
        let mut params = Vec::new();
        // A member function takes the object it is called on, as a pointer.
        if kind == CXCursor_CXXMethod && clang_CXXMethod_isStatic(c) == 0 {
            let read_only = if clang_CXXMethod_isConst(c) != 0 { "const " } else { "" };
            params.push(format!("{read_only}{}* self", class()));
        }
        for i in 0..clang_Cursor_getNumArguments(c).max(0) as c_uint {
            let p = clang_Cursor_getArgument(c, i);
            let mut pname = string(clang_getCursorSpelling(p));
            if pname.is_empty() {
                pname = format!("arg{i}");
            }
            params.push(format!("{} {pname}", self.shim_param(clang_getCursorType(p))));
        }
        let (ret, shim) = if kind == CXCursor_Constructor {
            let short = string(clang_getCursorSpelling(parent)).to_ascii_lowercase();
            (class(), format!("make_{short}"))
        } else {
            let ret = clang_getCursorResultType(c);
            (self.shim_result(ret, &name, &mut before, &mut after), name)
        };
        let mut out = String::from(
            "put a function of your own in front of it, in a C++ file the recipe's `sources` \
             build, declared in a header the recipe imports (spec §15.6); to start from:\n    \
             namespace shim {",
        );
        let declaration = format!("{ret} {shim}({});", params.join(", "));
        for line in before.iter().chain(std::iter::once(&declaration)).chain(&after) {
            out.push_str("\n    ");
            out.push_str(line);
        }
        out.push_str("\n    }");
        out
    }

    /// A shim's parameter for a C++ one of type `t`: a standard library string as a
    /// `std::string_view`, a vector as a `std::span`, any other standard library type by
    /// pointer, and the rest as it is.
    unsafe fn shim_param(&self, t: CXType) -> String {
        let (inner, read_only) = match t.kind {
            CXType_LValueReference => {
                let r = clang_getPointeeType(t);
                (r, clang_isConstQualifiedType(r) != 0)
            }
            CXType_RValueReference => (clang_getPointeeType(t), true),
            // By value: the callee's own copy, which the caller only reads from.
            _ => (t, true),
        };
        let canonical = clang_getCanonicalType(inner);
        let decl = clang_getTypeDeclaration(canonical);
        if canonical.kind != CXType_Record || !in_std(decl) {
            return shim_spelling(t);
        }
        let arg = written_arg(canonical, 0);
        match string(clang_getCursorSpelling(decl)).as_str() {
            "basic_string" | "basic_string_view" => "std::string_view".to_owned(),
            "vector" | "span" | "array" if read_only => format!("std::span<const {arg}>"),
            "vector" | "span" | "array" => format!("std::span<{arg}>"),
            _ => format!("{}{}*", if read_only { "const " } else { "" }, written(inner)),
        }
    }

    /// A shim's result for a C++ function `name` returning `t`, with the functions that go
    /// with it: a string as a `std::string*` with its text and its `destroy`, a vector or a
    /// span as a handle of the shim's own with its count and elements, a `std::unique_ptr`
    /// as what it owns, and anything else of the standard library as a handle of the shim's.
    unsafe fn shim_result(
        &self,
        t: CXType,
        name: &str,
        before: &mut Vec<String>,
        after: &mut Vec<String>,
    ) -> String {
        let (inner, by_ref) = match t.kind {
            CXType_LValueReference | CXType_RValueReference => (clang_getPointeeType(t), true),
            _ => (t, false),
        };
        let canonical = clang_getCanonicalType(inner);
        let decl = clang_getTypeDeclaration(canonical);
        if canonical.kind != CXType_Record || !in_std(decl) {
            return shim_spelling(t);
        }
        // A reference into something C++ keeps: the pointer to it, a handle.
        if by_ref && plain_std_name(&written(inner)) {
            let read_only = clang_isConstQualifiedType(inner) != 0;
            if string(clang_getCursorSpelling(decl)) == "basic_string" {
                after.push("const char* c_str(const std::string* s);".to_owned());
            }
            return format!("{}{}*", if read_only { "const " } else { "" }, written(inner));
        }
        let arg = written_arg(canonical, 0);
        match string(clang_getCursorSpelling(decl)).as_str() {
            "basic_string" | "basic_string_view" => {
                after.push("const char* c_str(const std::string* s);".to_owned());
                after.push("void destroy(std::string* s);".to_owned());
                "std::string*".to_owned()
            }
            "vector" | "span" | "array" => {
                let list = format!("{}List", capitalised(name));
                before.push(format!("struct {list};"));
                after.push(format!("size_t count(const {list}* list);"));
                after.push(format!("const {arg}* at(const {list}* list, size_t i);"));
                after.push(format!("void destroy({list}* list);"));
                format!("{list}*")
            }
            "unique_ptr" => {
                after.push(format!("void destroy({arg}* p);"));
                format!("{arg}*")
            }
            _ => {
                let handle = format!("{}Result", capitalised(name));
                before.push(format!("struct {handle};"));
                after.push(format!("void destroy({handle}* p);"));
                format!("{handle}*")
            }
        }
    }
}
