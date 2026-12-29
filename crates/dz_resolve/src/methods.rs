//! `impl World { … }`: a struct's methods written outside its body, in any file of the
//! module that declares it (spec §7.3, D-0139).
//!
//! Before names are resolved, each block's methods are copied into the struct's body, each
//! marked with the file it was written in ([`Member::file`]). Everything after this sees
//! one list of the struct's methods, in one order: its body's, then each block's, file by
//! file. The block stays where it is written, and is what the resolver walks (in its own
//! file, through that file's imports), the formatter formats and the editor outlines; a
//! phase that walks the struct's body skips the copies where the file matters.
//!
//! A pure function of the parsed files, as every phase is (invariant 3).

use std::collections::HashMap;

use dz_ast::*;
use dz_diag::{codes, Diagnostic, Diagnostics};
use dz_project::ModuleId;
use dz_span::FileId;

use crate::ParsedFile;

/// A declaration of the module, by name: where a struct or an enum is, or what else the name is.
enum Declared {
    Type { file: usize, item: usize, params: Vec<String> },
    Other(&'static str),
}

/// Copy every `impl World { … }` block's methods into its struct, and refuse a block that
/// names no struct of its module, holds more than methods, or does not repeat the struct's
/// type parameters.
pub fn join_methods(files: &mut HashMap<ModuleId, Vec<ParsedFile>>, diags: &mut Diagnostics) {
    for parsed in files.values_mut() {
        join_module(parsed, diags);
    }
}

fn join_module(parsed: &mut [ParsedFile], diags: &mut Diagnostics) {
    if !parsed.iter().any(|pf| pf.ast.items.iter().any(is_block)) {
        return;
    }
    let mut declared: HashMap<String, Declared> = HashMap::new();
    for (f, pf) in parsed.iter().enumerate() {
        for (i, item) in pf.ast.items.iter().enumerate() {
            let entry = match &item.kind {
                ItemKind::Struct(s) => (
                    s.name.name.clone(),
                    Declared::Type {
                        file: f,
                        item: i,
                        params: s.generics.params.iter().map(|p| p.name.name.clone()).collect(),
                    },
                ),
                ItemKind::Union(u) => (u.name.name.clone(), Declared::Other("a union")),
                ItemKind::Enum(e) => {
                    (e.name.name.clone(), Declared::Type { file: f, item: i, params: Vec::new() })
                }
                ItemKind::Trait(t) => (t.name.name.clone(), Declared::Other("a trait")),
                _ => continue,
            };
            declared.entry(entry.0).or_insert(entry.1);
        }
    }

    // What each struct gains, in the order the blocks are written: file by file.
    let mut gained: Vec<((usize, usize), Vec<Member>)> = Vec::new();
    for pf in parsed.iter() {
        for item in &pf.ast.items {
            let ItemKind::Impl(block) = &item.kind else { continue };
            if !block.inherent {
                continue;
            }
            let Some((at, params)) = target(block, &declared, pf.file, diags) else { continue };
            if !same_parameters(block, params) {
                refuse_parameters(block, params, &target_name(block), pf.file, diags);
                continue;
            }
            let is_enum = matches!(parsed[at.0].ast.items[at.1].kind, ItemKind::Enum(_));
            let methods = members(block, is_enum, pf.file, diags);
            match gained.iter_mut().find(|(t, _)| *t == at) {
                Some((_, all)) => all.extend(methods),
                None => gained.push((at, methods)),
            }
        }
    }
    for ((f, i), methods) in gained {
        let ast = std::sync::Arc::make_mut(&mut parsed[f].ast);
        match &mut ast.items[i].kind {
            ItemKind::Struct(s) => s.members.extend(methods),
            ItemKind::Enum(e) => e.methods.extend(methods),
            _ => {}
        }
    }
}

fn is_block(item: &Item) -> bool {
    matches!(&item.kind, ItemKind::Impl(i) if i.inherent)
}

fn target_name(block: &ImplDecl) -> String {
    match &block.self_ty.kind {
        TypeKind::Path(p) => {
            p.segments.iter().map(|s| s.name.name.as_str()).collect::<Vec<_>>().join("::")
        }
        _ => String::new(),
    }
}

/// The struct or enum a block adds to, and its type parameters' names; `None`, reported, when the
/// block names something else.
fn target<'d>(
    block: &ImplDecl,
    declared: &'d HashMap<String, Declared>,
    file: FileId,
    diags: &mut Diagnostics,
) -> Option<((usize, usize), &'d [String])> {
    let TypeKind::Path(path) = &block.self_ty.kind else { return None };
    let name = target_name(block);
    let one = path.segments.len() == 1;
    match one.then(|| declared.get(&name)).flatten() {
        Some(Declared::Type { file: f, item: i, params }) => Some(((*f, *i), params)),
        Some(Declared::Other(what)) => {
            // What each may be given methods by: only a union's body holds any (spec §7.3).
            let help = match *what {
                "a trait" => "a trait's methods are declared in its own body, where a default \
                              has its body too (spec §7.6)"
                    .to_owned(),
                _ => "write its methods in its own body: an `impl` with no trait adds to a struct \
                      or an enum of the same module (spec §7.3)"
                    .to_owned(),
            };
            diags.push(
                Diagnostic::error(
                    codes::IMPL_BLOCK_NOT_A_STRUCT,
                    format!(
                        "`{name}` is {what}, and only a struct's or an enum's methods are written in \
                         an `impl` block"
                    ),
                )
                .at(file, block.self_ty.span, format!("{what}, not a struct or an enum"))
                .with_help(help),
            );
            None
        }
        None => {
            diags.push(
                Diagnostic::error(
                    codes::IMPL_BLOCK_OTHER_MODULE,
                    format!("`impl {name} {{ … }}` names no struct or enum this module declares"),
                )
                .at(file, block.self_ty.span, "not a type of this module")
                .with_help(
                    "a type's methods are written in its own module, a struct's in its body or in \
                     an `impl` block and an enum's in an `impl` block, so the type is read in one place; another module adds \
                     methods to a type through a trait, `impl Trait for Type { … }`, or names \
                     the trait it meant with `impl Trait for {name}` (spec §7.3, §7.6)",
                ),
            );
            None
        }
    }
}

