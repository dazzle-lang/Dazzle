//! A span-free textual dump of the AST.
//!
//! Span-free on purpose: it is both the `dz parse` output and the structural comparison
//! used by the formatter's round-trip test, and re-formatting legitimately moves every
//! byte offset while it must not change the tree.

use std::fmt::Write;

use crate::*;

pub fn dump(src: &str, ast: &SourceFileAst) -> String {
    let mut d = Dumper { src, out: String::new(), indent: 0 };
    for import in &ast.imports {
        d.import(import);
    }
    for item in &ast.items {
        d.item(item);
    }
    d.out
}

struct Dumper<'a> {
    src: &'a str,
    out: String,
    indent: usize,
}

impl<'a> Dumper<'a> {
    fn line(&mut self, args: std::fmt::Arguments<'_>) {
        for _ in 0..self.indent {
            self.out.push_str("  ");
        }
        let _ = self.out.write_fmt(args);
        self.out.push('\n');
    }

    fn nest(&mut self, f: impl FnOnce(&mut Self)) {
        self.indent += 1;
        f(self);
        self.indent -= 1;
    }

    fn text(&self, span: Span) -> &'a str {
        &self.src[span.range()]
    }

    fn macro_call(&mut self, c: &MacroCall) {
        let name = crate::macro_spelling(c.bang, &path_str(&c.path));
        self.line(format_args!("macro-call {name} {}", tokens_str(&c.tokens)));
    }

    // --- items ------------------------------------------------------------

    fn import(&mut self, i: &Import) {
        match &i.kind {
            ImportKind::Module { path, alias } => self.line(format_args!(
                "import {}{}",
                path_str(path),
                alias.as_ref().map(|a| format!(" as {}", a.name)).unwrap_or_default()
            )),
            ImportKind::Selective { path, names } => {
                let names: Vec<&str> = names.iter().map(|n| n.name.as_str()).collect();
                self.line(format_args!("import {}::{{{}}}", path_str(path), names.join(", ")));
            }
            ImportKind::Cpp { header, alias, .. } => self.line(format_args!(
                "import cpp {}{}",
                self.text(*header),
                alias.as_ref().map(|a| format!(" as {}", a.name)).unwrap_or_default()
            )),
            ImportKind::Error => self.line(format_args!("import <error>")),
        }
    }

    fn item(&mut self, item: &Item) {
        for a in &item.attrs {
            self.line(format_args!("attr {}", a.name.name));
        }
        let vis = vis_str(item.vis);
        match &item.kind {
            ItemKind::CfgIf(c) => self.cfg_if(c, &mut |d, i| d.item(i)),
            ItemKind::Fn(f) => self.fn_decl("fn", vis, f),
            ItemKind::Struct(s) => {
                let vis = if s.is_view { format!("{vis}view ") } else { vis.to_string() };
                self.line(format_args!(
                    "{vis}struct {}{}{}",
                    s.name.name,
                    generics_str(&s.generics),
                    s.base.as_ref().map(|b| format!(" : {}", path_str(b))).unwrap_or_default()
                ));
                self.nest(|d| {
                    for m in &s.members {
                        d.member(m);
                    }
                });
            }
            ItemKind::Union(u) => {
                self.line(format_args!("{vis}union {}{}", u.name.name, generics_str(&u.generics)));
                self.nest(|d| {
                    for v in &u.variants {
                        d.line(format_args!("variant {}", v.name.name));
                        d.nest(|d| {
                            for f in &v.fields {
                                d.field(f);
                            }
                        });
                    }
                    for m in &u.methods {
                        d.member(m);
                    }
                });
            }
            ItemKind::Enum(e) => {
                self.line(format_args!(
                    "{vis}enum {}{}",
                    e.name.name,
                    e.backing.as_ref().map(|t| format!(" : {}", type_str(t))).unwrap_or_default()
                ));
                self.nest(|d| {
                    for v in &e.variants {
                        match &v.value {
                            Some(expr) => {
                                d.line(format_args!("variant {} =", v.name.name));
                                d.nest(|d| d.expr(expr));
                            }
                            None => d.line(format_args!("variant {}", v.name.name)),
                        }
                    }
                });
            }
            ItemKind::Events(e) => {
                self.line(format_args!("{vis}events{}", generics_str(&e.generics)));
                self.nest(|d| {
                    for m in &e.items {
                        d.member(m);
                    }
                });
            }
            ItemKind::Trait(t) => {
                self.line(format_args!(
                    "{vis}trait {}{}{}",
                    t.name.name,
                    generics_str(&t.generics),
                    traits_str(&t.supertraits)
                ));
                self.nest(|d| {
                    for m in &t.items {
                        d.member(m);
                    }
                });
            }
            ItemKind::Impl(i) if i.inherent => {
                self.line(format_args!(
                    "impl{} {}",
                    generics_str(&i.generics),
                    type_str(&i.self_ty)
                ));
                self.nest(|d| {
                    for m in &i.items {
                        d.member(m);
                    }
                });
            }
            ItemKind::Impl(i) => {
                self.line(format_args!(
                    "impl{} {} for {}",
                    generics_str(&i.generics),
                    i.trait_path.as_ref().map(path_str).unwrap_or_else(|| "<error>".to_owned()),
                    type_str(&i.self_ty)
                ));
                self.nest(|d| {
                    for m in &i.items {
                        d.member(m);
                    }
                });
            }
            ItemKind::Const(c) => {
                self.line(format_args!(
                    "{vis}const {}{}",
                    c.name.name,
                    c.ty.as_ref().map(|t| format!(" : {}", type_str(t))).unwrap_or_default()
                ));
                self.nest(|d| d.expr(&c.value));
            }
            ItemKind::Static(s) => {
                self.line(format_args!("{vis}static {} : {}", s.name.name, type_str(&s.ty)));
                self.nest(|d| d.expr(&s.value));
            }
            ItemKind::Macro(m) => {
                self.line(format_args!("{vis}macro {} -> {}", m.name.name, m.kind.name));
                self.nest(|d| {
                    for r in &m.rules {
                        d.line(format_args!(
                            "syntax {} {{ {} }}",
                            r.name.name,
                            pattern_str(&r.pattern)
                        ));
                    }
                    if let Some(p) = &m.pattern {
                        d.line(format_args!("pattern {{ {} }}", pattern_str(p)));
                    }
                    if let Some(t) = &m.expand {
                        d.line(format_args!("expand {{ {} }}", template_str(t)));
                    }
                });
            }
            ItemKind::MacroInvocation(c) => self.macro_call(c),
            ItemKind::Error => self.line(format_args!("<error item>")),
        }
    }

    fn member(&mut self, m: &Member) {
        let vis = vis_str(m.vis);
        match &m.kind {
            MemberKind::CfgIf(c) => self.cfg_if(c, &mut |d, x| d.member(x)),
            MemberKind::Field(f) => self.field(f),
            MemberKind::Const(c) => {
                self.line(format_args!(
                    "{vis}const {}{}",
                    c.name.name,
                    c.ty.as_ref().map(|t| format!(" : {}", type_str(t))).unwrap_or_default()
                ));
                self.nest(|d| d.expr(&c.value));
            }
            MemberKind::Fn(f) => self.fn_decl("fn", vis, f),
            MemberKind::Ctor(f) => self.fn_decl("ctor", vis, f),
            MemberKind::TypeAlias { is_view, name, bounds, ty } => self.line(format_args!(
                "{}type {}{}{}",
                if *is_view { "view " } else { "" },
                name.name,
                if bounds.is_empty() {
                    String::new()
                } else {
                    format!(": {}", bounds.iter().map(path_str).collect::<Vec<_>>().join(" + "))
                },
                ty.as_ref().map(|t| format!(" = {}", type_str(t))).unwrap_or_default()
            )),
            MemberKind::Tie(t) => self.line(format_args!("{}", tie_decl_str(t))),
            MemberKind::Error => self.line(format_args!("<error member>")),
        }
    }

    fn field(&mut self, f: &Field) {
        self.line(format_args!(
            "field {}{}: {}{}",
            if f.is_own { "own " } else { "" },
            f.name.name,
            type_str(&f.ty),
            f.tag.map(|s| format!(" tag {}", self.text(s))).unwrap_or_default()
        ));
        if let Some(d) = &f.default {
            self.nest(|dd| {
                dd.line(format_args!("default"));
                dd.nest(|dd| dd.expr(d));
            });
        }
    }

    fn fn_decl(&mut self, what: &str, vis: &str, f: &FnDecl) {
        let params: Vec<String> = f
            .params
            .iter()
            .map(|p| {
                format!(
                    "{}{}: {}{}{}{}{}",
                    if p.is_mut { "mut " } else { "" },
                    p.name.name,
                    if p.variadic { ".." } else { "" },
                    type_str(&p.ty),
                    p.tie.as_ref().map(|t| format!(" in {}", tie_path_str(t))).unwrap_or_default(),
                    p.into.as_ref().map(|t| format!(" into @{}", t.name)).unwrap_or_default(),
                    if p.default.is_some() { " = ..." } else { "" }
                )
            })
            .collect();
        let recv = match &f.self_param {
            Some(s) if s.is_mut => "&mut self",
            Some(_) => "&self",
            None => "",
        };
        let all = if recv.is_empty() {
            params.join(", ")
        } else if params.is_empty() {
            recv.to_owned()
        } else {
            format!("{recv}, {}", params.join(", "))
        };
        // Where a returned reference points, what the function kills (spec §6.7), and what
        // it sends from one input to another (D-0097).
        let ties = format!(
            "{}{}{}{}",
            in_str(&f.ret_ties),
            kills_str(&f.kills, false),
            sends_str(&f.sends),
            lends_str(&f.lends, false)
        );
        self.line(format_args!(
            "{vis}{}{}{}{} {}{}({}){}{ties}",
            match f.dispatch {
                Dispatch::Static => "",
                Dispatch::Virtual => "virtual ",
                Dispatch::Override => "override ",
            },
            if f.is_extern { "extern " } else { "" },
            if f.is_unsafe { "unsafe " } else { "" },
            if f.is_event() { "event" } else { what },
            f.name.name,
            generics_str(&f.generics),
            all,
            f.ret
                .as_ref()
                .map(|t| format!(" {} {}", arrow(f.fallible), type_str(t)))
                .unwrap_or_else(|| {
                    if f.fallible {
                        " !->".to_owned()
                    } else {
                        // A constructor's `: Base(…)`, so a snapshot shows whether one was
                        // parsed and how many arguments it took (spec §7.3, 18.32).
                        match &f.base_init {
                            Some(b) => format!(" : {}/{}", path_str(&b.path), b.args.len()),
                            None => String::new(),
                        }
                    }
                })
        ));
        for p in &f.params {
            if let Some(default) = &p.default {
                self.nest(|d| {
                    d.line(format_args!("param-default {}", p.name.name));
                    d.nest(|d| d.expr(default));
                });
            }
        }
        if let Some(body) = &f.body {
            self.nest(|d| d.block(body));
        }
    }

    // --- statements -------------------------------------------------------

    fn block(&mut self, b: &Block) {
        self.line(format_args!("block"));
        self.nest(|d| {
            for s in &b.stmts {
                d.stmt(s);
            }
        });
    }

    /// `#if`, its condition, and every branch (spec §12.10).
    fn cfg_if<T>(&mut self, c: &CfgIf<T>, each: &mut dyn FnMut(&mut Self, &T)) {
        self.line(format_args!("#if {}", cfg_cond_str(&c.cond)));
        self.nest(|d| {
            for x in &c.then {
                each(d, x);
            }
        });
        match &c.otherwise {
            Some(CfgElse::If(next)) => {
                self.line(format_args!("#else"));
                self.nest(|d| d.cfg_if(next, each));
            }
            Some(CfgElse::Else { items, .. }) => {
                self.line(format_args!("#else"));
                self.nest(|d| {
                    for x in items {
                        each(d, x);
                    }
                });
            }
            None => {}
        }
    }

    fn switch_case(&mut self, c: &SwitchCase) {
        match c {
            SwitchCase::Arm(arm) => self.switch_arm(arm),
            SwitchCase::Default(def) => self.switch_default(&def.body),
            SwitchCase::CfgIf(c) => self.cfg_if(c, &mut |d, x| d.switch_case(x)),
            SwitchCase::Error => self.line(format_args!("<error>")),
        }
    }

    fn switch_arm(&mut self, arm: &SwitchArm) {
        let pats: Vec<String> = arm
            .patterns
            .iter()
            .map(|p| match p {
                CasePat::Variant(VariantPat { name, binding: Some(b), mode, .. }) => {
                    format!("{}({}{})", name.name, mode.prefix(), b.name)
                }
                CasePat::Variant(v) => v.name.name.clone(),
                CasePat::Value(_) => "value".to_owned(),
            })
            .collect();
        self.line(format_args!("case {}", pats.join(", ")));
        self.nest(|d| {
            for p in &arm.patterns {
                if let CasePat::Value(v) = p {
                    d.expr(v);
                }
            }
            d.block(&arm.body)
        });
    }

    fn switch_default(&mut self, def: &Block) {
        self.line(format_args!("default"));
        self.nest(|d| d.block(def));
    }

    /// The number of a `parallel(n)`, which one without says nothing of.
    fn at_most(&mut self, n: &Option<Box<Expr>>) {
        if let Some(n) = n {
            self.line(format_args!("at most"));
            self.nest(|d| d.expr(n));
        }
    }

    fn stmt(&mut self, s: &Stmt) {
        match &s.kind {
            StmtKind::CfgIf(c) => self.cfg_if(c, &mut |d, x| d.stmt(x)),
            StmtKind::Let(l) => {
                self.line(format_args!(
                    "let{} {}{}",
                    if l.mutable { " mut" } else { "" },
                    pat_str(&l.pat),
                    l.ty.as_ref().map(|t| format!(": {}", type_str(t))).unwrap_or_default()
                ));
                if let Some(init) = &l.init {
                    self.nest(|d| d.expr(init));
                }
            }
            StmtKind::Assign { target, op, value } => {
                self.line(format_args!("assign {}", op.as_str()));
                self.nest(|d| {
                    d.expr(target);
                    d.expr(value);
                });
            }
            StmtKind::Expr(e) => self.expr(e),
            StmtKind::While(w) => {
                self.line(format_args!(
                    "{}{}",
                    if w.is_loop { "loop" } else { "while" },
                    w.label.as_ref().map(|l| format!(" '{}", l.name)).unwrap_or_default()
                ));
                // A `loop`'s condition is the parser's own `true`, not something written.
                self.nest(|d| {
                    if !w.is_loop {
                        d.expr(&w.cond);
                    }
                    d.block(&w.body);
                });
            }
            StmtKind::For(f) => {
                let binds: Vec<String> = f.bindings.iter().map(for_binding_str).collect();
                self.line(format_args!(
                    "{}for{} {}",
                    if f.parallel.is_some() { "parallel " } else { "" },
                    f.label.as_ref().map(|l| format!(" '{}", l.name)).unwrap_or_default(),
                    binds.join(", ")
                ));
                self.nest(|d| {
                    d.at_most(&f.at_most);
                    d.expr(&f.iter);
                    if let Some(all) = &f.into {
                        d.line(format_args!("into"));
                        d.nest(|d| d.expr(all));
                    }
                    d.block(&f.body);
                });
            }
            StmtKind::FieldFor(f) => {
                self.line(format_args!("{}", field_for_str(f)));
                self.nest(|d| d.block(&f.body));
            }
            StmtKind::Defer(inner) => {
                self.line(format_args!("defer"));
                self.nest(|d| d.stmt(inner));
            }
            StmtKind::Profile(p) => {
                self.line(format_args!("profile"));
                self.nest(|d| {
                    d.expr(&p.name);
                    d.block(&p.body);
                });
            }
            StmtKind::Parallel { at_most, body } => {
                self.line(format_args!("parallel"));
                self.nest(|d| {
                    d.at_most(at_most);
                    d.block(body);
                });
            }
            StmtKind::Item(item) => self.item(item),
            StmtKind::Macro(c) => self.macro_call(c),
            StmtKind::Ignore => self.line(format_args!("ignore")),
            StmtKind::Error => self.line(format_args!("<error stmt>")),
        }
    }

    // --- expressions ------------------------------------------------------

    fn expr(&mut self, e: &Expr) {
        match &e.kind {
            ExprKind::Int(v) => self.line(format_args!("int {v}")),
            ExprKind::Float(v) => self.line(format_args!("float {v}")),
            ExprKind::Str(v) => self.line(format_args!("str {v}")),
            ExprKind::RawStr(v) => self.line(format_args!("rawstr {v}")),
            ExprKind::Char(v) => self.line(format_args!("char {v}")),
            ExprKind::Bool(v) => self.line(format_args!("bool {v}")),
            ExprKind::Null => self.line(format_args!("null")),
            ExprKind::Type(ty) => self.line(format_args!("type {}", type_str(ty))),
            ExprKind::None => self.line(format_args!("none")),
            ExprKind::Path(p) => self.line(format_args!("path {}", path_str(p))),
            ExprKind::DotInfer { name, init } => {
                self.line(format_args!(".{}", name.name));
                if let Some(fields) = init {
                    self.nest(|d| d.field_inits(fields));
                }
            }
            ExprKind::DotLit(fields) => {
                self.line(format_args!(".{{}}"));
                self.nest(|d| d.field_inits(fields));
            }
            ExprKind::ArrayLit(elems) => {
                self.line(format_args!("array-lit {}", elems.len()));
                self.nest(|d| {
                    for x in elems {
                        d.expr(x);
                    }
                });
            }
            ExprKind::Pair { key, value } => {
                self.line(format_args!("pair"));
                self.nest(|d| {
                    d.expr(key);
                    d.expr(value);
                });
            }
            ExprKind::StructLit { path, fields } => {
                self.line(format_args!("struct-lit {}", path_str(path)));
                self.nest(|d| d.field_inits(fields));
            }
            ExprKind::Call { callee, args } => {
                self.line(format_args!("call"));
                self.nest(|d| {
                    d.expr(callee);
                    for a in args {
                        d.expr(a);
                    }
                });
            }
            ExprKind::Index { base, index } => {
                self.line(format_args!("index"));
                self.nest(|d| {
                    d.expr(base);
                    d.expr(index);
                });
            }
            ExprKind::Field { base, name, generics } => {
                if generics.is_empty() {
                    self.line(format_args!("field .{}", name.name));
                } else {
                    let args: Vec<String> = generics.iter().map(type_str).collect();
                    self.line(format_args!("field .{}<{}>", name.name, args.join(", ")));
                }
                self.nest(|d| d.expr(base));
            }
            ExprKind::Unary { op, operand } => {
                self.line(format_args!("unary {}", op.as_str()));
                self.nest(|d| d.expr(operand));
            }
            ExprKind::Binary { op, lhs, rhs } => {
                self.line(format_args!("binary {}", op.as_str()));
                self.nest(|d| {
                    d.expr(lhs);
                    d.expr(rhs);
                });
            }
            ExprKind::Cast { expr, ty } => {
                self.line(format_args!("cast {}", type_str(ty)));
                self.nest(|d| d.expr(expr));
            }
            ExprKind::Range { start, end, inclusive } => {
                self.line(format_args!("range{}", if *inclusive { "=" } else { "" }));
                self.nest(|d| {
                    match start {
                        Some(s) => d.expr(s),
                        None => d.line(format_args!("<open>")),
                    }
                    match end {
                        Some(s) => d.expr(s),
                        None => d.line(format_args!("<open>")),
                    }
                });
            }
            ExprKind::Ref { mutable, expr } => {
                self.line(format_args!("ref{}", if *mutable { " mut" } else { "" }));
                self.nest(|d| d.expr(expr));
            }
            ExprKind::Deref(e) => {
                self.line(format_args!("deref"));
                self.nest(|d| d.expr(e));
            }
            ExprKind::Move(e) => {
                self.line(format_args!("move"));
                self.nest(|d| d.expr(e));
            }
            ExprKind::Or { expr, clause } => {
                self.line(format_args!("or"));
                self.nest(|d| {
                    d.expr(expr);
                    match clause.as_ref() {
                        OrClause::Value(v) => d.expr(v),
                        OrClause::Block { binding, body } => {
                            match binding {
                                Some(b) => d.line(format_args!("clause {}", b.name)),
                                None => d.line(format_args!("clause")),
                            }
                            d.nest(|d| d.block(body));
                        }
                        OrClause::Ignore(_) => d.line(format_args!("ignore")),
                        OrClause::Unreachable(_) => d.line(format_args!("unreachable")),
                    }
                });
            }
            ExprKind::Block(b) => self.block(b),
            ExprKind::Closure(c) => {
                let params: Vec<String> = c
                    .params
                    .iter()
                    .map(|p| match &p.ty {
                        Some(t) => format!("{}: {}", p.name.name, type_str(t)),
                        None => p.name.name.clone(),
                    })
                    .collect();
                let arrow = if c.fallible { "!->" } else { "->" };
                let ret =
                    c.ret.as_ref().map(|r| format!(" {arrow} {}", type_str(r))).unwrap_or_default();
                self.line(format_args!("closure fn({}){ret}", params.join(", ")));
                self.nest(|d| d.block(&c.body));
            }
            ExprKind::Unsafe(b) => {
                self.line(format_args!("unsafe"));
                self.nest(|d| d.block(b));
            }
            ExprKind::If(i) => {
                match &i.binding {
                    Some(b) => self.line(format_args!(
                        "if let {}{}{}",
                        b.mode.prefix(),
                        if b.mutable { "mut " } else { "" },
                        b.pat.as_ref().map_or_else(|| b.name.name.clone(), pat_str)
                    )),
                    None => self.line(format_args!("if")),
                }
                self.nest(|d| {
                    d.expr(&i.cond);
                    d.block(&i.then);
                    if let Some(e) = &i.else_branch {
                        d.line(format_args!("else"));
                        d.nest(|d| d.expr(e));
                    }
                });
            }
            ExprKind::Switch(s) => {
                self.line(format_args!("switch"));
                self.nest(|d| {
                    d.expr(&s.subject);
                    let mut conditional = s.conditional.iter().peekable();
                    for (i, arm) in s.arms.iter().enumerate() {
                        while let Some((_, c)) = conditional.next_if(|(at, _)| *at <= i) {
                            d.cfg_if(c, &mut |d, x| d.switch_case(x));
                        }
                        d.switch_arm(arm);
                    }
                    for (_, c) in conditional {
                        d.cfg_if(c, &mut |d, x| d.switch_case(x));
                    }
                    for def in s.default.iter().chain(&s.again) {
                        d.switch_default(&def.body);
                    }
                });
            }
            ExprKind::Return(v) => {
                self.line(format_args!("return"));
                if let Some(v) = v {
                    self.nest(|d| d.expr(v));
                }
            }
            ExprKind::Break { label } => {
                self.line(format_args!(
                    "break{}",
                    label.as_ref().map(|l| format!(" '{}", l.name)).unwrap_or_default()
                ));
            }
            ExprKind::Continue { label } => self.line(format_args!(
                "continue{}",
                label.as_ref().map(|l| format!(" '{}", l.name)).unwrap_or_default()
            )),
            ExprKind::Intrinsic { name, args } => {
                let written = crate::macro_spelling(
                    crate::FORMAT_MACROS.contains(&name.name.as_str()),
                    &name.name,
                );
                self.line(format_args!("intrinsic {written}"));
                self.nest(|d| {
                    for a in args {
                        d.expr(a);
                    }
                });
            }
            ExprKind::MacroCall(c) => self.macro_call(c),
            ExprKind::Tuple(elems) => {
                self.line(format_args!("tuple"));
                self.nest(|d| {
                    for e in elems {
                        d.expr(e);
                    }
                });
            }
            ExprKind::Named { name, value } => {
                self.line(format_args!("named {}", name.name));
                self.nest(|d| d.expr(value));
            }
            ExprKind::Error => self.line(format_args!("<error expr>")),
        }
    }

    fn field_inits(&mut self, fields: &[FieldInit]) {
        for f in fields {
            match &f.name {
                Some(n) => {
                    self.line(format_args!("field-init {}", n.name));
                    self.nest(|d| d.expr(&f.value));
                }
                None => self.expr(&f.value),
            }
        }
    }
}

