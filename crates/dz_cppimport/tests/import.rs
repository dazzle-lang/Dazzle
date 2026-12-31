//! The importer against a real header: `tests/run/cinterop`'s `mini.h` (spec §15.2).

use std::path::{Path, PathBuf};

use dz_cppimport::{
    import, CInt, CType, ConstValue, DeclKind, ImportError, Operator, Receiver, Request,
};

fn mini() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/run/cinterop/vendor/mini/include")
}

/// `None` when this machine has no libclang, which is reported rather than failed: the
/// rest of the compiler does not need it.
fn import_mini() -> Option<std::sync::Arc<dz_cppimport::Header>> {
    let dirs = [mini()];
    let req = Request {
        headers: &["mini.h".to_owned()],
        include_dirs: &dirs,
        defines: &[],
        cpp_standard: "c++17",
        from_dir: &std::env::temp_dir(),
        instantiate: &[],
        cache: None,
        target: &[],
    };
    match import(&req) {
        Ok(h) => Some(h),
        Err(ImportError::Unavailable(e)) => {
            eprintln!("skipping: libclang is not available: {e}");
            None
        }
        Err(e) => panic!("mini.h did not import: {e:?}"),
    }
}

const I32: CType = CType::Int(CInt { bits: 32, signed: true, varies: false });

#[test]
fn a_c_header_imports_its_functions_structs_enums_and_macros() {
    let Some(h) = import_mini() else { return };
    let kind = |name: &str| {
        &h.decl(name).unwrap_or_else(|| panic!("`{name}` was not imported: {h:#?}")).kind
    };

    assert!(matches!(kind("MiniVec2"), DeclKind::Struct { fields, .. } if fields.len() == 2
        && fields[0].name == "x" && fields[0].ty == CType::Float { bits: 32 }));
    match kind("mini_add") {
        DeclKind::Fn { params, ret, .. } => {
            assert_eq!(params.len(), 2);
            assert_eq!(params[0].ty, CType::Named("::MiniVec2".into()));
            assert_eq!(*ret, CType::Named("::MiniVec2".into()));
        }
        other => panic!("{other:?}"),
    }
    // `int *` is writable and `const int *` is not (spec §15.2, §18.37).
    match kind("mini_fill") {
        DeclKind::Fn { params, .. } => {
            assert_eq!(params[0].ty, CType::Ptr { mutable: true, pointee: Box::new(I32) })
        }
        other => panic!("{other:?}"),
    }
    match kind("mini_sum") {
        DeclKind::Fn { params, .. } => {
            assert_eq!(params[0].ty, CType::Ptr { mutable: false, pointee: Box::new(I32) })
        }
        other => panic!("{other:?}"),
    }
    assert!(matches!(kind("mini_name"), DeclKind::Fn { ret: CType::CStr, .. }));

    // An unscoped enum is a type, and each enumerator a constant of its own.
    assert!(
        matches!(kind("MiniShape"), DeclKind::Enum { scoped: false, variants, .. } if variants.len() == 2)
    );
    assert!(matches!(
        kind("MINI_SQUARE"),
        DeclKind::Const { value: ConstValue::Int(4), from_macro: false, ty: None }
    ));

    assert!(matches!(
        kind("MINI_VERSION"),
        DeclKind::Const { value: ConstValue::Int(7), from_macro: true, ty: None }
    ));
    assert!(matches!(
        kind("MINI_HALF"),
        DeclKind::Const { value: ConstValue::Float { single: true, .. }, .. }
    ));
    // The include guard is not a constant.
    assert!(h.decl("MINI_H").is_none());
}

#[test]
fn a_struct_the_header_never_defines_is_a_handle() {
    // spec §15.2, §18.40 — `MiniCounter` is declared and defined only in the library's own
    // source, as RGFW's window and C's `FILE` are.
    let Some(h) = import_mini() else { return };
    let kind =
        |name: &str| &h.decl(name).unwrap_or_else(|| panic!("`{name}` was not imported")).kind;

    assert!(
        matches!(kind("MiniCounter"), DeclKind::Struct { opaque: true, fields, .. } if fields.is_empty())
    );
    // The functions that pass one around import as usual.
    let handle = CType::Named("::MiniCounter".into());
    match kind("mini_bump") {
        DeclKind::Fn { params, .. } => {
            assert_eq!(
                params[0].ty,
                CType::Ptr { mutable: true, pointee: Box::new(handle.clone()) }
            )
        }
        other => panic!("{other:?}"),
    }
    assert!(matches!(
        kind("mini_counter"),
        DeclKind::Fn { ret: CType::Ptr { mutable: true, .. }, .. }
    ));
    match kind("mini_count") {
        DeclKind::Fn { params, .. } => {
            assert_eq!(params[0].ty, CType::Ptr { mutable: false, pointee: Box::new(handle) })
        }
        other => panic!("{other:?}"),
    }
}

/// Spec §15.2, D-0094 point 6: a function taking only values is safe to call whatever the
/// recipe says, and one that can hand C a pointer to Dazzle memory is not, unless a recipe
/// vouches for it with `keeps`.
#[test]
fn a_function_taking_only_values_hands_c_no_pointer() {
    let Some(h) = import_mini() else { return };
    let takes = |name: &str| match &h.decl(name).unwrap_or_else(|| panic!("no `{name}`")).kind {
        DeclKind::Fn { params, .. } => h.takes_pointer(params),
        other => panic!("{other:?}"),
    };
    // Numbers, a struct of numbers by value, an enum, a C string, a callback, a handle.
    for name in ["mini_scale", "mini_add", "mini_sides", "mini_length", "mini_apply", "mini_count"]
    {
        assert!(!takes(name), "{name} takes only values");
    }
    // `int *`, `const int *`, a pointer to a struct, and the one that keeps its pointer.
    for name in ["mini_fill", "mini_sum", "mini_config_total", "mini_read_int", "mini_watch"] {
        assert!(takes(name), "{name} takes a pointer");
    }
    // What a recipe's `keeps` names them by.
    let names = h.function_names();
    assert!(names.contains(&"mini_watch".to_owned()), "{names:?}");
    assert!(!names.iter().any(|n| n == "MiniVec2"), "{names:?}");
}

#[test]
fn a_c_union_imports_as_a_type_whose_members_overlap() {
    // spec §15.2, §18.41 — Dazzle's own `union` is tagged and a C one is not, so it comes
    // in as a type with members, the way RGFW's event does.
    let Some(h) = import_mini() else { return };
    let kind =
        |name: &str| &h.decl(name).unwrap_or_else(|| panic!("`{name}` was not imported")).kind;

    match kind("MiniValue") {
        DeclKind::Struct { fields, is_union: true, opaque: false, .. } => {
            assert_eq!(fields.len(), 2);
            assert_eq!(fields[0].name, "as_int");
            assert_eq!(fields[0].ty, I32);
            assert_eq!(fields[1].ty, CType::Float { bits: 32 });
        }
        other => panic!("{other:?}"),
    }
    // And the functions that take or return one import as usual.
    assert!(
        matches!(kind("mini_int_value"), DeclKind::Fn { ret, .. } if *ret == CType::Named("::MiniValue".into()))
    );
    assert!(matches!(kind("mini_read_int"), DeclKind::Fn { params, .. } if params[0].ty
        == CType::Ptr { mutable: false, pointee: Box::new(CType::Named("::MiniValue".into())) }));
}

