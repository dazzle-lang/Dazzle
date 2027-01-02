//! The values of a test's parameters (spec §17.3, T-1636): which types `dz test` can make one of, and
//! the Dazzle it adds to the program for it.
//!
//! What is added is text, analysed with the program as if it were written at the end of the file the
//! test is in: a function for each type, and a test with no parameters that calls the one written with
//! a value of each, many times. So a value is made as the program itself would make it, by a literal or
//! a constructor, and everything that holds for the program's own code holds for it.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use dz_ast::{FnDecl, Item, ItemKind};
use dz_diag::codes;
use dz_project::{ModuleId, Workspace};
use dz_resolve::{ParsedFile, Resolution, SymbolId, SymbolKind};
use dz_span::FileId;

use crate::ty::Ty;
use crate::{Ctx, FnSig, ItemSig, StructSig, TypeTable, VariantSig, Vis};

/// What the test that calls one with parameters is named: this, and the name of that one.
pub const PREFIX: &str = "dz_values_of_";

/// The types that are in each module with such a test.
const HELPER: &str = include_str!("test_values.dz");

/// The longest array that is made: each element is a number at least, kept and written for each run.
const LONGEST: u64 = 4096;

/// Why no value is made of a type.
struct Cannot {
    /// Where in it the reason is, `file` or `saves[*].file`: empty where it is the type itself.
    at: String,
    why: String,
}

impl Cannot {
    fn because(why: impl Into<String>) -> Cannot {
        Cannot { at: String::new(), why: why.into() }
    }

    fn within(mut self, field: &str) -> Cannot {
        self.at = match self.at.as_str() {
            "" => field.to_owned(),
            rest if rest.starts_with('[') => format!("{field}{rest}"),
            rest => format!("{field}.{rest}"),
        };
        self
    }
}

type Made = Result<String, Cannot>;

/// Writes the functions that make values, for the code of one file.
struct Makers<'a> {
    table: &'a TypeTable,
    res: &'a Resolution,
    module: ModuleId,
    file: FileId,
    /// Each type with a function of its own, and the call of it.
    calls: Vec<(Ty, String)>,
    /// Told from those of the module's other files.
    nth_file: usize,
    text: String,
}