// --- helpers ---------------------------------------------------------------

fn vis_str(v: Vis) -> &'static str {
    match v {
        Vis::Private => "",
        Vis::Protected => "protected ",
        Vis::Module => "pub(module) ",
        Vis::Public => "pub ",
    }
}

/// A build-flag condition as written, with the parentheses the author wrote (spec §12.10).
pub fn cfg_cond_str(c: &CfgCond) -> String {
    match &c.kind {
        CfgCondKind::Flag(p) => path_str(p),
        CfgCondKind::Not(x) => format!("!{}", cfg_cond_str(x)),
        CfgCondKind::And(a, b) => format!("{} && {}", cfg_cond_str(a), cfg_cond_str(b)),
        CfgCondKind::Or(a, b) => format!("{} || {}", cfg_cond_str(a), cfg_cond_str(b)),
        CfgCondKind::Paren(x) => format!("({})", cfg_cond_str(x)),
        CfgCondKind::Error => "<error>".to_owned(),
    }
}

/// Tokens as their text, one space apart, with a line end shown as `⏎`.
fn tokens_str(ts: &[MacroToken]) -> String {
    let parts: Vec<&str> = ts
        .iter()
        .map(|t| if t.kind == dz_lex::TokenKind::Terminator { "⏎" } else { t.text.as_str() })
        .collect();
    parts.join(" ")
}