#[test]
fn a_field_of_an_unnamed_struct_names_it_through_decltype() {
    // spec §15.2 — miniaudio's `ma_device_config` keeps its playback settings in
    // `struct { … } playback;`. Leaving the field out would leave no way to set them.
    let Some(h) = import_mini() else { return };
    let decl = |name: &str| h.decl(name).unwrap_or_else(|| panic!("`{name}` was not imported"));

    let output = CType::Named("decltype(::MiniConfig::output)".into());
    match &decl("MiniConfig").kind {
        DeclKind::Struct { fields, .. } => {
            assert_eq!(fields.len(), 2, "{fields:?}");
            assert_eq!(fields[1].name, "output");
            assert_eq!(fields[1].ty, output);
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(decl("MiniConfig_output").cpp, "decltype(::MiniConfig::output)");
    // One level down, through the first.
    let gain = decl("MiniConfig_output_gain");
    assert_eq!(gain.cpp, "decltype(decltype(::MiniConfig::output)::gain)");
    assert!(matches!(&gain.kind, DeclKind::Struct { fields, .. } if fields.len() == 2));
}

#[test]
fn a_struct_keeps_its_array_members_and_bit_fields() {
    // spec §15.2 — the shapes raylib's `Matrix` and RGFW's device structs are built from.
    let Some(h) = import_mini() else { return };
    match &h.decl("MiniFlags").expect("MiniFlags was not imported").kind {
        DeclKind::Struct { fields, .. } => {
            assert_eq!(fields.len(), 3, "{fields:?}");
            assert!(fields[0].bitfield && fields[1].bitfield, "{fields:?}");
            assert_eq!(fields[2].name, "samples");
            assert_eq!(fields[2].ty, CType::Array { len: 4, elem: Box::new(I32) });
            assert!(!fields[2].bitfield);
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_callback_imports_as_a_function_type() {
    // spec §15.2 — a C function pointer is Dazzle's own `fn(…) -> T`, which is how RGFW's
    // `void (*)(const RGFW_event *)` callbacks are handed a Dazzle function.
    let Some(h) = import_mini() else { return };
    match &h.decl("mini_apply").expect("mini_apply was not imported").kind {
        DeclKind::Fn { params, ret, .. } => {
            assert_eq!(*ret, I32);
            assert_eq!(params[0].ty, CType::Fn { params: vec![I32], ret: Box::new(I32) });
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_declaration_points_at_its_name_in_the_header() {
    let Some(h) = import_mini() else { return };
    let d = h.decl("mini_add").unwrap();
    let text = std::fs::read_to_string(&h.files[d.loc.file as usize]).unwrap();
    assert_eq!(&text[d.loc.start as usize..d.loc.end as usize], "mini_add");
}

/// A library whose API is spread over several headers is one import (spec §15.1): what each
/// declares is imported, each header's path is where the search found it, and the second
/// passes — a macro's type, here — see every header rather than only the first.
#[test]
fn several_headers_are_one_import() {
    let dir = std::env::temp_dir().join("dz_import_two_headers");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("first.h"), "#pragma once\ntypedef struct Pair { int a; int b; } Pair;\nextern \"C\" int first(int x);\n").unwrap();
    std::fs::write(
        dir.join("second.h"),
        "#pragma once\n#include \"first.h\"\nextern \"C\" Pair second(Pair p);\n#define ORIGIN ((Pair){ 0, 0 })\n",
    )
    .unwrap();
    let dirs = [dir.clone()];
    let headers = ["first.h".to_owned(), "second.h".to_owned()];
    let req = Request {
        headers: &headers,
        include_dirs: &dirs,
        defines: &[],
        cpp_standard: "c++17",
        from_dir: &std::env::temp_dir(),
        instantiate: &[],
        cache: None,
        target: &[],
    };
    let h = match import(&req) {
        Ok(h) => h,
        Err(ImportError::Unavailable(e)) => {
            eprintln!("skipping: libclang is not available: {e}");
            return;
        }
        Err(e) => panic!("the two headers did not import: {e:?}"),
    };
    for name in ["Pair", "first", "second"] {
        assert!(h.decl(name).is_some(), "`{name}` was not imported: {h:#?}");
    }
    assert!(
        matches!(&h.decl("ORIGIN").expect("the second header's macro").kind,
            DeclKind::Const { value: ConstValue::Typed(CType::Named(n)), .. } if n == "::Pair"),
        "{:?}",
        h.decl("ORIGIN")
    );
    assert_eq!(h.requested, headers);
    assert!(h.paths[0].ends_with("first.h") && h.paths[1].ends_with("second.h"), "{:?}", h.paths);
    let _ = std::fs::remove_dir_all(&dir);
}

/// glibc opens its C block with a macro, `#define __BEGIN_DECLS extern "C" {`, whose brace
/// closes in another. Every macro after it is still imported: `LC_ALL` of `<locale.h>` was not,
/// on Linux alone (spec §15.2, T-0935).
#[test]
fn a_macro_that_opens_a_brace_takes_none_with_it() {
    let dir = std::env::temp_dir().join("dz_import_begin_decls");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let text = "#pragma once\n#define M_BEGIN extern \"C\" {\n#define M_OPEN {\n#define M_END }\n\
                #define M_START M_BEGIN\n#define M_PAREN (\n#define M_VALUE 6\n\
                #define M_ALL M_VALUE\n#define M_SUM (M_VALUE + 1)\n";
    std::fs::write(dir.join("begin.h"), text).unwrap();
    let dirs = [dir.clone()];
    let req = Request {
        headers: &["begin.h".to_owned()],
        include_dirs: &dirs,
        defines: &[],
        cpp_standard: "c++17",
        from_dir: &std::env::temp_dir(),
        instantiate: &[],
        cache: None,
        target: &[],
    };
    let h = match import(&req) {
        Ok(h) => h,
        Err(ImportError::Unavailable(e)) => {
            eprintln!("skipping: libclang is not available: {e}");
            return;
        }
        Err(e) => panic!("begin.h did not import: {e:?}"),
    };
    for (name, want) in [("M_ALL", 6), ("M_SUM", 7)] {
        match &h.decl(name).unwrap_or_else(|| panic!("`{name}` was not imported")).kind {
            DeclKind::Const { value: ConstValue::Int(n), from_macro: true, .. } => {
                assert_eq!(*n, want, "{name}")
            }
            other => panic!("{name}: {other:?}"),
        }
    }
    for name in ["M_BEGIN", "M_START", "M_OPEN", "M_END", "M_PAREN"] {
        assert!(h.decl(name).is_none(), "`{name}` is no value");
    }
}

/// A loader such as glad names each function through a macro, `#define glClear
/// glad_glClear`, over a global function pointer: a thousand of them in one header, behind
/// macros that do not compile. Every one is imported, however many there are and however
/// many fail before it (spec §15.2).
#[test]
fn every_macro_naming_a_function_pointer_is_imported() {
    let dir = std::env::temp_dir().join("dz_import_loader");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut text = String::from("#pragma once\n");
    for i in 0..40 {
        text.push_str(&format!("#define BROKEN_{i} no_such_name_{i}\n"));
    }
    for i in 0..1000 {
        text.push_str(&format!(
            "typedef int (*PFNPROC{i})(int);\nextern \"C\" PFNPROC{i} loader_f{i};\n#define f{i} loader_f{i}\n"
        ));
    }
    std::fs::write(dir.join("loader.h"), text).unwrap();
    let dirs = [dir.clone()];
    let req = Request {
        headers: &["loader.h".to_owned()],
        include_dirs: &dirs,
        defines: &[],
        cpp_standard: "c++17",
        from_dir: &std::env::temp_dir(),
        instantiate: &[],
        cache: None,
        target: &[],
    };
    let h = match import(&req) {
        Ok(h) => h,
        Err(ImportError::Unavailable(e)) => {
            eprintln!("skipping: libclang is not available: {e}");
            return;
        }
        Err(e) => panic!("loader.h did not import: {e:?}"),
    };
    let f = CType::Fn { params: vec![I32], ret: Box::new(I32) };
    for name in ["f0", "f511", "f512", "f999"] {
        match &h.decl(name).unwrap_or_else(|| panic!("`{name}` was not imported")).kind {
            DeclKind::Const { value: ConstValue::Typed(t), from_macro: true, .. } => {
                assert_eq!(*t, f, "{name}")
            }
            other => panic!("{name}: {other:?}"),
        }
    }
    assert!(h.skipped.iter().any(|s| s.name == "BROKEN_39"), "{:?}", h.skipped);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_missing_header_is_reported_with_clang_s_words() {
    let req = Request {
        headers: &["no_such_header.h".to_owned()],
        include_dirs: &[],
        defines: &[],
        cpp_standard: "c++17",
        from_dir: &std::env::temp_dir(),
        instantiate: &[],
        cache: None,
        target: &[],
    };
    match import(&req) {
        Err(ImportError::Failed(msgs)) => {
            assert!(msgs.iter().any(|m| m.contains("no_such_header.h")), "{msgs:?}")
        }
        Err(ImportError::Unavailable(_)) => {}
        Ok(h) => panic!("imported a header that does not exist: {h:?}"),
    }
}

// ---------------------------------------------------------------------------
// C++ (spec §15.2, §15.4) — `tests/run/cppinterop`'s `shapes.hpp`
// ---------------------------------------------------------------------------

fn shapes() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/run/cppinterop/vendor/shapes/include")
}

fn import_shapes(instantiate: &[(String, String)]) -> Option<std::sync::Arc<dz_cppimport::Header>> {
    let dirs = [shapes()];
    let req = Request {
        headers: &["shapes.hpp".to_owned()],
        include_dirs: &dirs,
        defines: &[],
        // As the fixture's manifest says: its header takes a `std::span` (D-0147).
        cpp_standard: "c++20",
        from_dir: &std::env::temp_dir(),
        instantiate,
        cache: None,
        target: &[],
    };
    match import(&req) {
        Ok(h) => Some(h),
        Err(ImportError::Unavailable(e)) => {
            eprintln!("skipping: libclang is not available: {e}");
            None
        }
        Err(e) => panic!("shapes.hpp did not import: {e:?}"),
    }
}

#[test]
fn a_namespace_is_a_scope_its_declarations_are_reached_through() {
    // spec §15.2 — `ns::A::B::thing`, and the C++ spelling kept beside the Dazzle name.
    let Some(h) = import_shapes(&[]) else { return };
    let d = |n: &str| h.decl(n).unwrap_or_else(|| panic!("`{n}` was not imported: {h:#?}"));

    assert_eq!(d("Point").scope, vec!["shapes".to_owned()]);
    assert_eq!(d("Point").cpp, "::shapes::Point");
    // A nested namespace adds a segment, on both sides.
    assert_eq!(d("manhattan").scope, vec!["shapes".to_owned(), "geom".to_owned()]);
    assert_eq!(d("manhattan").cpp, "::shapes::geom::manhattan");
    // A type named in a signature carries the C++ path, so two namespaces may each declare
    // a `Point` without either being mistaken for the other.
    match &d("area_of").kind {
        DeclKind::Fn { params, .. } => {
            assert_eq!(params[0].ty, CType::Named("::shapes::Kind".into()))
        }
        other => panic!("{other:?}"),
    }
    assert!(matches!(&d("Kind").kind, DeclKind::Enum { scoped: true, .. }));
}

#[test]
fn a_cpp_reference_is_a_dazzle_reference() {
    // spec §15.2 — `const T&` is `&T` and `T&` is `&mut T`. A C++ API takes one almost
    // everywhere a C API would take a pointer, so without this most headers import nothing.
    let Some(h) = import_shapes(&[]) else { return };
    let point = CType::Named("::shapes::Point".into());
    match &h.decl("length_sq").expect("length_sq was not imported").kind {
        DeclKind::Fn { params, .. } => assert_eq!(
            params[0].ty,
            CType::Ref { mutable: false, referent: Box::new(point.clone()) }
        ),
        other => panic!("{other:?}"),
    }
    match &h.decl("translate").expect("translate was not imported").kind {
        DeclKind::Fn { params, .. } => {
            assert_eq!(params[0].ty, CType::Ref { mutable: true, referent: Box::new(point) })
        }
        other => panic!("{other:?}"),
    }
}

/// D-0147: C++'s standard library crosses as a view parameter and as a handle, and nothing
/// else. A declaration taking a `std::string` is left out with the reason, and its help is
/// the shim to write.
#[test]
fn a_standard_library_type_crosses_only_as_a_view_or_a_handle() {
    let Some(h) = import_shapes(&[]) else { return };
    let param = |name: &str| match &h.decl(name).unwrap_or_else(|| panic!("no `{name}`")).kind {
        DeclKind::Fn { params, .. } => params[0].ty.clone(),
        other => panic!("{other:?}"),
    };
    let f32 = Box::new(CType::Float { bits: 32 });
    assert_eq!(param("letters"), CType::StrView);
    assert_eq!(param("weigh"), CType::Span { mutable: false, elem: f32 });
    assert!(matches!(param("stamp"), CType::Span { mutable: true, .. }));

    // `std::string*` is a handle, under its own name in `std`.
    let handle = CType::Named("::std::string".into());
    match &h.decl("label").expect("label was not imported").kind {
        DeclKind::Fn { ret, .. } => {
            assert_eq!(*ret, CType::Ptr { mutable: true, pointee: Box::new(handle) })
        }
        other => panic!("{other:?}"),
    }
    let string = h.decls.iter().find(|d| d.cpp == "::std::string").expect("no handle");
    assert_eq!((string.name.as_str(), string.scope.clone()), ("string", vec!["std".to_owned()]));
    assert!(matches!(string.kind, DeclKind::Struct { opaque: true, .. }));

    assert!(h.decl("shout").is_none(), "a `std::string` by reference crossed");
    let s = h.skipped.iter().find(|s| s.name == "shout").expect("`shout` is not left out");
    assert_eq!(
        s.reason,
        "its parameter `s` is a `std::string`, which Dazzle does not import (D-0147)"
    );
    let help = s.help.as_deref().unwrap_or_default();
    assert!(help.contains("std::string* shout(std::string_view s);"), "{help}");
}

/// The parameters of `name`'s declarations, in the header's order.
fn overloads_of(h: &dz_cppimport::Header, name: &str) -> Vec<Vec<dz_cppimport::Param>> {
    h.decls
        .iter()
        .filter(|d| d.name == name)
        .map(|d| match &d.kind {
            DeclKind::Fn { params, .. } => params.clone(),
            other => panic!("`{name}` is {other:?}"),
        })
        .collect()
}

#[test]
fn a_default_argument_is_recorded_so_a_call_may_leave_it_out() {
    // spec §15.2 — `int scaled(int value, int times = 2, int plus = 0)`.
    let Some(h) = import_shapes(&[]) else { return };
    let scaled = overloads_of(&h, "scaled");
    let defaults: Vec<bool> = scaled[0].iter().map(|p| p.has_default).collect();
    assert_eq!(defaults, [false, true, true]);
}

#[test]
fn every_overload_of_a_free_function_is_imported() {
    // spec §15.3 — three `describe`s, each with its own parameters; the header's
    // declaration of each is read once, not again for its definition elsewhere.
    let Some(h) = import_shapes(&[]) else { return };
    let tys: Vec<Vec<CType>> = overloads_of(&h, "describe")
        .into_iter()
        .map(|ps| ps.into_iter().map(|p| p.ty).collect())
        .collect();
    let int = |signed| CType::Int(CInt { bits: 32, signed, varies: false });
    assert_eq!(
        tys,
        [
            vec![int(true)],
            vec![CType::Named("::shapes::Point".into()), int(true)],
            vec![int(false), int(false)],
        ]
    );
    assert!(h.decls.iter().filter(|d| d.name == "describe").all(|d| d.cpp == "::shapes::describe"));
}

#[test]
fn an_array_parameter_takes_the_whole_array_by_reference() {
    // spec §15.2 — `float rgb[3]` is `&mut [3]f32`, `const float rgb[3]` is `&[3]f32`, and
    // the call casts to the element pointer C++ takes.
    let Some(h) = import_shapes(&[]) else { return };
    let array = CType::Array { len: 3, elem: Box::new(CType::Float { bits: 32 }) };
    let halve = &overloads_of(&h, "halve")[0][0];
    assert_eq!(halve.ty, CType::Ref { mutable: true, referent: Box::new(array.clone()) });
    assert_eq!(halve.c_cast.as_deref(), Some("float *"));
    let total = &overloads_of(&h, "total")[0][0];
    assert_eq!(total.ty, CType::Ref { mutable: false, referent: Box::new(array) });
    assert_eq!(total.c_cast.as_deref(), Some("const float *"));
}

#[test]
fn a_class_imports_its_public_member_functions_and_constructor() {
    // spec §15.2 — a member function is a method, `const` decides the receiver, and a
    // second method of the same name is an overload resolved at the call site (§15.3).
    let Some(h) = import_shapes(&[]) else { return };
    let DeclKind::Struct { methods, fields, move_only, .. } = &h.decl("Counter").unwrap().kind
    else {
        panic!("Counter did not import as a struct");
    };
    assert!(!move_only, "Counter has no destructor of its own");
    // `total` is private: it stays in the type as padding, but is not Dazzle's to name.
    assert!(fields.is_empty(), "{fields:?}");

    let ctors: Vec<&dz_cppimport::Method> = methods.iter().filter(|m| m.is_ctor).collect();
    assert_eq!(ctors.len(), 1);
    assert_eq!(ctors[0].params[0].ty, I32);

    let by_name = |n: &str| methods.iter().filter(|m| m.name == n).collect::<Vec<_>>();
    // `int value() const` reads its receiver.
    let value = by_name("value");
    assert_eq!(value.len(), 1);
    assert_eq!(value[0].receiver, Some(dz_cppimport::Receiver::Ref));
    assert_eq!(value[0].ret, I32);
    // `void add(int)` and `void add(Point)` are one overload set.
    let add = by_name("add");
    assert_eq!(add.len(), 2, "{add:?}");
    assert!(add.iter().all(|m| m.receiver == Some(dz_cppimport::Receiver::MutRef)));
    assert_eq!(add[0].params[0].ty, I32);
    assert_eq!(add[1].params[0].ty, CType::Named("::shapes::Point".into()));
}

#[test]
fn a_class_with_a_destructor_and_no_copy_constructor_is_move_only() {
    // spec §15.2 — C++ runs the destructor itself, so Dazzle emits no `drop`; copying it
    // would destroy the same resource twice, so the type is move-only.
    let Some(h) = import_shapes(&[]) else { return };
    let DeclKind::Struct { move_only, methods, .. } = &h.decl("Buffer").unwrap().kind else {
        panic!("Buffer did not import as a struct");
    };
    assert!(move_only);
    // The deleted copy constructor is C++'s own business and is not a method to call.
    assert_eq!(methods.iter().filter(|m| m.is_ctor).count(), 1);
    assert!(methods
        .iter()
        .any(|m| m.name == "fill" && m.receiver == Some(dz_cppimport::Receiver::MutRef)));
}

#[test]
fn a_template_is_imported_only_where_an_instantiation_is_named() {
    // spec §15.4 — templates are not mapped onto Dazzle generics: `[cpp.instantiate]` names
    // the instantiations wanted, and each is an ordinary concrete type.
    let Some(bare) = import_shapes(&[]) else { return };
    assert!(bare.decl("Pair").is_none(), "a template imported without being asked for");
    assert!(bare.decl("IntPair").is_none());

    let wanted = [("shapes::Pair<int>".to_owned(), "IntPair".to_owned())];
    let Some(h) = import_shapes(&wanted) else { return };
    let d = h.decl("IntPair").unwrap_or_else(|| panic!("IntPair was not imported: {h:#?}"));
    // The Dazzle name is the one that was asked for; the C++ spelling is the instantiation.
    assert_eq!(d.cpp, "::shapes::Pair<int>");
    let DeclKind::Struct { methods, .. } = &d.kind else { panic!("{:?}", d.kind) };
    // The template's parameters are bound to this instantiation's arguments, so `T` is
    // `int` in every member it has.
    let ctor = methods.iter().find(|m| m.is_ctor).expect("no constructor");
    assert_eq!(ctor.params.len(), 2);
    assert!(ctor.params.iter().all(|p| p.ty == I32), "{ctor:?}");
    let sum = methods.iter().find(|m| m.name == "sum").expect("no `sum`");
    assert_eq!(sum.ret, I32);
}

/// A header written for one test, in a folder of its own under the temporary directory.
fn import_text(test: &str, file: &str, text: &str) -> Option<std::sync::Arc<dz_cppimport::Header>> {
    import_text_with(test, file, text, &[])
}

/// [`import_text`], with `[cpp.instantiate]`'s entries.
fn import_text_with(
    test: &str,
    file: &str,
    text: &str,
    instantiate: &[(String, String)],
) -> Option<std::sync::Arc<dz_cppimport::Header>> {
    let dir = std::env::temp_dir().join(format!("dz_cppimport_{test}"));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join(file), text).unwrap();
    let dirs = [dir];
    let req = Request {
        headers: &[file.to_owned()],
        include_dirs: &dirs,
        defines: &[],
        cpp_standard: "c++17",
        from_dir: &std::env::temp_dir(),
        instantiate,
        cache: None,
        target: &[],
    };
    match import(&req) {
        Ok(h) => Some(h),
        Err(ImportError::Unavailable(e)) => {
            eprintln!("skipping: libclang is not available: {e}");
            None
        }
        Err(e) => panic!("{file} did not import: {e:?}"),
    }
}

#[test]
fn a_static_member_is_named_through_its_class() {
    // T-0357, spec §15.2 — a `static` member function has no receiver and is called as an
    // associated function; a constant one of a number, `bool` or enum type is an associated
    // constant with the value C++ gives it; a variable one is a global, and left out.
    let header = "namespace pr {
enum class Mode { Off, On };
class Buffer {
public:
    static int live();
    static int live(int extra);
    static constexpr int MAX = 1 << 10;
    static constexpr unsigned short SMALL = 7;
    static constexpr float RATE = 0.5f;
    static constexpr double WIDE = 2.25;
    static const bool ON = true;
    static constexpr Mode START = Mode::On;
    static constexpr const char* NAME = \"buf\";
    static int created;
};
}
";
    let Some(h) = import_text("t0357", "probe.hpp", header) else { return };
    let d = h.decls.iter().find(|d| d.name == "Buffer").unwrap_or_else(|| panic!("{h:#?}"));
    let DeclKind::Struct { methods, consts, .. } = &d.kind else { panic!("{:?}", d.kind) };
    let live: Vec<_> = methods.iter().filter(|m| m.name == "live").collect();
    assert_eq!(live.len(), 2, "{methods:#?}");
    assert!(live.iter().all(|m| m.receiver.is_none() && !m.is_ctor));
    let value = |name: &str| {
        let c = consts.iter().find(|c| c.name == name);
        c.unwrap_or_else(|| panic!("`{name}` is not a constant: {consts:#?}")).value.clone()
    };
    assert_eq!(value("MAX"), ConstValue::Int(1024));
    assert_eq!(value("SMALL"), ConstValue::Int(7));
    assert_eq!(value("RATE"), ConstValue::Float { value: 0.5, single: true });
    assert_eq!(value("WIDE"), ConstValue::Float { value: 2.25, single: false });
    assert_eq!(value("ON"), ConstValue::Int(1));
    assert_eq!(value("START"), ConstValue::Int(1));
    let skipped = |name: &str| {
        let s = h.skipped.iter().find(|s| s.name == name);
        s.unwrap_or_else(|| panic!("`{name}` is not among the left out: {:#?}", h.skipped))
    };
    assert!(skipped("Buffer::created").reason.contains("not constant"));
    assert!(skipped("Buffer::NAME").reason.contains("not a number"));
}

#[test]
fn a_type_nested_in_a_class_is_named_through_it() {
    // T-0360, spec §15.2 — a public struct or enum declared inside a C++ class is a
    // declaration of its own, its C++ path the class's; one nested in that is named through
    // both. A C struct's inner struct is C's, at file scope, and keeps its own name; in a header
    // only C++ reads there is no C struct, and `Inner` is `Outer`'s as any other is (T-0965).
    let header = "namespace pr {
class Buffer {
public:
    struct Stats { int reads; int writes; struct Peak { int at; } peak; };
    enum class Mode { Read, Write };
    enum Flag { Dirty = 4 };
    Stats stats() const;
    void set(Mode m, Flag f);
};
}
struct Outer { struct Inner { int a; } inner; };
";
    let Some(h) = import_text("t0360", "probe.hpp", header) else { return };
    let decl = |cpp: &str| {
        let d = h.decls.iter().find(|d| d.cpp == cpp);
        d.unwrap_or_else(|| panic!("`{cpp}` was not imported: {:#?}", h.decls))
    };
    let stats = decl("::pr::Buffer::Stats");
    assert_eq!(
        (stats.name.as_str(), &stats.scope),
        ("Stats", &vec!["pr".to_owned(), "Buffer".to_owned()])
    );
    let peak = decl("::pr::Buffer::Stats::Peak");
    assert_eq!(peak.scope, ["pr", "Buffer", "Stats"]);
    assert!(matches!(decl("::pr::Buffer::Mode").kind, DeclKind::Enum { scoped: true, .. }));
    // An unscoped enumerator is the class's, as C++ makes it.
    assert_eq!(decl("::pr::Buffer::Dirty").scope, ["pr", "Buffer"]);
    let DeclKind::Struct { methods, .. } = &decl("::pr::Buffer").kind else { panic!() };
    let stats_fn = methods.iter().find(|m| m.name == "stats").expect("stats() kept");
    assert_eq!(stats_fn.ret, CType::Named("::pr::Buffer::Stats".into()));
    assert!(methods.iter().any(|m| m.name == "set"), "{methods:#?}");
    assert_eq!(decl("::Outer::Inner").scope, ["Outer"]);
    // C's inner struct is not nested: C names it `struct Inner`.
    let header = "struct Outer { struct Inner { int a; } inner; };\n";
    let Some(h) = import_text("t0965", "probe.h", header) else { return };
    let inner = h.decls.iter().find(|d| d.name == "Inner").unwrap_or_else(|| panic!("{h:#?}"));
    assert!(inner.scope.is_empty() && !inner.cpp.contains("Outer"), "{inner:#?}");
}

#[test]
fn an_operator_is_the_trait_it_stands_for() {
    // T-0358, spec §11.2 — each C++ operator with an operator trait is a method tagged with
    // it; `Ord` is made from `<` and `==`, `!=` and the rest are Dazzle's own, and what has
    // no trait, or does not have its trait's shape, is left out saying why.
    let header = "namespace pr {
struct V {
    float x;
    V operator+(const V& o) const;
    V operator-() const;
    V& operator*=(float k);
    bool operator==(const V& o) const;
    bool operator!=(const V& o) const;
    bool operator<(const V& o) const;
    bool operator>(const V& o) const;
    float& operator[](int i);
    float operator[](long i) const;
    float operator()(int i) const;
    V& operator=(const V& o);
    explicit operator bool() const;
};
V operator-(const V& a, const V& b);
struct W {
    bool operator==(int i) const;
    bool operator<(const W& o) const;
    bool operator<=(const W& o) const;
};
}
";
    let Some(h) = import_text("t0358", "probe.hpp", header) else { return };
    let ops = |name: &str| {
        let d = h.decls.iter().find(|d| d.name == name).unwrap_or_else(|| panic!("{h:#?}"));
        let DeclKind::Struct { methods, .. } = &d.kind else { panic!("{:?}", d.kind) };
        methods.iter().filter_map(|m| m.op.map(|op| (op, m.clone()))).collect::<Vec<_>>()
    };
    let v = ops("V");
    let has = |op: Operator| v.iter().find(|(o, _)| *o == op).map(|(_, m)| m.clone());
    for op in [
        Operator::Add,
        Operator::Neg,
        Operator::MulAssign,
        Operator::Eq,
        Operator::Cmp,
        Operator::IndexMut,
        Operator::Sub,
    ] {
        assert!(has(op).is_some(), "{op:?} missing: {v:#?}");
    }
    // `*=` changes the object and gives nothing back to Dazzle.
    assert_eq!(has(Operator::MulAssign).unwrap().ret, CType::Void);
    // The free `-`: its first operand is the receiver, the second the one parameter.
    let sub = has(Operator::Sub).unwrap();
    assert_eq!(sub.params.len(), 1);
    assert_eq!(sub.receiver, Some(dz_cppimport::Receiver::Ref));
    assert!(has(Operator::Index).is_none(), "the `[]` returning a value is no `Index`");

    let reason = |name: &str| {
        let s = h.skipped.iter().find(|s| s.name == name);
        s.unwrap_or_else(|| panic!("`{name}` is not among the left out: {:#?}", h.skipped))
            .reason
            .clone()
    };
    assert!(reason("V::operator()").contains("call operator"));
    assert!(reason("V::operator=").contains("assignment"));
    assert!(reason("V::operator bool").contains("conversion"));
    // `!=` and `>` are made from `==` and `Ord`, which `V` has: nothing is left out.
    assert!(h.skipped.iter().all(|s| s.name != "V::operator!=" && s.name != "V::operator>"));
    // `W`'s `==` compares with an `int`, so it has no `Eq`, and so no `Ord` either.
    assert!(ops("W").is_empty(), "{:#?}", ops("W"));
    assert!(reason("W::operator==").contains("another type"));
    assert!(reason("W::operator<").contains("no `operator==`"));
    assert!(reason("W::operator<=").contains("does not have"));
}

#[test]
fn a_namespace_constant_is_a_typed_const_and_a_variable_a_static() {
    // T-0359, T-0364, spec §15.2 — a `constexpr` or `const` the import can evaluate keeps
    // its declared type; a global variable is a static of its type; a constant with no value
    // in the header, or a global whose type does not cross, is left out saying why, and one
    // the header keeps to itself is passed over.
    let header = "namespace pr {
enum class Kind { A, B };
constexpr int LIMIT = 64;
constexpr double RATIO = 2.5;
const bool ON = true;
constexpr Kind BEST = Kind::B;
extern int counter;
extern int table[4];
extern int counter;
extern int& alias;
extern const int LATER;
static int hidden;
constexpr const char* NAME = \"pr\";
}
";
    let Some(h) = import_text("t0359", "probe.hpp", header) else { return };
    let konst = |name: &str| {
        let d = h.decls.iter().find(|d| d.name == name).unwrap_or_else(|| panic!("{h:#?}"));
        let DeclKind::Const { value, ty: Some(ty), from_macro: false } = &d.kind else {
            panic!("{:?}", d.kind)
        };
        (value.clone(), ty.clone())
    };
    assert_eq!(konst("LIMIT"), (ConstValue::Int(64), I32));
    assert!(
        matches!(konst("RATIO"), (ConstValue::Float { value, single: false }, CType::Float { bits: 64 }) if value == 2.5)
    );
    assert_eq!(konst("ON"), (ConstValue::Int(1), CType::Bool));
    assert!(matches!(konst("BEST"), (ConstValue::Int(1), CType::Named(n)) if n == "::pr::Kind"));

    let reason = |name: &str| {
        let s = h.skipped.iter().find(|s| s.name == name);
        s.unwrap_or_else(|| panic!("`{name}` is not among the left out: {:#?}", h.skipped))
            .reason
            .clone()
    };
    let statics: Vec<(&str, &CType)> = h
        .decls
        .iter()
        .filter_map(|d| match &d.kind {
            DeclKind::Static { ty } => Some((d.name.as_str(), ty)),
            _ => None,
        })
        .collect();
    // Declared twice, imported once.
    assert!(
        matches!(statics.as_slice(), [("counter", t), ("table", CType::Array { len: 4, .. })] if **t == I32),
        "{statics:#?}"
    );
    assert!(reason("alias").contains("reference"));
    assert!(reason("LATER").contains("value"));
    assert!(reason("NAME").contains("value"));
    assert!(
        h.skipped.iter().all(|s| s.name != "hidden" && s.name != "counter"),
        "{:#?}",
        h.skipped
    );
    assert!(h.decls.iter().all(|d| d.name != "hidden"));
}

#[test]
fn a_template_instance_is_a_field_type_and_a_function() {
    // T-0361, spec §15.4 — a field of the library's own template is the instantiation the
    // manifest names, matched by its canonical spelling; one it does not name is left out
    // saying so. A function template's instance is a function with the Dazzle name.
    let header = "namespace pr {
template <typename T> struct Box { T v; };
template <typename T> T biggest(T a, T b) { return a > b ? a : b; }
struct Holder {
    Box<int> kept;
    Box<long> unnamed;
    Box<int>* pointed;
};
}
";
    let wanted = [
        ("pr::Box<int>".to_owned(), "IntBox".to_owned()),
        ("pr::biggest<float>".to_owned(), "biggest_f32".to_owned()),
        ("pr::biggest<nothing>".to_owned(), "broken".to_owned()),
    ];
    let Some(h) = import_text_with("t0361", "probe.hpp", header, &wanted) else { return };
    let holder = h.decls.iter().find(|d| d.name == "Holder").unwrap_or_else(|| panic!("{h:#?}"));
    let DeclKind::Struct { fields, .. } = &holder.kind else { panic!("{:?}", holder.kind) };
    let names: Vec<&str> = fields.iter().map(|f| f.name.as_str()).collect();
    assert_eq!(names, ["kept", "pointed"], "{fields:#?}");
    let int_box = h.decls.iter().find(|d| d.name == "IntBox").unwrap();
    assert_eq!(fields[0].ty, CType::Named(int_box.cpp.clone()));

    let skipped = |name: &str| {
        let s = h.skipped.iter().find(|s| s.name == name);
        s.unwrap_or_else(|| panic!("`{name}` is not among the left out: {:#?}", h.skipped))
            .reason
            .clone()
    };
    assert!(skipped("Holder.unnamed").contains("`[cpp.instantiate]` does not name"));
    assert!(skipped("broken").contains("function template"));

    let f = h.decls.iter().find(|d| d.name == "biggest_f32").unwrap_or_else(|| panic!("{h:#?}"));
    assert_eq!(f.cpp, "::pr::biggest<float>");
    let DeclKind::Fn { params, ret, .. } = &f.kind else { panic!("{:?}", f.kind) };
    assert_eq!(params.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), ["a", "b"]);
    assert_eq!(*ret, CType::Float { bits: 32 });
    assert!(h.decls.iter().all(|d| d.name != "biggest"), "the template is not imported");
}