impl Makers<'_> {
    fn shown(&self, t: &Ty) -> String {
        crate::type_name_in_file(self.res, self.file, t)
    }

    /// `std`'s struct of this name.
    fn is_std(&self, sym: SymbolId, name: &str) -> bool {
        self.res.lookup(self.res.prelude, name) == Some(sym)
    }

    /// The call that makes a `t`, and writes the function it calls the first time.
    fn value(&mut self, t: &Ty) -> Made {
        let known = match t {
            Ty::Bool => "bool",
            Ty::Char => "char",
            Ty::Int(i) => i.name(),
            Ty::Float(f) => f.name(),
            // One that a literal is: what it is made for may keep it.
            Ty::Str | Ty::ConstStr => "const_text",
            Ty::Named { sym, .. } if self.is_std(*sym, "String") => "text",
            _ => "",
        };
        if !known.is_empty() {
            return Ok(format!("v.make_{known}()"));
        }
        if let Some((_, call)) = self.calls.iter().find(|(known, _)| known == t) {
            return Ok(call.clone());
        }
        let name = format!("dz_make_{}_{}", self.nth_file, self.calls.len());
        let call = format!("{name}(v)");
        self.calls.push((t.clone(), call.clone()));
        let body = self.body(t)?;
        let shown = self.shown(t);
        let _ =
            writeln!(self.text, "\nfn {name}(v: &mut DzValues) -> {shown} kills v {{\n{body}}}");
        Ok(call)
    }

    /// The statements that make a `t` and return it, and say how a program writes it.
    fn body(&mut self, t: &Ty) -> Made {
        let mut out = String::new();
        match t {
            Ty::Optional(inner) => {
                let made = self.value(inner)?;
                out.push_str("    if v.one_of(2) == 0 {\n        v.say(\"none\")\n");
                let _ = writeln!(out, "        return none\n    }}\n    return {made}");
            }
            Ty::Tuple(parts) => {
                out.push_str("    v.say(\"(\")\n");
                let mut names = Vec::new();
                for (i, part) in parts.iter().enumerate() {
                    let made = self.value(part).map_err(|c| c.within(&i.to_string()))?;
                    if i > 0 {
                        out.push_str("    v.say(\", \")\n");
                    }
                    let _ = writeln!(out, "    let f{i} = {made}");
                    names.push(format!("f{i}"));
                }
                let _ = writeln!(out, "    v.say(\")\")\n    return ({})", names.join(", "));
            }
            Ty::Array { len, elem } => {
                if *len > LONGEST {
                    return Err(Cannot::because(format!(
                        "an array of more than {LONGEST}, `{}`",
                        self.shown(t)
                    )));
                }
                let made = self.value(elem).map_err(|c| c.within("[*]"))?;
                let shown = self.shown(t);
                out.push_str("    v.say(\"[\")\n");
                if self.table.missing_default(self.res, elem, self.module, None).is_none() {
                    let _ = write!(
                        out,
                        "    let mut all: {shown}\n    for i in 0..{len} {{\n        \
                         if i > 0 {{\n            v.say(\", \")\n        }}\n        \
                         all[i] = {made}\n    }}\n    v.say(\"]\")\n    return all\n"
                    );
                } else {
                    let mut names = Vec::new();
                    for i in 0..*len {
                        if i > 0 {
                            out.push_str("    v.say(\", \")\n");
                        }
                        let _ = writeln!(out, "    let f{i} = {made}");
                        names.push(format!("f{i}"));
                    }
                    let _ = writeln!(out, "    v.say(\"]\")\n    return [{}]", names.join(", "));
                }
            }
            Ty::Named { sym, args } if self.is_std(*sym, "List") => {
                let made = self.value(&args[0]).map_err(|c| c.within("[*]"))?;
                let shown = self.shown(t);
                let _ = write!(
                    out,
                    "    let n = v.list(20)\n    let mut all: {shown}\n    v.say(\"[\")\n    \
                     for i in 0..n {{\n        if i > 0 {{\n            v.say(\", \")\n        }}\n        \
                     v.item()\n        all.push({made})\n    }}\n    v.say(\"]\")\n    \
                     v.end_list()\n    return all\n"
                );
            }
            Ty::Named { sym, args } => {
                self.reachable(t, *sym)?;
                match self.table.get(*sym) {
                    Some(ItemSig::Struct(s)) => {
                        self.a_struct(t, *sym, args, &s.clone(), &mut out)?
                    }
                    Some(ItemSig::Union { variants, .. }) => {
                        self.a_union(t, *sym, args, &variants.clone(), &mut out)?;
                    }
                    Some(ItemSig::Enum { variants, flags, .. }) => {
                        let names: Vec<String> = variants.iter().map(|v| v.name.clone()).collect();
                        self.an_enum(t, &names, *flags, &mut out)?;
                    }
                    _ => return Err(self.no(t)),
                }
            }
            _ => return Err(self.no(t)),
        }
        Ok(out)
    }

    /// What is said of a type that has no value to make: a pointer, a function, `Rc`.
    fn no(&self, t: &Ty) -> Cannot {
        let article = |s: &str| {
            let vowel = s.chars().find(|c| c.is_alphabetic()).is_some_and(|c| "AEIOU".contains(c));
            if vowel {
                "an"
            } else {
                "a"
            }
        };
        match t {
            Ty::Ref { .. } | Ty::Slice { .. } | Ty::ConstSlice(_) => {
                Cannot::because(format!("a reference, `{}`", self.shown(t)))
            }
            Ty::Ptr { .. } | Ty::OwnPtr { .. } | Ty::CStr | Ty::ConstCStr | Ty::RawCStr => {
                Cannot::because(format!("a pointer, `{}`", self.shown(t)))
            }
            Ty::Fn { .. } => Cannot::because(format!("a function, `{}`", self.shown(t))),
            _ => {
                let shown = crate::type_name(self.res, t);
                Cannot::because(format!("{} `{shown}`", article(&shown)))
            }
        }
    }

    /// Whether the file can write the type's name.
    fn reachable(&self, t: &Ty, sym: SymbolId) -> Result<(), Cannot> {
        let s = self.res.symbol(sym);
        let own = s.module == self.module;
        let known = own || self.res.module_spelling(self.file, s.module).is_some();
        if known && (own || s.vis == Vis::Public) {
            return Ok(());
        }
        let shown = crate::type_name(self.res, t);
        Err(Cannot::because(format!("`{shown}`, whose name this file cannot write")))
    }

    fn a_struct(
        &mut self,
        t: &Ty,
        sym: SymbolId,
        args: &[Ty],
        s: &StructSig,
        out: &mut String,
    ) -> Result<(), Cannot> {
        let of_cpp = s.opaque || s.is_union || s.cpp_owned || s.ctor_only || s.no_default;
        // `std`'s own are handles and collections, `File` and `Rc`, but for those that are plain values,
        // `Vec2`: what makes one of another says nothing of the program that is tested.
        let of_std = self.res.symbol(sym).module == self.res.prelude
            && (!s.ctors.is_empty() || s.fields.iter().any(|f| f.vis != Vis::Public));
        if of_cpp || of_std || self.table.abstract_method(sym).is_some() {
            return Err(self.no(t));
        }
        let has_ctor =
            |sym: SymbolId| self.table.struct_sig(sym).is_some_and(|s| !s.ctors.is_empty());
        if self.table.with_bases(sym).iter().any(|s| has_ctor(*s)) {
            return self.by_constructor(t, sym, args, s, out);
        }
        let shown = self.shown(t);
        let types = self.table.field_types(sym, args, &s.fields);
        let mut given = Vec::new();
        for (i, (f, ty)) in s.fields.iter().zip(&types).enumerate() {
            if !self.sees(f.declared_in.unwrap_or(sym), f.vis) || f.in_union || f.bitfield {
                // Left to its default, as a literal written here leaves it.
                let default = f.has_default
                    || self.table.missing_default(self.res, ty, self.module, None).is_none();
                if default {
                    continue;
                }
                return Err(Cannot::because("private, with no default, so a test cannot write it")
                    .within(&f.name));
            }
            let made = self.value(ty).map_err(|c| c.within(&f.name))?;
            let comma = if given.is_empty() { "" } else { ", " };
            let open = if given.is_empty() { format!("{shown}{{ ") } else { String::new() };
            let _ = writeln!(out, "    v.say(\"{open}{comma}{}: \")", f.name);
            let _ = writeln!(out, "    let f{i} = {made}");
            given.push(format!("{}: f{i}", f.name));
        }
        if given.is_empty() {
            let _ = writeln!(out, "    v.say(\"{shown}{{}}\")\n    return {shown}{{}}");
        } else {
            let _ =
                writeln!(out, "    v.say(\" }}\")\n    return {shown}{{ {} }}", given.join(", "));
        }
        Ok(())
    }

    /// Whether the code of the file, outside any type, sees a member of `owner`.
    fn sees(&self, owner: SymbolId, vis: Vis) -> bool {
        match vis {
            Vis::Public => true,
            Vis::Module => self.res.symbol(owner).module == self.module,
            Vis::Private | Vis::Protected => false,
        }
    }

    /// By each constructor the test may call, in turn: what it keeps of its arguments' rule is then
    /// true of every value.
    fn by_constructor(
        &mut self,
        t: &Ty,
        sym: SymbolId,
        args: &[Ty],
        s: &StructSig,
        out: &mut String,
    ) -> Result<(), Cannot> {
        let shown = self.shown(t);
        let callable = |c: &&FnSig| {
            self.sees(sym, c.vis) && c.variadic.is_none() && !c.is_unsafe && c.generics.is_empty()
        };
        let ctors: Vec<FnSig> = s.ctors.iter().filter(callable).cloned().collect();
        let mut ways = Vec::new();
        let mut in_the_way = None;
        for c in &ctors {
            let mut way = format!("v.say(\"{shown}(\")\n");
            let mut names = Vec::new();
            let mut wrong = None;
            for (i, p) in c.params.iter().enumerate() {
                let ty = self.table.subst(&p.ty, &self.table.param_map(sym, args));
                match self.value(&ty) {
                    Ok(made) => {
                        if i > 0 {
                            way.push_str("v.say(\", \")\n");
                        }
                        let _ = writeln!(way, "let f{i} = {made}");
                        names.push(format!("f{i}"));
                    }
                    Err(e) => {
                        wrong = Some(e.within(&p.name));
                        break;
                    }
                }
            }
            match wrong {
                Some(w) => in_the_way = in_the_way.or(Some(w)),
                None => {
                    let _ = writeln!(
                        way,
                        "v.say(\")\")\nv.making()\nreturn {shown}({})",
                        names.join(", ")
                    );
                    ways.push(way);
                }
            }
        }
        if ways.is_empty() {
            return Err(in_the_way.unwrap_or_else(|| {
                let shown = crate::type_name(self.res, t);
                Cannot::because(format!("`{shown}`, with no constructor a test may call"))
            }));
        }
        one_of(&ways, out);
        Ok(())
    }

    fn a_union(
        &mut self,
        t: &Ty,
        sym: SymbolId,
        args: &[Ty],
        variants: &[VariantSig],
        out: &mut String,
    ) -> Result<(), Cannot> {
        let shown = self.shown(t);
        let mut ways = Vec::new();
        for v in variants {
            let of = format!("{shown}::{}", v.name);
            let mut way = String::new();
            let types = self.table.payload_types(sym, args, v);
            if v.carries.is_some() {
                let made = self.value(&types[0]).map_err(|c| c.within(&v.name))?;
                let _ = write!(
                    way,
                    "v.say(\"{of}(\")\nlet held = {made}\nv.say(\")\")\nreturn {of}(held)\n"
                );
            } else if v.fields.is_empty() {
                let _ = writeln!(way, "v.say(\"{of}\")\nreturn {of}");
            } else {
                let _ = writeln!(way, "v.say(\"{of}{{ \")");
                let mut given = Vec::new();
                for (i, (f, ty)) in v.fields.iter().zip(&types).enumerate() {
                    let made =
                        self.value(ty).map_err(|c| c.within(&format!("{}.{}", v.name, f.name)))?;
                    let comma = if i == 0 { "" } else { ", " };
                    let _ = writeln!(way, "v.say(\"{comma}{}: \")\nlet f{i} = {made}", f.name);
                    given.push(format!("{}: f{i}", f.name));
                }
                let _ = writeln!(way, "v.say(\" }}\")\nreturn {of}{{ {} }}", given.join(", "));
            }
            ways.push(way);
        }
        if ways.is_empty() {
            return Err(self.no(t));
        }
        one_of(&ways, out);
        Ok(())
    }

    fn an_enum(
        &mut self,
        t: &Ty,
        variants: &[String],
        flags: bool,
        out: &mut String,
    ) -> Result<(), Cannot> {
        let shown = self.shown(t);
        if flags {
            let _ = write!(out, "    let mut all: {shown} = .{{}}\n    let mut n = 0\n");
            out.push_str("    v.say(\".{\")\n");
            for name in variants {
                let _ = write!(
                    out,
                    "    if v.one_of(2) == 1 {{\n        v.say(if n > 0 {{ \", .{name}\" }} else {{ \" .{name}\" }})\n        \
                     all.insert({shown}::{name})\n        n += 1\n    }}\n"
                );
            }
            out.push_str("    v.say(if n > 0 { \" }\" } else { \"}\" })\n    return all\n");
            return Ok(());
        }
        if variants.is_empty() {
            return Err(self.no(t));
        }
        let ways: Vec<String> = variants
            .iter()
            .map(|n| format!("v.say(\"{shown}::{n}\")\nreturn {shown}::{n}\n"))
            .collect();
        one_of(&ways, out);
        Ok(())
    }

    /// A parameter: what makes its value, kept in `a<i>`, and what the test is given.
    fn argument(&mut self, i: usize, ty: &Ty) -> Result<(String, String), Cannot> {
        let list = |elem: &Ty| {
            let list = self.res.lookup(self.res.prelude, "List");
            list.map(|sym| Ty::Named { sym, args: vec![elem.clone()] })
        };
        match ty {
            Ty::Str => Ok(("v.make_text()".to_owned(), format!("&a{i}"))),
            Ty::Ref { mutable, inner } => {
                let made = self.value(inner)?;
                Ok((made, format!("&{}a{i}", if *mutable { "mut " } else { "" })))
            }
            Ty::Slice { mutable, elem } => {
                let Some(list) = list(elem) else { return Err(self.no(ty)) };
                let made = self.value(&list)?;
                Ok((made, format!("&{}a{i}[..]", if *mutable { "mut " } else { "" })))
            }
            _ => Ok((self.value(ty)?, format!("a{i}"))),
        }
    }
}