fn pattern_str(elems: &[PatElem]) -> String {
    let parts: Vec<String> = elems
        .iter()
        .filter(|e| !matches!(e, PatElem::Token(t) if t.kind == dz_lex::TokenKind::Terminator))
        .map(|e| match e {
            PatElem::Token(t) => t.text.clone(),
            PatElem::Capture { name, shape, kind, .. } => match shape {
                CaptureShape::One => format!("${}: {}", name.name, kind.name),
                CaptureShape::Optional => format!("${}: {}?", name.name, kind.name),
                CaptureShape::Many { sep } => format!(
                    "${}: [{}]{}",
                    name.name,
                    sep.as_ref().map_or("", |s| s.text.as_str()),
                    kind.name
                ),
            },
            PatElem::Group { elems, .. } => format!("$( {} )?", pattern_str(elems)),
        })
        .collect();
    parts.join(" ")
}

fn var_str(v: &VarRef) -> String {
    let names: Vec<&str> = v.path.iter().map(|i| i.name.as_str()).collect();
    format!("${}", names.join("."))
}

fn template_str(nodes: &[TemplateNode]) -> String {
    let parts: Vec<String> = nodes
        .iter()
        .map(|n| match n {
            TemplateNode::Token(t) if t.kind == dz_lex::TokenKind::Terminator => "⏎".to_owned(),
            TemplateNode::Token(t) => t.text.clone(),
            TemplateNode::Var(v) => var_str(v),
            TemplateNode::For { var, list, sep, body, .. } => format!(
                "#for {} in {}{} {{ {} }}",
                var.name,
                var_str(list),
                sep.as_ref().map(|s| format!("[{}]", s.text)).unwrap_or_default(),
                template_str(body)
            ),
            TemplateNode::If { negated, cond, then, otherwise, .. } => format!(
                "#if {}{} {{ {} }}{}",
                if *negated { "!" } else { "" },
                var_str(cond),
                template_str(then),
                otherwise
                    .as_ref()
                    .map(|o| format!(" #else {{ {} }}", template_str(o)))
                    .unwrap_or_default()
            ),
            TemplateNode::Error { at, message, .. } => match at {
                Some(v) => format!("#error({}, {})", var_str(v), message.text),
                None => format!("#error({})", message.text),
            },
        })
        .collect();
    parts.join(" ")
}