#[test]
fn a_class_declared_in_one_namespace_block_and_defined_in_another_is_a_value() {
    // Jolt opens `namespace JPH` in every header, declaring `class Vec3;` in one block and
    // defining it in a later one: the definition is what is imported, not a handle, and a
    // function taking one by value is imported with it.
    let header = "namespace pr { class V; float len(const V* v); }
namespace pr { class V { public: float x; float y; }; }
namespace pr { inline V twice(V v) { return V{v.x * 2, v.y * 2}; } }
";
    let Some(h) = import_text("defined", "probe.hpp", header) else { return };
    let v = h.decls.iter().filter(|d| d.name == "V").collect::<Vec<_>>();
    assert_eq!(v.len(), 1, "{h:#?}");
    let DeclKind::Struct { opaque, fields, .. } = &v[0].kind else { panic!("{:?}", v[0].kind) };
    assert!(!opaque, "`V` is defined, so it is no handle");
    assert_eq!(fields.len(), 2);
    assert!(h.decls.iter().any(|d| d.name == "twice"), "{:#?}", h.skipped);
}

#[test]
fn a_size_t_reached_through_a_using_declaration_is_usize() {
    // MSVC's `<cstddef>` gives `std::size_t` as `using ::size_t;`, which libclang shows as a
    // type it does not expose: by its canonical type, `size_t` was a `u64` on Windows alone
    // and `usize` everywhere else (spec §15.2).
    let header = "#include <stddef.h>
namespace pr { using ::size_t; using ::ptrdiff_t; }
pr::size_t count();
const pr::size_t* first();
pr::ptrdiff_t gap();
";
    let Some(h) = import_text("using_size", "probe.hpp", header) else { return };
    let ret = |name: &str| match &h.decl(name).unwrap_or_else(|| panic!("{h:#?}")).kind {
        DeclKind::Fn { ret, .. } => ret.clone(),
        other => panic!("{other:?}"),
    };
    let size = CType::Size { signed: false };
    assert_eq!(ret("count"), size);
    assert_eq!(ret("first"), CType::Ptr { mutable: false, pointee: Box::new(size) });
    assert_eq!(ret("gap"), CType::Size { signed: true });
}

