//! Compile-time conditionals: which flags are on, and the tree with only the branches they
//! select (spec §12.10).
//!
//! Runs after parsing and before resolution. Every branch was parsed — the formatter and
//! the editor need all of them — but only the active one is resolved, checked and emitted,
//! so an inactive branch may name what exists only on another platform or under another
//! flag. A condition naming a flag nobody registered is an error, not "off": a misspelt
//! `#if DEBUGG` that silently compiled nothing is exactly the mistake registration prevents.

use std::collections::{HashMap, HashSet};

use dz_ast::*;
use dz_diag::{codes, Diagnostic, Diagnostics};
use dz_project::{ModuleId, Optimize, Target, TypeInfo, Workspace, BUILTIN_FLAGS};
use dz_resolve::ParsedFile;

// Standard-library code can depend on the root's reflection mode. Keeping this
// in the resolved flags also separates the generated std caches for the two cases.
const STD_TYPE_INFO_FLAG: &str = "TYPE_INFO";

/// What a build turns on besides each package's own defaults.
#[derive(Clone, Debug, Default)]
pub struct BuildOptions {
    /// `--debug` / `--release` / `--shipping`, overriding every manifest's `[build] optimize`.
    pub optimize: Option<Optimize>,
    /// `--flag NAME` for the root package, `--flag engine::NAME` for a dependency.
    pub flags: Vec<String>,
    /// `--track-memory`: the prelude's `TRACK_MEMORY` (spec §14.2).
    pub track_memory: bool,
    /// `--target web`: what the program is built for, over the root manifest's `[build]
    /// target`; with neither, the host (spec §12.10, D-0157).
    pub target: Option<Target>,
    /// `--profile`: every function timed, a report at exit, and the prelude's `PROFILE`
    /// (T-0510, spec §14.2).
    pub profile: bool,
    /// `--log debug`: the least the program's log says, which is one of the prelude's `LOG_`
    /// flags (T-0513, spec §12.9). With none, the flags as they are, and so `info`.
    pub log: Option<Log>,
    /// `dz expand`: keep each file as its macros left it ([`crate::Analysis::expanded`]).
    pub keep_expanded: bool,
    /// `dz dev`: a build whose code another may take the place of (`Workspace::hot`).
    pub hot: bool,
    /// Leave out the parts of `std` that the program does not name (T-1614): for what makes a
    /// program, and not for what answers questions about `std`.
    pub trim_std: bool,
}

/// The least a program's log says (spec §12.9).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Log {
    Debug,
    Info,
    Warn,
    Error,
}

impl Log {
    /// Every one, as `--log` names it, and the prelude's flag for it.
    const ALL: [(Log, &'static str, &'static str); 4] = [
        (Log::Debug, "debug", "LOG_DEBUG"),
        (Log::Info, "info", "LOG_INFO"),
        (Log::Warn, "warn", "LOG_WARN"),
        (Log::Error, "error", "LOG_ERROR"),
    ];

    pub fn named(name: &str) -> Option<Log> {
        Log::ALL.iter().find(|(_, n, _)| *n == name).map(|(l, _, _)| *l)
    }
}

/// The flags that are on, by module. A built-in flag is on for every module it is true for.
pub struct Flags {
    on: HashMap<ModuleId, HashSet<String>>,
}

impl Flags {
    pub fn is_on(&self, module: ModuleId, name: &str) -> bool {
        self.on.get(&module).is_some_and(|s| s.contains(name))
    }

    /// Every flag on for `module`, sorted.
    pub fn on_for(&self, module: ModuleId) -> Vec<String> {
        let mut names: Vec<String> = self.on.get(&module).into_iter().flatten().cloned().collect();
        names.sort();
        names
    }
}