pub fn path_str(p: &Path) -> String {
    p.segments
        .iter()
        .map(|s| {
            if s.generics.is_empty() {
                s.name.name.clone()
            } else {
                let args: Vec<String> = s.generics.iter().map(type_str).collect();
                format!("{}<{}>", s.name.name, args.join(", "))
            }
        })
        .collect::<Vec<_>>()
        .join("::")
}

fn generics_str(g: &Generics) -> String {
    if g.is_empty() {
        return String::new();
    }
    let params: Vec<String> = g
        .params
        .iter()
        .map(|p| {
            let dots = if p.is_pack { ".." } else { "" };
            let mut s = if p.is_view {
                format!("view {dots}{}", p.name.name)
            } else if p.is_ref {
                format!("ref {}", p.name.name)
            } else {
                format!("{dots}{}", p.name.name)
            };
            if !p.bounds.is_empty() {
                let bounds: Vec<String> = p.bounds.iter().map(path_str).collect();
                s = format!("{s}: {}", bounds.join(" + "));
            }
            if let Some(d) = &p.default {
                s = format!("{s} = {}", type_str(d));
            }
            s
        })
        .collect();
    format!("<{}>", params.join(", "))
}

fn traits_str(traits: &[Path]) -> String {
    if traits.is_empty() {
        String::new()
    } else {
        format!(" : {}", traits.iter().map(path_str).collect::<Vec<_>>().join(" + "))
    }
}