#[test]
fn a_size_t_reached_through_a_typedef_of_another_name_is_usize() {
    // cgltf's `typedef size_t cgltf_size;`: by its canonical type, an `unsigned long`, a
    // `u64` on 64-bit Linux and wrong on Windows and the web. A fixed width keeps its width
    // too, and a chain of names is followed to the one that says (T-0715).
    let header = "#include <stddef.h>
#include <stdint.h>
typedef size_t my_size;
typedef my_size my_count;
typedef ptrdiff_t my_gap;
typedef int64_t my_i64;
typedef unsigned long my_ulong;
my_size size_of_it();
my_count count();
my_gap gap();
my_i64 wide();
my_ulong plain();
";
    let Some(h) = import_text("typedef_size", "probe.h", header) else { return };
    let ret = |name: &str| match &h.decl(name).unwrap_or_else(|| panic!("{h:#?}")).kind {
        DeclKind::Fn { ret, .. } => ret.clone(),
        other => panic!("{other:?}"),
    };
    assert_eq!(ret("size_of_it"), CType::Size { signed: false });
    assert_eq!(ret("count"), CType::Size { signed: false });
    assert_eq!(ret("gap"), CType::Size { signed: true });
    assert_eq!(ret("wide"), CType::Int(CInt { bits: 64, signed: true, varies: false }));
    // A plain `unsigned long` under a name of its own is still the C type, whose width varies.
    assert!(matches!(ret("plain"), CType::Int(CInt { signed: false, varies: true, .. })));
}