/// `impl<T> Grid<T> { … }` for `struct Grid<T>`: the struct's parameters, by the same names
/// and in the same order, with no bounds or defaults of their own, which are the struct's.
fn same_parameters(block: &ImplDecl, params: &[String]) -> bool {
    let TypeKind::Path(path) = &block.self_ty.kind else { return false };
    let Some(segment) = path.segments.last() else { return false };
    let declared: Vec<&str> = block.generics.params.iter().map(|p| p.name.name.as_str()).collect();
    let plain = block.generics.params.iter().all(|p| {
        p.bounds.is_empty() && p.default.is_none() && !p.is_view && !p.is_ref && !p.is_pack
    });
    let named: Vec<Option<&str>> = segment
        .generics
        .iter()
        .map(|t| match &t.kind {
            TypeKind::Path(p) if p.segments.len() == 1 && p.segments[0].generics.is_empty() => {
                Some(p.segments[0].name.name.as_str())
            }
            _ => None,
        })
        .collect();
    plain
        && declared.len() == params.len()
        && declared.iter().zip(params).all(|(a, b)| a == b)
        && named.len() == params.len()
        && named.iter().zip(params).all(|(a, b)| *a == Some(b.as_str()))
}

fn refuse_parameters(
    block: &ImplDecl,
    params: &[String],
    name: &str,
    file: FileId,
    diags: &mut Diagnostics,
) {
    let wanted = if params.is_empty() {
        format!("impl {name} {{ … }}")
    } else {
        let list = params.join(", ");
        format!("impl<{list}> {name}<{list}> {{ … }}")
    };
    diags.push(
        Diagnostic::error(
            codes::IMPL_BLOCK_PARAMETERS,
            match params.is_empty() {
                true => format!("`{name}` has no type parameters: write `{wanted}`"),
                false => format!(
                    "an `impl` block for `{name}` must repeat its type parameters: `{wanted}`"
                ),
            },
        )
        .at(file, block.self_ty.span, "not the type's own parameters")
        .with_help(
            "the block's methods are the type's own, so they are generic over the type's \
             parameters, by the same names and in the same order; their bounds are the ones the \
             type declares, and a method generic over more says so itself, `fn map<U>(…)` \
             (spec §7.3, §8.1)",
        ),
    );
}

/// The block's methods, each marked with `file`; anything else in it is refused.
fn members(block: &ImplDecl, is_enum: bool, file: FileId, diags: &mut Diagnostics) -> Vec<Member> {
    let mut out = Vec::new();
    for m in &block.items {
        let refused = match &m.kind {
            MemberKind::Fn(f) if f.dispatch == Dispatch::Static => None,
            MemberKind::CfgIf(_) | MemberKind::Error => None,
            MemberKind::Fn(f) => Some((
                f.name.span,
                if f.dispatch == Dispatch::Virtual {
                    "a `virtual` method"
                } else {
                    "an `override`"
                },
            )),
            MemberKind::Field(f) => Some((f.name.span, "a field")),
            MemberKind::Ctor(f) => Some((f.name.span, "a constructor")),
            MemberKind::Tie(t) => Some((t.span, "a tie")),
            MemberKind::Const(c) => Some((c.span, "a constant")),
            MemberKind::TypeAlias { name, .. } => Some((name.span, "an associated type")),
        };
        match refused {
            None => {
                if !matches!(m.kind, MemberKind::Error) {
                    out.push(Member { file: Some(file), ..m.clone() });
                }
            }
            // An enum is its variants and has no other body for these to go in.
            Some((span, what)) if is_enum => diags.push(
                Diagnostic::error(
                    codes::IMPL_BLOCK_MEMBER,
                    format!("{what} is not written in an enum's `impl` block"),
                )
                .at(file, span, format!("{what} of an enum"))
                .with_help(
                    "an enum's `impl` block holds plain methods and associated functions; a constant \
                     is declared beside the enum (spec §7.3, §7.4)",
                ),
            ),
            Some((span, what)) => diags.push(
                Diagnostic::error(
                    codes::IMPL_BLOCK_MEMBER,
                    format!("{what} is written in the struct's body, not in an `impl` block"),
                )
                .at(file, span, format!("{what} in an `impl` block"))
                .with_help(
                    "an `impl` block holds a struct's plain methods and associated functions; \
                     its fields, ties, constructors, constants and its `virtual` and `override` \
                     methods shape what the type is, and are read in its body (spec §7.3)",
                ),
            ),
        }
    }
    out
}