/// `->`, or `!->` when the signature is fallible (spec §9).
fn arrow(fallible: bool) -> &'static str {
    if fallible {
        "!->"
    } else {
        "->"
    }
}

pub fn type_str(t: &Type) -> String {
    match &t.kind {
        TypeKind::Path(p) => path_str(p),
        TypeKind::Ptr { mutable, inner } => {
            format!("^{}{}", if *mutable { "mut " } else { "" }, type_str(inner))
        }
        TypeKind::OwnPtr { mutable, inner } => {
            format!("own ^{}{}", if *mutable { "mut " } else { "" }, type_str(inner))
        }
        TypeKind::Ref { mutable, inner } => {
            format!("&{}{}", if *mutable { "mut " } else { "" }, type_str(inner))
        }
        TypeKind::Optional(inner) => format!("{}?", type_str(inner)),
        TypeKind::Array { elem, .. } => format!("[N]{}", type_str(elem)),
        TypeKind::Slice { mutable, elem } => {
            format!("[]{}{}", if *mutable { "mut " } else { "" }, type_str(elem))
        }
        TypeKind::Group(inner) => format!("({})", type_str(inner)),
        TypeKind::Tuple(elems) => {
            if let [one] = &elems[..] {
                if !matches!(one.kind, TypeKind::Expand(..)) {
                    return format!("({},)", type_str(one));
                }
            }
            format!("({})", elems.iter().map(type_str).collect::<Vec<_>>().join(", "))
        }
        TypeKind::Expand(inner, per) => match per {
            Some(p) => format!("..{} per {}", type_str(inner), type_str(p)),
            None => format!("..{}", type_str(inner)),
        },
        TypeKind::Fn {
            params,
            param_names,
            ret,
            fallible,
            ret_ties,
            kills,
            sends,
            lends,
            main_thread,
            is_unsafe,
            view,
        } => {
            format!(
                "{}{}{}fn({}){}{}{}{}{}",
                if *main_thread { "#[main_thread] " } else { "" },
                if *is_unsafe { "unsafe " } else { "" },
                if *view { "view " } else { "" },
                params
                    .iter()
                    .zip(param_names)
                    .map(|(t, n)| match n {
                        Some(n) => format!("{}: {}", n.name, type_str(t)),
                        None => type_str(t),
                    })
                    .collect::<Vec<_>>()
                    .join(", "),
                ret.as_ref()
                    .map(|r| format!(" {} {}", if *fallible { "!->" } else { "->" }, type_str(r)))
                    .unwrap_or_default(),
                in_str(ret_ties),
                kills_str(kills, true),
                sends_in(sends, true),
                lends_str(lends, true)
            )
        }
        TypeKind::Const(inner) => format!("const {}", type_str(inner)),
        TypeKind::SelfType => "Self".to_owned(),
        TypeKind::Error => "<error type>".to_owned(),
    }
}