#[test]
fn a_base_that_is_a_template_instance_gives_its_members() {
    // T-0010, spec §15.2 — Jolt's `class ShapeSettings : public RefTarget<ShapeSettings>`:
    // libclang shows an implicit instance with no members, so they are read from the
    // template with its parameters bound, and the base is named as the instance. A class's
    // own `operator new` and `delete` are passed over without a word. Its size is spelt
    // `decltype(sizeof(0))`, `size_t` without a header, which is `unsigned long long` on
    // Windows and `unsigned long` elsewhere.
    let header = "namespace pr {
template <typename T> struct Counted {
    int count() const { return n; }
    T* self() { return static_cast<T*>(this); }
    int n = 0;
};
struct Tallied : public Counted<Tallied> {
    int extra = 3;
    static void* operator new(decltype(sizeof(0)) size);
    static void operator delete(void* p);
};
}
";
    let Some(h) = import_text("tbase", "probe.hpp", header) else { return };
    let t = h.decls.iter().find(|d| d.name == "Tallied").unwrap_or_else(|| panic!("{h:#?}"));
    let DeclKind::Struct { methods, fields, bases, .. } = &t.kind else { panic!("{:?}", t.kind) };
    // `extra` is initialised, so the constructor C++ gives `Tallied` is there too (T-0981).
    let names: Vec<&str> = methods.iter().filter(|m| !m.is_ctor).map(|m| m.name.as_str()).collect();
    assert_eq!(names, ["count", "self"], "{methods:#?}");
    let own_self = methods.iter().find(|m| m.name == "self").unwrap();
    assert!(
        matches!(&own_self.ret, CType::Ptr { pointee, .. } if **pointee == CType::Named("::pr::Tallied".into())),
        "`T` is bound to the derived class: {:?}",
        own_self.ret
    );
    let field_names: Vec<&str> = fields.iter().map(|f| f.name.as_str()).collect();
    assert_eq!(field_names, ["extra", "n"]);
    assert_eq!(bases, &["::pr::Counted<pr::Tallied>"]);
    assert!(h.skipped.iter().all(|s| !s.name.contains("operator")), "{:#?}", h.skipped);
}

#[test]
fn a_member_function_template_instance_is_a_method() {
    // T-0365, spec §15.4 — an instance the manifest names is a method of its class by the
    // Dazzle name, with the class's receiver rules, and calls C++ by the instance's
    // spelling; a `static` one has no receiver. A template no instance of which is named
    // is left out saying how to name one, and a key naming no instance says so.
    let header = "namespace pr {
struct Bag {
    int n = 2;
    template <typename T> T get(int i) const { return T(n + i); }
    template <typename T> void put(T v) { n = int(v); }
    template <typename T> static T make() { return T(); }
    template <typename T> T unnamed() const { return T(); }
};
}
";
    let wanted = [
        ("pr::Bag::get<double>".to_owned(), "get_f64".to_owned()),
        ("pr::Bag::put<long long>".to_owned(), "put_i64".to_owned()),
        ("pr::Bag::make<int>".to_owned(), "make_i32".to_owned()),
        ("pr::Bag::get<nothing>".to_owned(), "broken".to_owned()),
    ];
    let Some(h) = import_text_with("t0365", "probe.hpp", header, &wanted) else { return };
    let bag = h.decls.iter().find(|d| d.name == "Bag").unwrap_or_else(|| panic!("{h:#?}"));
    let DeclKind::Struct { methods, .. } = &bag.kind else { panic!("{:?}", bag.kind) };
    let method = |name: &str| {
        methods.iter().find(|m| m.name == name).unwrap_or_else(|| panic!("{methods:#?}"))
    };
    let get = method("get_f64");
    assert_eq!(get.cpp_name.as_deref(), Some("get<double>"));
    assert_eq!(get.receiver, Some(Receiver::Ref));
    assert_eq!(get.ret, CType::Float { bits: 64 });
    assert_eq!(get.params.iter().map(|p| &p.ty).collect::<Vec<_>>(), [&I32]);
    let put = method("put_i64");
    assert_eq!(put.receiver, Some(Receiver::MutRef));
    assert_eq!(put.cpp_name.as_deref(), Some("put<long long>"));
    let make = method("make_i32");
    assert_eq!((make.receiver, &make.ret), (None, &I32));
    assert!(methods.iter().all(|m| !["get", "put", "make", "unnamed"].contains(&m.name.as_str())));

    let skipped: Vec<(&str, &str)> =
        h.skipped.iter().map(|s| (s.name.as_str(), s.reason.as_str())).collect();
    assert!(
        skipped.iter().any(|(n, r)| *n == "Bag::unnamed" && r.contains("member function template")),
        "{skipped:#?}"
    );
    assert!(skipped.iter().all(|(n, _)| !["Bag::get", "Bag::put", "Bag::make"].contains(n)));
    assert!(
        skipped.iter().any(|(n, r)| *n == "broken" && r.contains("member function template")),
        "{skipped:#?}"
    );
}

#[test]
fn a_derived_class_has_its_bases_members_and_converts_to_them() {
    // T-0018, spec §15.2 — a public base's public fields and methods are the derived
    // class's, its own hiding theirs; a name two bases give is C++'s ambiguity and is not
    // taken; an inherited field is placed where C++ put it in the derived class; one of a
    // `virtual` base is left out saying why; a private base gives nothing.
    let header = "namespace pr {
struct A { int a = 1; int x = 0; int get() const { return a; } int both() const { return 0; } };
struct B { int b = 2; int x = 0; int both() const { return 1; } };
struct C : A, B { int c = 3; int get() const { return c; } };
struct V { int v = 4; int seen() const { return v; } };
struct D : virtual V { int d = 5; };
struct E : private A { int e = 6; };
struct F : C { int f = 7; };
}
";
    let Some(h) = import_text("t0018", "probe.hpp", header) else { return };
    let class = |name: &str| {
        let d = h.decls.iter().find(|d| d.name == name).unwrap_or_else(|| panic!("{h:#?}"));
        let DeclKind::Struct { fields, methods, bases, .. } = &d.kind else {
            panic!("{:?}", d.kind)
        };
        let mut f: Vec<String> = fields.iter().map(|f| f.name.clone()).collect();
        let mut m: Vec<String> = methods.iter().map(|m| m.name.clone()).collect();
        f.sort();
        m.sort();
        (f, m, bases.clone(), d.cpp.clone())
    };
    let (fields, methods, bases, cpp) = class("C");
    // `x` and `both` are in both bases; `get` is `C`'s own, and `C` the constructor C++ gives it.
    assert_eq!(fields, ["a", "b", "c"]);
    assert_eq!(methods, ["C", "get"]);
    assert_eq!(bases, ["::pr::A", "::pr::B"]);
    // `b` is in the second base, after `A`'s two `int`s.
    let layout = &h.layouts[&cpp];
    let at = |n: &str| layout.fields.iter().find(|f| f.name == n).map(|f| f.offset_bits / 8);
    assert_eq!((at("a"), at("b"), at("c")), (Some(0), Some(8), Some(16)), "{layout:#?}");

    // A base's base is a base too, and what it gives comes with it.
    let (fields, _, bases, cpp) = class("F");
    assert_eq!(fields, ["a", "b", "c", "f"]);
    assert_eq!(bases, ["::pr::C", "::pr::A", "::pr::B"]);
    assert_eq!(
        h.layouts[&cpp].fields.iter().find(|f| f.name == "b").map(|f| f.offset_bits),
        Some(64)
    );

    // A `virtual` base makes it a class only a constructor makes, so the default one C++
    // gives it is imported too, as `D` (T-0367).
    let (fields, methods, bases, _) = class("D");
    assert_eq!(
        (fields, methods, bases),
        (vec!["d".to_owned()], vec!["D".to_owned(), "seen".to_owned()], vec!["::pr::V".to_owned()])
    );
    let skipped =
        h.skipped.iter().find(|s| s.name == "D.v").unwrap_or_else(|| panic!("{:#?}", h.skipped));
    assert!(skipped.reason.contains("`virtual` base"), "{}", skipped.reason);

    let (fields, methods, bases, _) = class("E");
    assert_eq!((fields, methods), (vec!["e".to_owned()], vec!["E".to_owned()]));
    assert!(bases.is_empty());
}