/// Settle every module's flags: its defaults, what its dependents ask of it, the command
/// line, and the built-ins for its build mode and its target.
pub fn resolve_flags(ws: &Workspace, opts: &BuildOptions, diags: &mut Diagnostics) -> Flags {
    let mut on: HashMap<ModuleId, HashSet<String>> = HashMap::new();
    for m in ws.modules() {
        let mut set: HashSet<String> =
            m.flags.iter().filter(|f| f.default).map(|f| f.name.clone()).collect();
        let optimize = opts.optimize.unwrap_or(m.build.optimize);
        set.insert(
            match optimize {
                Optimize::Debug => "DEBUG",
                Optimize::Release => "RELEASE",
                Optimize::Shipping => "SHIPPING",
            }
            .to_owned(),
        );
        set.insert(ws.target.os_flag().to_owned());
        set.insert(ws.target.pointer_flag().to_owned());
        on.insert(m.id, set);
    }

    // A dependent turns a dependency's flags on: `engine = { path = "…", flags = ["X"] }`.
    for m in ws.modules() {
        for dep in &m.deps {
            let target = ws.module(dep.module);
            for (name, span) in &dep.flags {
                if dep.module == ws.prelude && name == PROFILE && !opts.profile {
                    diags.push(profile_by_hand().at(
                        m.manifest,
                        *span,
                        "a flag of the build's own".to_owned(),
                    ));
                } else if target.flags.iter().any(|f| &f.name == name) {
                    on.entry(dep.module).or_default().insert(name.clone());
                } else {
                    diags.push(unknown_flag_in(ws, dep.module, name).at(
                        m.manifest,
                        *span,
                        format!("`{}` declares no such flag", dep.alias),
                    ));
                }
            }
        }
    }

    // The command line speaks for the root package.
    let root = ws.module(ws.root);
    for requested in &opts.flags {
        let (target, name) = match requested.rsplit_once("::") {
            Some((alias, name)) => match root.deps.iter().find(|d| d.alias == alias) {
                Some(d) => (d.module, name),
                None => {
                    diags.push(
                            Diagnostic::error(
                                codes::UNKNOWN_FLAG,
                                format!("`--flag {requested}`: `{alias}` is not a dependency of `{}`", root.name),
                            )
                            .with_help("name a dependency's flag by the name the root manifest gives it: `--flag engine::PROFILE` (spec §12.10)"),
                        );
                    continue;
                }
            },
            None => (ws.root, requested.as_str()),
        };
        if target == ws.prelude && name == PROFILE && !opts.profile {
            diags.push(profile_by_hand().with_note(format!("from `--flag {requested}`")));
        } else if ws.module(target).flags.iter().any(|f| f.name == name) {
            on.entry(target).or_default().insert(name.to_owned());
        } else {
            diags.push(
                unknown_flag_in(ws, target, name).with_note(format!("from `--flag {requested}`")),
            );
        }
    }
    if opts.track_memory || root.build.track_memory || root.build.check_trusted {
        on.entry(ws.prelude).or_default().insert("TRACK_MEMORY".to_owned());
    }
    if opts.profile {
        on.entry(ws.prelude).or_default().insert(PROFILE.to_owned());
    }
    // In the place of whatever a manifest turned on: the command line is this one build's.
    if let Some(log) = opts.log {
        let set = on.entry(ws.prelude).or_default();
        for (level, _, flag) in Log::ALL {
            if level == log {
                set.insert(flag.to_owned());
            } else {
                set.remove(flag);
            }
        }
    }
    if root.build.type_info != TypeInfo::None {
        on.entry(ws.prelude).or_default().insert(STD_TYPE_INFO_FLAG.to_owned());
    }
    // No `#if` can name one. Whatever is kept of `std` from one build to the next, or shared by
    // two programs, goes by its flags, and what it is made of is one.
    for part in &ws.std_unused {
        on.entry(ws.prelude).or_default().insert(format!("without {part}"));
    }
    Flags { on }
}

/// The prelude's flag `--profile` turns on.
const PROFILE: &str = "PROFILE";

/// `std`'s `PROFILE` asked for as a flag: on its own it would have `std` report to a profiler
/// that only `--profile` puts in the program (T-0511).
fn profile_by_hand() -> Diagnostic {
    Diagnostic::error(
        codes::UNKNOWN_FLAG,
        "`std`'s flag `PROFILE` is turned on by `--profile` alone",
    )
    .with_help("`dz run --profile` times every function and writes a report (spec §16.7)")
}

fn unknown_flag_in(ws: &Workspace, module: ModuleId, name: &str) -> Diagnostic {
    let m = ws.module(module);
    let names: Vec<&str> = m.flags.iter().map(|f| f.name.as_str()).collect();
    let mut d =
        Diagnostic::error(codes::UNKNOWN_FLAG, format!("`{}` has no flag `{name}`", m.name));
    d = match dz_resolve::closest(name, names.iter().copied()) {
        Some(s) => d.with_help(format!("did you mean `{s}`?")),
        None => d.with_help(format!(
            "a flag is declared under `[flags]` in `{}`'s dazzle.toml (spec §12.10)",
            m.name
        )),
    };
    d
}

/// A branch that is not built, and whose module's file it is in.
pub type Dropped = (ModuleId, dz_span::FileId, dz_span::Span);