/// `self@items`, `world.enemies@items`, `list[*]@text` — as written (spec §6.7).
pub fn tie_path_str(t: &TiePath) -> String {
    let mut out = t.root_spelling();
    for step in &t.steps {
        match step {
            TieStep::Field(f) => {
                out.push('.');
                out.push_str(&f.name);
            }
            TieStep::Elements(_) => out.push_str("[*]"),
            TieStep::Tie(n) => {
                out.push('@');
                out.push_str(&n.name);
            }
            TieStep::Keyed(ty, _, at) => {
                if *at {
                    out.push('@');
                }
                out.push('[');
                out.push_str(&type_str(ty));
                out.push(']');
            }
        }
    }
    out
}

/// `tie @items = m_data`, `tie [*] = m_data[*]`, as the formatter writes it.
pub fn tie_decl_str(t: &TieDecl) -> String {
    let name = match &t.name {
        TieName::Named(n) => format!("@{}", n.name),
        TieName::Elements(_) => "[*]".to_owned(),
        TieName::Keyed(k) => format!("@[{}]", k.name),
    };
    let paths = t.paths.iter().map(tie_path_str).collect::<Vec<_>>().join(", ");
    format!("tie {name} = {paths}")
}

/// ` in a`, ` in (a, b)`, or nothing when there are none: where a returned view points. More
/// than one path is always parenthesised, since a comma there would read as `kills`'s list.
pub fn in_str(ties: &[TiePath]) -> String {
    let paths: Vec<String> = ties.iter().map(tie_path_str).collect();
    match paths.len() {
        0 => String::new(),
        1 => format!(" in {}", paths[0]),
        _ => format!(" in ({})", paths.join(", ")),
    }
}