#[test]
fn a_c_header_has_no_operators_of_its_cplusplus_part() {
    // Box2D's `math_functions.h` gives `b2Vec2` its operators under `#ifdef __cplusplus`.
    // The header is C's, which C includes and in which there is no operator to call, so
    // `b2Vec2` stays a C struct, without them.
    let header = "typedef struct V { float x; float y; } V;
#ifdef __cplusplus
inline V operator+(V a, V b) { return V{a.x + b.x, a.y + b.y}; }
#endif
";
    let Some(h) = import_text("t0358_c", "probe.h", header) else { return };
    assert!(!h.cpp, "C reads it, so it is C's");
    let v = h.decls.iter().find(|d| d.name == "V").unwrap_or_else(|| panic!("{h:#?}"));
    let DeclKind::Struct { methods, .. } = &v.kind else { panic!("{:?}", v.kind) };
    assert!(methods.is_empty(), "{methods:#?}");
}

#[test]
fn a_member_using_a_type_the_import_lacks_is_left_out_with_its_reason() {
    // T-0354: a private nested class is not imported, so a public method or field using it
    // names nothing. Kept, such a method reached the C output as DZ0801; it goes, and says
    // why (T-0360).
    let header = "namespace pr {
class Buffer {
    struct Stats { int reads; int writes; };
public:
    Buffer();
    ~Buffer();
    int size() const;
    Stats stats() const;
    void reset(const Stats& s);
    Stats last;
    int count;
};
}
";
    let Some(h) = import_text("t0354", "probe.hpp", header) else { return };
    let d = h.decls.iter().find(|d| d.name == "Buffer").unwrap_or_else(|| panic!("{h:#?}"));
    let DeclKind::Struct { methods, fields, .. } = &d.kind else { panic!("{:?}", d.kind) };
    let names: Vec<&str> = methods.iter().map(|m| m.name.as_str()).collect();
    assert!(names.contains(&"size"), "{names:?}");
    assert!(!names.contains(&"stats") && !names.contains(&"reset"), "{names:?}");
    let fields: Vec<&str> = fields.iter().map(|f| f.name.as_str()).collect();
    assert_eq!(fields, ["count"]);
    for gone in ["Buffer::stats", "Buffer::reset", "Buffer.last"] {
        let s = h.skipped.iter().find(|s| s.name == gone);
        let s = s.unwrap_or_else(|| panic!("`{gone}` is not among the left out: {:#?}", h.skipped));
        assert!(s.reason.contains("Stats") && s.reason.contains("private"), "{s:?}");
    }
}

#[test]
fn a_pointer_to_a_standard_library_instance_is_a_handle_with_its_arguments() {
    // D-0150, spec §15.2: `std::vector<int>*` is `^mut lib::std::vector<i32>`, a handle for
    // the template with as many parameters as its instances are written with. One that
    // Dazzle would name as another, or written with more arguments, is left out saying why.
    let header = "#include <string>
#include <vector>
namespace pv {
using Ints = std::vector<int>;
std::vector<int>* ints();
int sum(const Ints* v);
std::vector<std::string>* words();
std::vector<long>* longs();
std::vector<long long>* longer();
std::vector<int, std::allocator<int>>* spelt_out();
}
";
    let Some(h) = import_text("stdinst", "probe.hpp", header) else { return };
    let ret = |name: &str| match &h
        .decls
        .iter()
        .find(|d| d.name == name)
        .unwrap_or_else(|| panic!("{name}: {:#?}", h.skipped))
        .kind
    {
        DeclKind::Fn { ret, .. } => ret.clone(),
        k => panic!("{k:?}"),
    };
    let CType::Ptr { mutable: true, pointee } = ret("ints") else { panic!("{:?}", ret("ints")) };
    let CType::Instance { template, args, .. } = *pointee else { panic!() };
    assert_eq!(template, "::std::vector");
    assert_eq!(args, [CType::Int(dz_cppimport::CInt { bits: 32, signed: true, varies: false })]);
    let CType::Ptr { pointee, .. } = ret("words") else { panic!() };
    let CType::Instance { args, .. } = *pointee else { panic!() };
    assert_eq!(args, [CType::Named("::std::string".into())]);
    // The handle is declared once, with one parameter.
    let vector = h.decls.iter().find(|d| d.cpp == "::std::vector").unwrap();
    assert!(
        matches!(vector.kind, DeclKind::Struct { opaque: true, type_params: 1, .. }),
        "{:?}",
        vector.kind
    );
    assert!(h.decls.iter().any(|d| d.name == "sum"), "through a typedef too: {:#?}", h.skipped);
    // `long` and `long long` are both 64 bits here, so the second is left out; and one
    // written with its allocator has two arguments where the others have one.
    let skipped = |name: &str| h.skipped.iter().find(|s| s.name == name).map(|s| s.reason.clone());
    if cfg!(target_pointer_width = "64") && !cfg!(windows) {
        assert!(h.decls.iter().any(|d| d.name == "longs"));
        assert!(
            skipped("longer").is_some_and(|r| r.contains("would name as it names")),
            "{:#?}",
            h.skipped
        );
    }
    assert!(skipped("spelt_out").is_some_and(|r| r.contains("type arguments")), "{:#?}", h.skipped);
}

#[test]
fn a_class_with_virtual_functions_has_a_forwarder_to_start_from() {
    // D-0148: a Dazzle struct does not inherit a C++ class, so the import keeps, for a class
    // with virtual functions, a C++ class implementing them that forwards each to a function
    // pointer, which DZ0541's help offers. Its bases' virtual functions are there too, an
    // override once.
    let header = "namespace lp {
class Base {
public:
    virtual ~Base() = default;
    virtual void tick(int dt) = 0;
    virtual int score() const { return 0; }
};
class Listener : public Base {
public:
    void tick(int dt) override {}
    virtual bool wanted(const char* name) const { return true; }
};
class Plain {
public:
    virtual ~Plain() = default;
    int x = 0;
};
}
";
    let Some(h) = import_text("forwarder", "probe.hpp", header) else { return };
    let f = h.forwarders.get("::lp::Listener").unwrap_or_else(|| panic!("{:#?}", h.forwarders));
    assert!(f.starts_with("class DzListener final : public lp::Listener {"), "{f}");
    assert!(f.contains("void (*tick_fn)(void* state, int) = nullptr;"), "{f}");
    assert!(f.contains("int score() const override { return score_fn(state); }"), "{f}");
    assert!(f.contains("bool wanted(const char* name) const override"), "{f}");
    assert_eq!(f.matches("void tick(int dt) override").count(), 1, "{f}");
    // A destructor is not forwarded, so a class with nothing else virtual has none.
    assert!(!h.forwarders.contains_key("::lp::Plain"));
}

#[test]
fn a_class_only_a_constructor_makes_is_marked_and_has_its_implicit_default_one() {
    // T-0367, spec §15.2 — a class with a virtual function, its own or a base's, a `virtual`
    // base, or a constructor it declares is no aggregate, and its layout says so, which is
    // what refuses a literal of it. One that declares no constructor has the default one
    // C++ gives it imported, where C++ gives one: not for an abstract class, nor for one
    // whose member cannot be made with no arguments, or that it cannot tell.
    let header = "namespace oc {
struct Plain { int x; };
class Poly { public: virtual int f() const { return x; } int x = 0; };
class More : public Poly { public: int y = 0; };
struct Made { Made(int a) : x(a) {} int x; };
struct Base { Base() {} int b = 0; };
struct OnBase : Base { int c = 0; };
struct VBase { int v = 0; };
struct Virt : virtual VBase { int w = 0; };
class NoDefault { public: NoDefault(int) {} };
class Holds { public: virtual void g() {} NoDefault n; };
class Fixed { public: virtual void g() {} const int k = 1; };
class Abstract { public: virtual void h() = 0; };
class Concrete : public Abstract { public: void h() override {} };
class Private { public: int get() const { return s; } private: int s = 1; };
struct HoldsPoly { Poly p; int n; };
struct HoldsNoDefault { NoDefault n; };
struct HoldsPlain { Plain p[2]; int n = 3; };
struct OnNoDefault : NoDefault { int m; };
}
";
    let Some(h) = import_text("t0367", "probe.hpp", header) else { return };
    let class = |name: &str| {
        let d = h.decls.iter().find(|d| d.name == name).unwrap_or_else(|| panic!("{h:#?}"));
        let DeclKind::Struct { methods, .. } = &d.kind else { panic!("{:?}", d.kind) };
        let ctors: Vec<usize> =
            methods.iter().filter(|m| m.is_ctor).map(|m| m.params.len()).collect();
        (h.layouts[&d.cpp].ctor_only, ctors)
    };
    // An aggregate is made by a literal, and C++ gives it nothing to import.
    assert_eq!(class("Plain"), (false, vec![]));
    // Made by the default constructor C++ gives it, which is imported as one taking nothing.
    assert_eq!(class("Poly"), (true, vec![0]));
    assert_eq!(class("More"), (true, vec![0]));
    assert_eq!(class("Virt"), (true, vec![0]));
    assert_eq!(class("Concrete"), (true, vec![0]));
    assert_eq!(class("OnBase"), (true, vec![0]));
    // Its own constructor is all it has.
    assert_eq!(class("Made"), (true, vec![1]));
    // C++ gives these none: an abstract class, and a member with no default constructor.
    assert_eq!(class("Abstract"), (true, vec![]));
    assert_eq!(class("Holds"), (true, vec![]));
    // A `const` member with an initialiser is made by it, so C++ gives this class its
    // default constructor (T-0400).
    assert_eq!(class("Fixed"), (true, vec![0]));
    // T-0375: a private member, and a member or base that only a constructor makes or that
    // has no default, make a class no aggregate a literal builds; a member that is a plain
    // aggregate does not, nor does a member's initialiser.
    assert_eq!(class("Private"), (true, vec![0]));
    assert_eq!(class("HoldsPoly"), (true, vec![0]));
    assert_eq!(class("HoldsNoDefault"), (true, vec![]));
    // It has the constructor C++ gives it all the same, which runs the initialiser (T-0981).
    assert_eq!(class("HoldsPlain"), (false, vec![0]));
    assert!(matches!(class("OnNoDefault"), (true, _)));
}