/// One of several ways, each ending in a `return`: the first is the simplest.
fn one_of(ways: &[String], out: &mut String) {
    let indented = |way: &str, by: &str, out: &mut String| {
        for line in way.lines() {
            let _ = writeln!(out, "{by}{line}");
        }
    };
    if let [way] = ways {
        return indented(way, "    ", out);
    }
    let _ = writeln!(out, "    switch v.one_of({}) {{", ways.len());
    for (i, way) in ways.iter().enumerate() {
        let label = if i + 1 == ways.len() { "default".to_owned() } else { format!("case {i}") };
        let _ = writeln!(out, "        {label} {{");
        indented(way, "            ", out);
        out.push_str("        }\n");
    }
    out.push_str("    }\n");
}

impl Ctx<'_> {
    /// That a value can be made of each parameter of a `#[test]`, now that every type's fields are
    /// known.
    pub(crate) fn check_test_values(&mut self, item: &Item) {
        let ItemKind::Fn(f) = &item.kind else { return };
        if f.params.is_empty() || self.table.value_tests.is_empty() {
            return;
        }
        let Some(sym) = self.res.lookup_own(self.module, self.file, &f.name.name) else { return };
        if !self.table.value_tests.contains(&sym) {
            return;
        }
        let Some(ItemSig::Fn(sig)) = self.table.get(sym) else { return };
        let sig = sig.clone();
        for p in &sig.params {
            if p.ty.is_error() {
                continue;
            }
            let mut makers = Makers {
                table: &self.table,
                res: self.res,
                module: self.module,
                file: self.file,
                calls: Vec::new(),
                nth_file: 0,
                text: String::new(),
            };
            let Err(why) = makers.argument(0, &p.ty) else { continue };
            let shown = crate::type_name(self.res, p.ty.peeled_refs());
            let label = match why.at.as_str() {
                "" if why.why.starts_with("a `") || why.why.starts_with("an `") => {
                    "there are no values of this type to give it".to_owned()
                }
                "" => format!("it is {}", why.why),
                at => format!("its `{at}` is {}", why.why),
            };
            self.error_help(
                codes::BAD_TEST,
                p.ty_span.unwrap_or(f.name.span),
                format!("`{shown}` cannot be made for a test"),
                label,
                "`dz test` makes the values of a test's parameters: numbers, `bool`, `char`, text, \
                 lists, arrays, optionals, tuples, enums, unions and the structs of those. Take \
                 what the value is made from, and make it in the test (spec §17.3)",
            );
        }
    }
}