/// ` kills a, b`, or nothing when there are none. In a function type, more than one path is
/// parenthesised, since a comma after one could otherwise begin the next parameter.
pub fn kills_str(kills: &[TiePath], in_type: bool) -> String {
    let paths: Vec<String> = kills.iter().map(tie_path_str).collect();
    match paths.len() {
        0 => String::new(),
        1 => format!(" kills {}", paths[0]),
        _ if in_type => format!(" kills ({})", paths.join(", ")),
        _ => format!(" kills {}", paths.join(", ")),
    }
}

/// ` lends w, self`, or nothing when there are none (spec §22.12).
pub fn lends_str(lends: &[TiePath], in_type: bool) -> String {
    let names: Vec<String> = lends.iter().map(tie_path_str).collect();
    match names.len() {
        0 => String::new(),
        1 => format!(" lends {}", names[0]),
        _ if in_type => format!(" lends ({})", names.join(", ")),
        _ => format!(" lends {}", names.join(", ")),
    }
}

/// ` sends a to b, c to d`, or nothing when there are none (D-0097).
pub fn sends_str(sends: &[Send]) -> String {
    sends_in(sends, false)
}

/// [`sends_str`], where in a function type more than one pair is parenthesised, as
/// [`kills_str`]'s paths are (T-0202).
pub fn sends_in(sends: &[Send], in_type: bool) -> String {
    let pairs: Vec<String> = sends
        .iter()
        .map(|s| format!("{} to {}", tie_path_str(&s.what), tie_path_str(&s.to)))
        .collect();
    match pairs.len() {
        0 => String::new(),
        1 => format!(" sends {}", pairs[0]),
        _ if in_type => format!(" sends ({})", pairs.join(", ")),
        _ => format!(" sends {}", pairs.join(", ")),
    }
}

pub fn pat_str(p: &Pat) -> String {
    let marked = if p.mutable { "mut " } else { "" };
    let written = match &p.kind {
        PatKind::Ident(i) => i.name.clone(),
        PatKind::Wild => "_".to_owned(),
        PatKind::Tuple(elems) => {
            format!("({})", elems.iter().map(pat_str).collect::<Vec<_>>().join(", "))
        }
        PatKind::Error => "<error pat>".to_owned(),
    };
    format!("{marked}{written}")
}

/// `#for f: Serialize in Self::fields`, as written, for the formatter to reuse.
pub fn field_for_str(f: &FieldForStmt) -> String {
    let bounds: Vec<String> = f.bounds.iter().map(path_str).collect();
    let bounds =
        if bounds.is_empty() { String::new() } else { format!(": {}", bounds.join(" + ")) };
    format!("#for {}{bounds} in {}::fields", f.name.name, type_str(&f.ty))
}

/// `e`, `&e`, `&mut e` — as written, so the formatter can reuse it.
pub fn for_binding_str(b: &ForBinding) -> String {
    format!("{}{}", b.mode.prefix(), pat_str(&b.pat))
}