#[test]
fn a_class_is_moved_as_bytes_only_when_cpp_says_it_is_trivially_copyable() {
    // T-0377, D-0146 — a class is kept on the heap, and moved as the pointer to it, unless
    // C++ says it is trivially copyable: a copy or move constructor or assignment of its
    // own, a destructor, a vtable, or copy and move constructors all deleted, its own or a
    // base's or a member's, keep it there. A member that holds or points to such a class is
    // left out, saying why.
    let header = "namespace tc {
struct Plain { int x; float y; };
struct Inits { int cap = 16; };
struct Ctors { Ctors() {} Ctors(int) {} int x; };
struct Defaulted { Defaulted() = default; Defaulted(const Defaulted&) = default; int v; };
class SelfRef { public: SelfRef() : self(this) {} SelfRef(const SelfRef&) : self(this) {} const SelfRef* self; };
class Pinned { public: Pinned(); Pinned(const Pinned&) = delete; Pinned(Pinned&&) = delete; };
class NonCopyable { public: NonCopyable() = default; NonCopyable(const NonCopyable&) = delete; void operator=(const NonCopyable&) = delete; };
class Iface : public NonCopyable { public: int n; };
class Dtor { public: ~Dtor(); int v; };
class Virt { public: virtual int f() const { return 1; } };
struct Assign { Assign& operator=(const Assign&); int v; };
struct HoldsDtor { Dtor d; };
struct Points { Pinned* p; Plain* q; void (*f)(Virt*); int n; };
}
";
    let Some(h) = import_text("t0377", "probe.hpp", header) else { return };
    let decl =
        |name: &str| h.decls.iter().find(|d| d.name == name).unwrap_or_else(|| panic!("{h:#?}"));
    let boxed = |name: &str| h.layouts[&decl(name).cpp].boxed;
    for name in ["Plain", "Inits", "Ctors", "Defaulted"] {
        assert!(!boxed(name), "{name} is trivially copyable");
    }
    for name in ["SelfRef", "Pinned", "NonCopyable", "Iface", "Dtor", "Virt", "Assign", "HoldsDtor"]
    {
        assert!(boxed(name), "{name} is not trivially copyable");
    }
    let DeclKind::Struct { fields, .. } = &decl("Points").kind else { panic!() };
    let names: Vec<&str> = fields.iter().map(|f| f.name.as_str()).collect();
    assert_eq!(names, ["q", "n"]);
    for left in ["Points.p", "Points.f"] {
        assert!(h.skipped.iter().any(|s| s.name == left), "{left}: {:?}", h.skipped);
    }
}

/// T-1612: TCC on x86-64 Linux takes a struct as all integers or all floats, an array as integers,
/// and the system each half on its own, or in memory where a field is off its alignment.
#[test]
fn a_struct_tcc_passes_by_rules_of_its_own_is_known() {
    let otherwise = |name: &str, types: &str, function: &str| {
        let header = format!("#include <stdbool.h>\n{types}\n{function};\n");
        let h = import_text(&format!("t1612_{name}"), "probe.h", &header)?;
        Some(h.passed_otherwise_by_tcc().map(|(f, s)| (f.to_owned(), s.to_owned())))
    };
    let found = "typedef struct { bool has; double value; } Found;";
    let Some(first) = otherwise("mixed", found, "Found find(int n)") else { return };
    assert_eq!(first, Some(("find".to_owned(), "Found".to_owned())));
    let wrong = [
        ("param", found, "void put(Found f)"),
        ("alias", "struct F { int a, b; float c, d; };\ntypedef struct F G;", "void put(G f)"),
        ("later", "struct F { float a, b; int c; };", "struct F make(void)"),
        ("nested", "struct P { float x, y; };\nstruct F { struct P at; int c; };", "void f(struct F f)"),
        ("array", "struct F { float at[3]; int n; };", "void f(struct F f)"),
        ("only floats", "struct F { float at[4]; };", "void f(struct F f)"),
        ("one float", "struct P { float at[1]; };\nstruct F { struct P p; };", "void f(struct F f)"),
        ("called", found, "void each(void (*what)(Found f))"),
        ("kept", "typedef struct { bool has; double v; } Found;\nstruct Calls { void (*got)(Found f); };", "int n(void)"),
        ("packed", "#pragma pack(push, 1)\nstruct F { char a; int b; };\n#pragma pack(pop)", "void f(struct F f)"),
    ];
    for (name, types, function) in wrong {
        assert!(matches!(otherwise(name, types, function), Some(Some(_))), "{name}");
    }
    let right = [
        ("pointer", found, "void put(const Found *f)"),
        ("floats", "struct F { float x, y, z, w; };", "struct F f(struct F f)"),
        ("integers", "struct F { void *p; int n; };", "struct F f(struct F f)"),
        ("bytes", "struct F { char of[12]; };", "struct F f(struct F f)"),
        ("one half", "struct F { int n; float x; };", "struct F f(struct F f)"),
        ("both mixed", "struct F { int n; float x; float y; int m; };", "struct F f(struct F f)"),
        ("large", "struct F { bool has; double x, y; };", "struct F f(struct F f)"),
        ("bits", "struct F { unsigned a : 3; unsigned b : 7; int c; };", "struct F f(struct F f)"),
        ("not passed", found, "int n(void)"),
    ];
    for (name, types, function) in right {
        assert_eq!(otherwise(name, types, function), Some(None), "{name}");
    }
}

#[test]
fn members_and_layouts_say_what_c_must_respect() {
    // T-0376, T-0383, T-0384, T-0382, T-0368 — what the import reads of a class beyond its
    // fields' places: a reference member left out and the class made only by a constructor;
    // a packing to a byte, said by the C struct, and any other left out; a `const` member
    // read-only; a bit-field's width; and whether a class is made at its default by its
    // default constructor, and has one.
    let header = "namespace ml {
struct Ref { int& r; int tag; };
#pragma pack(push, 1)
struct Packed { char c; int i; };
#pragma pack(pop)
#pragma pack(push, 2)
struct Packed2 { char c; int i; };
#pragma pack(pop)
struct Plain { char c; int i; };
struct Const { const int k; int v; };
struct Bits { int s : 3; unsigned u : 4; };
struct Inits { int cap = 16; };
class Abstract { public: virtual int g() const = 0; };
class Dtor { public: ~Dtor(); int v; };
int global = 0;
struct Limits { const int k = 1; int used = 0; };
struct RefInit { int& r = global; };
struct ConstArrays { const int ks[2] = {1, 2}; };
struct ConstBits { const int bits : 3; int v = 0; };
struct ConstArrayBare { const int ks[2]; };
class NoDefault { public: explicit NoDefault(int v); };
struct HoldsInit { NoDefault n = NoDefault(1); };
struct HoldsBare { NoDefault n; };
}
";
    let Some(h) = import_text("t0376", "probe.hpp", header) else { return };
    let decl =
        |name: &str| h.decls.iter().find(|d| d.name == name).unwrap_or_else(|| panic!("{h:#?}"));
    let fields = |name: &str| match &decl(name).kind {
        DeclKind::Struct { fields, .. } => fields.clone(),
        k => panic!("{k:?}"),
    };
    let layout = |name: &str| h.layouts[&decl(name).cpp].clone();
    // The reference is not a field, and says why; its bytes stay in the class's size.
    let names: Vec<String> = fields("Ref").iter().map(|f| f.name.clone()).collect();
    assert_eq!(names, ["tag"]);
    assert!(h.skipped.iter().any(|s| s.name == "Ref.r"), "{:?}", h.skipped);
    assert!(layout("Ref").ctor_only && !layout("Ref").default_ctor);
    assert!(layout("Ref").fields.iter().all(|f| f.name != "r"));
    // Packed to a byte is imported packed; to two bytes, a handle, saying why.
    assert!(layout("Packed").packed && layout("Packed").size == 5);
    assert!(!layout("Plain").packed);
    assert!(matches!(decl("Packed2").kind, DeclKind::Struct { opaque: true, .. }));
    assert!(!h.layouts.contains_key(&decl("Packed2").cpp));
    assert!(h.skipped.iter().any(|s| s.name == "Packed2"), "{:?}", h.skipped);
    // A `const` member is read-only; the other is not.
    let c = fields("Const");
    assert!(c[0].read_only && !c[1].read_only, "{c:?}");
    // A bit-field's width.
    let b = fields("Bits");
    assert_eq!((b[0].width, b[1].width), (3, 4));
    // Made at its default by its default constructor where it is no POD; with none, it has
    // no default.
    assert!(!layout("Plain").constructs && layout("Plain").default_ctor);
    assert!(layout("Inits").constructs && layout("Inits").default_ctor);
    assert!(layout("Dtor").constructs && layout("Dtor").default_ctor);
    assert!(layout("Abstract").constructs && !layout("Abstract").default_ctor);
    assert!(!layout("Const").default_ctor);
    // A member with a default member initialiser is made by it, so a `const` member, a
    // reference, or a class with no default does not stop the implicit default constructor;
    // an array's lengths and a bit-field's width are not initialisers (T-0400).
    for made in ["Limits", "RefInit", "ConstArrays", "HoldsInit"] {
        assert!(layout(made).default_ctor, "{made} has C++'s implicit default");
    }
    for refused in ["ConstArrayBare", "ConstBits", "HoldsBare"] {
        assert!(!layout(refused).default_ctor, "{refused} has no default");
    }
}

/// A function-pointer typedef, as a loader names what it returns (spec §15.2, T-0094): an
/// alias of its `fn` type. A variadic one has no `fn` type and is left out.
#[test]
fn a_function_pointer_typedef_imports_as_its_fn_type() {
    let header =
        "typedef int (*AddProc)(int, int);\ntypedef void (*LogFn)(const char *fmt, ...);\n";
    let Some(h) = import_text("t0094", "procs.h", header) else { return };
    match &h.decl("AddProc").expect("AddProc was not imported").kind {
        DeclKind::TypeName { ty } => {
            assert_eq!(*ty, CType::Fn { params: vec![I32, I32], ret: Box::new(I32) })
        }
        other => panic!("{other:?}"),
    }
    assert!(h.decl("LogFn").is_none());
}