/// What `dz test` adds to each file with a test that has parameters, whose own text is `text_of` it:
/// the whole file, to analyse in its place.
pub fn sources<'a>(
    ws: &Workspace,
    res: &Resolution,
    table: &TypeTable,
    files: impl Fn(ModuleId) -> &'a [ParsedFile],
    text_of: impl Fn(FileId) -> &'a str,
) -> Vec<(FileId, String)> {
    let mut by_module: BTreeMap<u32, Vec<SymbolId>> = BTreeMap::new();
    for &sym in &table.value_tests {
        let module = res.symbol(sym).module;
        if ws.is_the_projects(module) {
            by_module.entry(module.0).or_default().push(sym);
        }
    }
    let mut out = Vec::new();
    for (module, tests) in by_module {
        let module = ModuleId(module);
        let in_files: BTreeSet<FileId> = tests.iter().map(|s| res.symbol(*s).file).collect();
        for (nth_file, file) in in_files.into_iter().enumerate() {
            let Some(parsed) = files(module).iter().find(|f| f.file == file) else { continue };
            let text = text_of(file);
            let mut makers = Makers {
                table,
                res,
                module,
                file,
                calls: Vec::new(),
                nth_file,
                text: String::new(),
            };
            let std = match res.module_spelling(file, res.prelude) {
                Some(key) => format!("{key}::"),
                None => String::new(),
            };
            let mut added = String::from("\n");
            if nth_file == 0 {
                added.push_str(&HELPER.replace("\r\n", "\n").replace("std::", &std));
            }
            let mut ends = Vec::new();
            for &sym in tests.iter().filter(|s| res.symbol(**s).file == file) {
                let (Some(decl), Some(ItemSig::Fn(sig))) =
                    (declared(parsed, res, sym), table.get(sym))
                else {
                    continue;
                };
                let mut made = String::new();
                let mut given = Vec::new();
                for (i, p) in sig.params.iter().enumerate() {
                    let Ok((value, lent)) = makers.argument(i, &p.ty) else { continue };
                    let comma = if i == 0 { "" } else { ", " };
                    let _ = write!(
                        made,
                        "        v.say(\"{comma}{} = \")\n        let mut a{i} = {value}\n",
                        // Without what tells a macro's own names apart.
                        p.name.split('·').next().unwrap_or(&p.name)
                    );
                    given.push(lent);
                }
                let name = &res.symbol(sym).name;
                // Where the body ends, unless a macro wrote it, whose tokens are in no one place.
                let end = decl.body.as_ref().and_then(|b| {
                    let at = |s: dz_span::Span| text.get(s.start as usize..s.end as usize);
                    let body = at(b.span)?;
                    let written = at(decl.name.span) == Some(name.as_str())
                        && b.span.start > decl.name.span.start
                        && body.starts_with('{')
                        && body.ends_with('}');
                    written.then_some(b.span.end as usize - 1)
                });
                ends.extend(end);
                let early = if end.is_some() {
                    "        if !DZ_REACHED_THE_END {\n            v.early += 1\n        }\n"
                } else {
                    ""
                };
                let _ = write!(
                    added,
                    "\n#[test]\nfn {PREFIX}{name}() {{\n    let mut values = DzValues()\n    \
                     let v = &mut values\n    while v.next() {{\n{made}        v.begin()\n        \
                     DZ_REACHED_THE_END = false\n        {name}({})\n{early}    }}\n    \
                     v.end()\n}}\n",
                    given.join(", ")
                );
            }
            added.push_str(&makers.text);
            let mut whole = String::with_capacity(text.len() + added.len() + 64);
            let mut from = 0;
            ends.sort_unstable();
            for end in ends {
                whole.push_str(&text[from..end]);
                // On the line of the brace, so that every line keeps its number.
                whole.push_str("; dz_reached_the_end() ");
                from = end;
            }
            whole.push_str(&text[from..]);
            whole.push_str(&added);
            out.push((file, whole));
        }
    }
    out
}

/// The declaration of a function of `parsed`.
fn declared<'a>(parsed: &'a ParsedFile, res: &Resolution, sym: SymbolId) -> Option<&'a FnDecl> {
    let s = res.symbol(sym);
    if s.kind != SymbolKind::Fn {
        return None;
    }
    parsed.ast.items.iter().find_map(|i| match &i.kind {
        ItemKind::Fn(f) if f.name.name == s.name && f.name.span == s.span => Some(f),
        _ => None,
    })
}