/// Replace every `#if` in a module's files with its active branch's contents. The other
/// branches are given back: what they name is used in another build.
pub fn strip(
    ws: &Workspace,
    flags: &Flags,
    module: ModuleId,
    files: &mut [ParsedFile],
    diags: &mut Diagnostics,
) -> Vec<Dropped> {
    let mut dropped = Vec::new();
    // A file with no `#if` is left as it is, and so not copied if it is shared.
    for pf in files.iter_mut().filter(|pf| pf.ast.has_cfg_if) {
        let mut s = Stripper { ws, flags, module, file: pf.file, diags, dropped: &mut dropped };
        let ast = std::sync::Arc::make_mut(&mut pf.ast);
        let items = std::mem::take(&mut ast.items);
        ast.items = s.items(items);
    }
    dropped
}

struct Stripper<'a> {
    ws: &'a Workspace,
    flags: &'a Flags,
    module: ModuleId,
    file: dz_span::FileId,
    diags: &'a mut Diagnostics,
    dropped: &'a mut Vec<Dropped>,
}

impl Stripper<'_> {
    /// The branch a chain selects, if any.
    fn select<T>(&mut self, c: CfgIf<T>) -> Vec<T> {
        // Every condition in the chain is evaluated, taken or not, so a misspelt flag in an
        // `#else #if` is reported even when an earlier branch won.
        let mut chosen: Option<Vec<T>> = None;
        let mut next = Some(c);
        while let Some(c) = next {
            let on = self.eval(&c.cond);
            if chosen.is_none() && on {
                chosen = Some(c.then);
            } else {
                self.dropped.push((self.module, self.file, c.then_span));
            }
            next = match c.otherwise {
                Some(CfgElse::If(n)) => Some(*n),
                Some(CfgElse::Else { items, span }) => {
                    if chosen.is_none() {
                        chosen = Some(items);
                    } else {
                        self.dropped.push((self.module, self.file, span));
                    }
                    None
                }
                None => None,
            };
        }
        chosen.unwrap_or_default()
    }

    fn eval(&mut self, c: &CfgCond) -> bool {
        match &c.kind {
            CfgCondKind::Flag(p) => self.flag(p),
            CfgCondKind::Not(x) => !self.eval(x),
            // Both sides, always, for the same reason as `select`.
            CfgCondKind::And(a, b) => {
                let (a, b) = (self.eval(a), self.eval(b));
                a && b
            }
            CfgCondKind::Or(a, b) => {
                let (a, b) = (self.eval(a), self.eval(b));
                a || b
            }
            CfgCondKind::Paren(x) => self.eval(x),
            CfgCondKind::Error => false,
        }
    }

    /// `DEBUG`, `TRACK` for this package's own, `engine::PROFILE` for a dependency's.
    fn flag(&mut self, p: &Path) -> bool {
        let names: Vec<&str> = p.segments.iter().map(|s| s.name.name.as_str()).collect();
        let (target, name) = match names[..] {
            [STD_TYPE_INFO_FLAG] if self.module == self.ws.prelude => {
                return self.flags.is_on(self.module, STD_TYPE_INFO_FLAG);
            }
            [name] if BUILTIN_FLAGS.contains(&name) => return self.flags.is_on(self.module, name),
            [name] => (self.module, name),
            [alias, name] => {
                let m = self.ws.module(self.module);
                match m.deps.iter().find(|d| d.alias == alias) {
                    Some(d) => (d.module, name),
                    None => {
                        self.diags.push(
                            Diagnostic::error(
                                codes::UNKNOWN_FLAG,
                                format!("`{alias}` is not a dependency of `{}`", m.name),
                            )
                            .at(self.file, p.segments[0].span, "not a dependency")
                            .with_help("a dependency's flag is named through the dependency: `#if engine::PROFILE` (spec §12.10)"),
                        );
                        return false;
                    }
                }
            }
            _ => {
                self.diags.push(
                    Diagnostic::error(
                        codes::UNKNOWN_FLAG,
                        "a flag is `NAME` or `dependency::NAME`",
                    )
                    .at(self.file, p.span, "too many segments")
                    .with_help("spec §12.10"),
                );
                return false;
            }
        };
        let declared = self.ws.module(target).flags.iter().any(|f| f.name == name);
        if !declared {
            // A near-miss of a built-in is the likelier intent than a flag nobody declared.
            let builtin = (target == self.module)
                .then(|| dz_resolve::closest(name, BUILTIN_FLAGS.iter().copied()))
                .flatten();
            let d = match builtin {
                Some(b) => Diagnostic::error(
                    codes::UNKNOWN_FLAG,
                    format!("`{}` has no flag `{name}`", self.ws.module(target).name),
                )
                .with_help(format!("did you mean the built-in `{b}`?")),
                None => unknown_flag_in(self.ws, target, name),
            };
            self.diags.push(d.at(self.file, p.span, "not a registered flag"));
            return false;
        }
        self.flags.is_on(target, name)
    }

    // --- the walk ---------------------------------------------------------------

    fn items(&mut self, items: Vec<Item>) -> Vec<Item> {
        let mut out = Vec::with_capacity(items.len());
        for mut item in items {
            if let ItemKind::CfgIf(c) = item.kind {
                let chosen = self.select(c);
                out.extend(self.items(chosen));
                continue;
            }
            self.item(&mut item);
            out.push(item);
        }
        out
    }

    fn item(&mut self, item: &mut Item) {
        match &mut item.kind {
            ItemKind::Fn(f) => self.fn_decl(f),
            ItemKind::Struct(s) => s.members = self.members(std::mem::take(&mut s.members)),
            ItemKind::Events(e) => e.items = self.members(std::mem::take(&mut e.items)),
            ItemKind::Trait(t) => t.items = self.members(std::mem::take(&mut t.items)),
            ItemKind::Impl(i) => i.items = self.members(std::mem::take(&mut i.items)),
            ItemKind::Const(c) => self.expr(&mut c.value),
            ItemKind::Static(s) => self.expr(&mut s.value),
            ItemKind::Enum(e) => {
                for v in &mut e.variants {
                    if let Some(x) = &mut v.value {
                        self.expr(x);
                    }
                }
            }
            ItemKind::Union(_)
            | ItemKind::Macro(_)
            | ItemKind::MacroInvocation(_)
            | ItemKind::CfgIf(_)
            | ItemKind::Error => {}
        }
    }

    fn members(&mut self, members: Vec<Member>) -> Vec<Member> {
        let mut out = Vec::with_capacity(members.len());
        for mut m in members {
            if let MemberKind::CfgIf(c) = m.kind {
                let chosen = self.select(c);
                out.extend(self.members(chosen));
                continue;
            }
            match &mut m.kind {
                MemberKind::Fn(f) | MemberKind::Ctor(f) => self.fn_decl(f),
                MemberKind::Field(f) => {
                    if let Some(d) = &mut f.default {
                        self.expr(d);
                    }
                }
                MemberKind::Const(c) => self.expr(&mut c.value),
                MemberKind::Tie(_)
                | MemberKind::TypeAlias { .. }
                | MemberKind::CfgIf(_)
                | MemberKind::Error => {}
            }
            out.push(m);
        }
        out
    }

    fn fn_decl(&mut self, f: &mut FnDecl) {
        let before = self.dropped.len();
        for p in &mut f.params {
            if let Some(d) = &mut p.default {
                self.expr(d);
            }
        }
        if let Some(b) = &mut f.base_init {
            for a in &mut b.args {
                self.expr(a);
            }
        }
        if let Some(body) = &mut f.body {
            self.block(body);
        }
        f.part_left_out = self.dropped.len() > before;
    }

    fn block(&mut self, b: &mut Block) {
        b.stmts = self.stmts(std::mem::take(&mut b.stmts));
    }

    /// The cases the `#if` keeps, put with the ones of the `switch` it is in.
    fn cases(
        &mut self,
        c: CfgIf<SwitchCase>,
        arms: &mut Vec<SwitchArm>,
        defaults: &mut Vec<SwitchDefault>,
    ) {
        for case in self.select(c) {
            match case {
                SwitchCase::Arm(arm) => arms.push(arm),
                SwitchCase::Default(d) => defaults.push(d),
                SwitchCase::CfgIf(c) => self.cases(c, arms, defaults),
                SwitchCase::Error => {}
            }
        }
    }

    fn stmts(&mut self, stmts: Vec<Stmt>) -> Vec<Stmt> {
        let mut out = Vec::with_capacity(stmts.len());
        for mut s in stmts {
            if let StmtKind::CfgIf(c) = s.kind {
                let chosen = self.select(c);
                out.extend(self.stmts(chosen));
                continue;
            }
            self.stmt(&mut s);
            out.push(s);
        }
        out
    }

    fn stmt(&mut self, s: &mut Stmt) {
        match &mut s.kind {
            StmtKind::Let(l) => {
                if let Some(i) = &mut l.init {
                    self.expr(i);
                }
            }
            StmtKind::Assign { target, value, .. } => {
                self.expr(target);
                self.expr(value);
            }
            StmtKind::Expr(e) => self.expr(e),
            StmtKind::While(w) => {
                self.expr(&mut w.cond);
                self.block(&mut w.body);
            }
            StmtKind::For(f) => {
                if let Some(n) = &mut f.at_most {
                    self.expr(n);
                }
                self.expr(&mut f.iter);
                if let Some(all) = &mut f.into {
                    self.expr(all);
                }
                self.block(&mut f.body);
            }
            StmtKind::FieldFor(f) => self.block(&mut f.body),
            StmtKind::Defer(inner) => self.stmt(inner),
            StmtKind::Parallel { at_most, body } => {
                if let Some(n) = at_most {
                    self.expr(n);
                }
                self.block(body);
            }
            StmtKind::Profile(p) => {
                self.expr(&mut p.name);
                self.block(&mut p.body);
            }
            StmtKind::Item(item) => {
                // A nested `#if` item was spliced by the statement list; this is one item.
                self.item(item);
            }
            StmtKind::CfgIf(_) | StmtKind::Macro(_) | StmtKind::Ignore | StmtKind::Error => {}
        }
    }

    fn expr(&mut self, e: &mut Expr) {
        match &mut e.kind {
            ExprKind::DotInfer { init: Some(fields), .. }
            | ExprKind::DotLit(fields)
            | ExprKind::StructLit { fields, .. } => {
                for f in fields {
                    self.expr(&mut f.value);
                }
            }
            ExprKind::ArrayLit(xs) | ExprKind::Tuple(xs) => {
                for x in xs {
                    self.expr(x);
                }
            }
            ExprKind::Call { callee, args } => {
                self.expr(callee);
                for a in args {
                    self.expr(a);
                }
            }
            ExprKind::Intrinsic { args, .. } => {
                for a in args {
                    self.expr(a);
                }
            }
            ExprKind::Index { base: a, index: b } | ExprKind::Pair { key: a, value: b } => {
                self.expr(a);
                self.expr(b);
            }
            ExprKind::Field { base, .. } => self.expr(base),
            ExprKind::Unary { operand, .. } => self.expr(operand),
            ExprKind::Binary { lhs, rhs, .. } => {
                self.expr(lhs);
                self.expr(rhs);
            }
            ExprKind::Cast { expr, .. }
            | ExprKind::Ref { expr, .. }
            | ExprKind::Deref(expr)
            | ExprKind::Move(expr) => self.expr(expr),
            ExprKind::Range { start, end, .. } => {
                for x in [start, end].into_iter().flatten() {
                    self.expr(x);
                }
            }
            ExprKind::Or { expr, clause } => {
                self.expr(expr);
                match clause.as_mut() {
                    OrClause::Value(v) => self.expr(v),
                    OrClause::Block { body, .. } => self.block(body),
                    OrClause::Ignore(_) | OrClause::Unreachable(_) => {}
                }
            }
            ExprKind::Block(b) | ExprKind::Unsafe(b) => self.block(b),
            ExprKind::Closure(c) => self.block(&mut c.body),
            ExprKind::If(i) => {
                self.expr(&mut i.cond);
                self.block(&mut i.then);
                if let Some(e) = &mut i.else_branch {
                    self.expr(e);
                }
            }
            ExprKind::Switch(s) => {
                self.expr(&mut s.subject);
                // From the last, so that each is put where it was counted to stand.
                let conditional = std::mem::take(&mut s.conditional);
                let mut defaults: Vec<_> =
                    s.default.take().into_iter().chain(s.again.drain(..)).collect();
                for (at, c) in conditional.into_iter().rev() {
                    let mut arms = Vec::new();
                    self.cases(c, &mut arms, &mut defaults);
                    s.arms.splice(at..at, arms);
                }
                // As they are written: the first is the `switch`'s.
                defaults.sort_by_key(|d| d.at.start);
                let mut defaults = defaults.into_iter();
                s.default = defaults.next();
                s.again = defaults.collect();
                for arm in &mut s.arms {
                    for pat in &mut arm.patterns {
                        if let CasePat::Value(v) = pat {
                            self.expr(v);
                        }
                    }
                    self.block(&mut arm.body);
                }
                for d in s.default.iter_mut().chain(&mut s.again) {
                    self.block(&mut d.body);
                }
            }
            ExprKind::Return(Some(v)) => self.expr(v),
            _ => {}
        }
    }
}