/// T-0922: only a define that a header mentions, itself or in what it includes, can change what
/// it says, so an import keeps which those are: SDL's `SDL_MAIN_HANDLED` says nothing of ImGui.
#[test]
fn an_import_keeps_the_defines_its_headers_mention() {
    let dir = std::env::temp_dir().join("dz_import_defines");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("config.h"), "#ifndef WIDE\n#define WIDE 0\n#endif\n").unwrap();
    let text = "#include \"config.h\"\n#if NARROW\nint narrow(void);\n#endif\nint wide(void);\n";
    std::fs::write(dir.join("lib.h"), text).unwrap();
    let dirs = [dir.clone()];
    let req = Request {
        headers: &["lib.h".to_owned()],
        include_dirs: &dirs,
        defines: &["WIDE=1", "UNKNOWN_TO_LIB", "NARROW=1"].map(str::to_owned),
        cpp_standard: "c++17",
        from_dir: &std::env::temp_dir(),
        instantiate: &[],
        cache: None,
        target: &[],
    };
    match import(&req) {
        Ok(h) => assert_eq!(h.defines, ["NARROW=1", "WIDE=1"]),
        Err(ImportError::Unavailable(e)) => eprintln!("skipping: libclang is not available: {e}"),
        Err(e) => panic!("lib.h did not import: {e:?}"),
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// The `const` of `const float m[4][4]` is its `float`'s, under both arrays (T-0968): nothing may
/// be written through the parameter, the field or the variable. Without it, all may.
#[test]
fn const_is_seen_through_every_array() {
    let header = "#pragma once
struct Grid { const int fixed[2][2]; int free[2][2]; };
extern \"C\" {
float sum(const float m[4][4]);
void clear(float m[4][4]);
}
";
    let Some(h) = import_text("t0968", "grids.hpp", header) else { return };
    let param = |name: &str| match &h.decl(name).unwrap().kind {
        DeclKind::Fn { params, .. } => params[0].ty.clone(),
        other => panic!("{other:?}"),
    };
    assert!(matches!(param("sum"), CType::Ref { mutable: false, .. }), "{:?}", param("sum"));
    assert!(matches!(param("clear"), CType::Ref { mutable: true, .. }), "{:?}", param("clear"));
}

/// An unnamed bit-field is room between two others and has no name to be told by (T-0981).
#[test]
fn an_unnamed_bit_field_is_no_field() {
    let header = "#pragma once\nstruct Bits { unsigned a : 3; unsigned : 3; unsigned b : 2; };\n";
    let Some(h) = import_text("t0981", "bits.h", header) else { return };
    let DeclKind::Struct { fields, .. } = &h.decl("Bits").unwrap().kind else { panic!() };
    let names: Vec<&str> = fields.iter().map(|f| f.name.as_str()).collect();
    assert_eq!(names, ["a", "b"]);
    assert!(!h.skipped.iter().any(|s| s.name.starts_with("Bits")), "{:?}", h.skipped);
}

/// A typedef of a number is a name for the number it is on the target, whatever typedefs it is
/// written with (spec §15.2, D-0239). A tag of the same name keeps it, before or after.
#[test]
fn a_typedef_of_a_number_is_a_name_for_it() {
    let header = "#pragma once
#include <stddef.h>
#include <stdint.h>
typedef unsigned int GLenum;
typedef long Long;
typedef ptrdiff_t GLsizeiptr;
typedef size_t Size;
typedef Size Count;
typedef int64_t Stamp;
typedef float Real;
typedef int Early;
enum Early { EARLY_A };
enum Late { LATE_A };
typedef int Late;
typedef void *Handle;
typedef struct Point { int x; } Dot;
";
    let Some(h) = import_text("t1134", "names.h", header) else { return };
    let number = |h: &dz_cppimport::Header, name: &str| match &h
        .decls
        .iter()
        .find(|d| d.qualified() == name)?
        .kind
    {
        DeclKind::TypeName { ty } => Some(ty.clone()),
        _ => None,
    };
    let named = |name: &str| number(&h, name);
    let int = |bits, signed| Some(CType::Int(CInt { bits, signed, varies: false }));
    assert_eq!(named("GLenum"), int(32, false));
    assert!(matches!(named("Long"), Some(CType::Int(CInt { signed: true, varies: true, .. }))));
    assert_eq!(named("GLsizeiptr"), Some(CType::Size { signed: true }));
    assert_eq!(named("Size"), Some(CType::Size { signed: false }));
    assert_eq!(named("Count"), Some(CType::Size { signed: false }));
    assert_eq!(named("Stamp"), int(64, true));
    assert_eq!(named("Real"), Some(CType::Float { bits: 32 }));
    for tag in ["Early", "Late"] {
        assert!(matches!(h.decl(tag).unwrap().kind, DeclKind::Enum { .. }), "{tag}");
        assert_eq!(h.decls.iter().filter(|d| d.name == tag).count(), 1, "{tag}");
    }
    assert!(h.decl("Handle").is_none());
    assert!(matches!(h.decl("Dot").unwrap().kind, DeclKind::Alias { .. }));
    // What the system's own headers name stays theirs.
    assert!(h.decl("size_t").is_none() && h.decl("int64_t").is_none());

    let cpp = "#pragma once\nnamespace n { using Index = unsigned short; }\n";
    let Some(h) = import_text("t1134_cpp", "names.hpp", cpp) else { return };
    assert_eq!(number(&h, "n::Index"), int(16, false));
}

#[test]
fn a_name_that_is_left_out_says_why() {
    // T-1186, spec §15.2: a typedef of what has no name here, and a macro with parameters.
    let Some(h) = import_text(
        "left_out_says_why",
        "left.h",
        "#pragma once\n#include <stddef.h>\n\
         typedef wchar_t wide;\ntypedef int *IntP;\ntypedef float vec3[3];\n\
         typedef void (*VarCb)(const char *, ...);\ntypedef int whole;\n\
         #define SQ(x) ((x) * (x))\n#define twice(x) twice(x)\nint (twice)(int a);\n\
         #define AGAIN(x) x\n#undef AGAIN\n#define AGAIN 4\n\
         struct U { int n; enum { UA, UB } state; int data[]; };\n",
    ) else {
        return;
    };
    let why = |name: &str| {
        let s = h.skipped.iter().find(|s| s.name == name);
        s.unwrap_or_else(|| panic!("`{name}` is not among the left out: {:#?}", h.skipped))
            .reason
            .clone()
    };
    assert!(why("wide").contains("`wchar_t`"), "{}", why("wide"));
    assert!(why("IntP").contains("`int *`"), "{}", why("IntP"));
    assert!(why("vec3").contains("`float[3]`") || why("vec3").contains("`float [3]`"));
    assert!(why("VarCb").contains("no type for"));
    assert!(why("SQ").contains("macro that takes arguments"));
    assert_eq!(why("U.state"), "its type is an `enum` with no name");
    assert!(why("U.data").contains("length"));
    // Imported after all, so not left out.
    for name in ["twice", "AGAIN", "whole"] {
        assert!(h.decls.iter().any(|d| d.name == name), "{name}");
        assert!(h.skipped.iter().all(|s| s.name != name), "{:#?}", h.skipped);
    }
}

#[test]
fn a_header_only_c_reads_is_c_whatever_its_parameters() {
    // T-1198: `restrict` and `_Bool` are C's alone, and an array parameter is a reference here.
    for own in ["_Bool yes(_Bool b);", "int len(const char *restrict s);"] {
        let text = format!("#pragma once\n{own}\nvoid at(float to[3]);\n");
        let Some(h) = import_text("only_c_reads", "onlyc.h", &text) else { return };
        assert!(h.decls.iter().any(|d| d.name == "at"), "{:#?}", h.skipped);
        assert!(!h.cpp, "{own}");
    }
    let Some(h) = import_text("cpp_reads", "cpps.h", "#pragma once\nvoid at(float &to);\n") else {
        return;
    };
    assert!(h.cpp);
}

#[test]
fn a_type_and_a_function_of_one_name_are_both_imported() {
    // T-1191: C keeps the two apart, whichever comes first.
    let text = "#pragma once\nstruct info { int size; };\nint info(struct info i);\n\
                int late(int n);\nstruct late { int n; };\n";
    let Some(h) = import_text("type_and_fn", "both.h", text) else { return };
    let mut h = dz_cppimport::Header::clone(&h);
    for name in ["info", "late"] {
        let kinds = h.decls.iter().filter(|d| d.name == name).map(|d| d.kind.is_type());
        let mut kinds: Vec<bool> = kinds.collect();
        kinds.sort();
        assert_eq!(kinds, [false, true], "{name}: {:#?}", h.skipped);
    }
    let named = |h: &dz_cppimport::Header, name: &str, ty: bool| {
        h.decls.iter().any(|d| d.name == name && d.kind.is_type() == ty)
    };
    // The plain name is the function's, as in C.
    assert!(h.rename("info", "get"));
    assert!(named(&h, "get", false) && named(&h, "info", true));
    assert!(h.rename("struct late", "Late"));
    assert!(named(&h, "late", false) && named(&h, "Late", true));
    assert!(!h.rename("union info", "x") && !h.rename("struct late", "x"));
    // With one of them left, either way of naming it does.
    assert!(h.rename("info", "Info") && named(&h, "Info", true));
}

/// C leaves it to each system whether a plain `char` has a sign, and ARM Linux gives it none. It is `i8` on
/// each (D-0286).
#[test]
fn a_char_has_a_sign_on_every_system() {
    let dir = std::env::temp_dir().join(format!("dz_import_char_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("text.h"), "char *shout(char *text);\nstruct Key { char c; };\n")
        .unwrap();
    let byte = CType::Int(CInt { bits: 8, signed: true, varies: false });
    for target in
        ["aarch64-unknown-linux-gnu", "armv7-unknown-linux-gnueabihf", "x86_64-unknown-linux-gnu"]
    {
        let req = Request {
            headers: &["text.h".to_owned()],
            include_dirs: std::slice::from_ref(&dir),
            defines: &[],
            cpp_standard: "c++17",
            from_dir: &dir,
            instantiate: &[],
            cache: None,
            target: &[format!("--target={target}")],
        };
        let h = match import(&req) {
            Ok(h) => h,
            Err(ImportError::Unavailable(e)) => {
                eprintln!("skipping: libclang is not available: {e}");
                return;
            }
            Err(e) => panic!("{target}: {e:?}"),
        };
        match &h.decl("shout").unwrap().kind {
            DeclKind::Fn { params, .. } => {
                let text = CType::Ptr { mutable: true, pointee: Box::new(byte.clone()) };
                assert_eq!(params[0].ty, text, "{target}");
            }
            other => panic!("{other:?}"),
        }
        match &h.decl("Key").unwrap().kind {
            DeclKind::Struct { fields, .. } => assert_eq!(fields[0].ty, byte, "{target}"),
            other => panic!("{other:?}"),
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}
