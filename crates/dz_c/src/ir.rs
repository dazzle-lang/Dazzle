//! The lowered form of a body: what `dz_c` decides before it prints anything (T-0338).
//!
//! Everything C++ did by itself for the C++ backend is explicit here: every drop is a statement at
//! the exit it runs on, every temporary a named local, every call a call of one concrete
//! function. It stays shaped like the source — blocks, loops, `if` — rather than a graph of
//! basic blocks, so the C printed from it reads like the program and steps well in a
//! debugger. A later backend that does not go through C (Cranelift, an interpreter; D-0145)
//! would read this rather than the HIR.
//!
//! Types are C type names: the prototype keeps them as text, since everything about a type
//! a C compiler needs is in the definitions `types.rs` writes.

use std::fmt::Write;

/// An expression with no effect but its calls: everything that had to run first has been
/// lifted into statements before it.
#[derive(Clone, Debug)]
pub enum Expr {
    /// A literal, a name, or anything else already C text. Never a call, which text hides from
    /// what puts calls in order ([`Expr::has_call`]): `raw` checks it.
    Raw(String),
    Field(Box<Expr>, String),
    /// `p->f`.
    Arrow(Box<Expr>, String),
    Index(Box<Expr>, Box<Expr>),
    Deref(Box<Expr>),
    /// The value of a place with no address (`storage::without_address`), which prints as the
    /// place: whoever wants an address makes a temporary of it.
    Read(Box<Expr>),
    Addr(Box<Expr>),
    Unary(&'static str, Box<Expr>),
    Binary(&'static str, Box<Expr>, Box<Expr>),
    Cast(String, Box<Expr>),
    Call(String, Vec<Expr>),
    /// A call through a function pointer.
    CallPtr(Box<Expr>, Vec<Expr>),
    /// `(T){ a, b }`, a C99 compound literal.
    Compound(String, Vec<Expr>),
    /// `.f = e`, a designated initialiser: a part of a [`Expr::Compound`] alone. The path has
    /// its first dot, `.u.v2.text`.
    Init(String, Box<Expr>),
    /// `{ a, b }`, the braces of an array within an initialiser.
    Braces(Vec<Expr>),
    /// `c ? a : b`, only ever over operands with no effects.
    Cond(Box<Expr>, Box<Expr>, Box<Expr>),
}

impl Expr {
    pub fn raw(s: impl Into<String>) -> Expr {
        let s = s.into();
        debug_assert!(!text_calls(&s), "a call hidden in C text: `{s}`");
        Expr::Raw(s)
    }

    /// C text that calls something and is no call to what puts them in order: the heap's
    /// placement, whose function returns the address of a constant, and `DZ_VAR`, a macro.
    pub fn constant(s: impl Into<String>) -> Expr {
        Expr::Raw(s.into())
    }

    pub fn init(path: impl Into<String>, e: Expr) -> Expr {
        Expr::Init(path.into(), Box::new(e))
    }

    /// What stands where the compiler knows nothing comes. Written here alone, as what ends a
    /// body is told by it: a second spelling had a frame unlinked after it, which gcc took for
    /// a way to the end of the function (T-0864).
    pub fn unreachable() -> Expr {
        Expr::raw("dz_unreachable()")
    }

    pub fn is_unreachable(&self) -> bool {
        matches!(self, Expr::Raw(r) if r == "dz_unreachable()")
    }

    pub fn call(name: impl Into<String>, args: Vec<Expr>) -> Expr {
        Expr::Call(name.into(), args)
    }

    pub fn field(self, name: impl Into<String>) -> Expr {
        Expr::Field(Box::new(self), name.into())
    }

    pub fn arrow(self, name: impl Into<String>) -> Expr {
        Expr::Arrow(Box::new(self), name.into())
    }

    /// `&e`, folding `&*p` to `p`.
    pub fn addr(self) -> Expr {
        match self {
            Expr::Deref(p) => *p,
            e => Expr::Addr(Box::new(e)),
        }
    }

    /// `*e`, folding `*&x` to `x`.
    pub fn deref(self) -> Expr {
        match self {
            Expr::Addr(p) => *p,
            e => Expr::Deref(Box::new(e)),
        }
    }

    pub fn binary(op: &'static str, a: Expr, b: Expr) -> Expr {
        Expr::Binary(op, Box::new(a), Box::new(b))
    }

    pub fn cast(ty: impl Into<String>, e: Expr) -> Expr {
        Expr::Cast(ty.into(), Box::new(e))
    }

    /// Whether evaluating it calls a function, which may have effects. Text already C
    /// (`Raw`) is a name or a literal, which `raw` checks.
    pub fn has_call(&self) -> bool {
        match self {
            Expr::Raw(_) => false,
            Expr::Call(..) | Expr::CallPtr(..) => true,
            Expr::Field(b, _)
            | Expr::Arrow(b, _)
            | Expr::Deref(b)
            | Expr::Read(b)
            | Expr::Addr(b)
            | Expr::Unary(_, b)
            | Expr::Cast(_, b)
            | Expr::Init(_, b) => b.has_call(),
            Expr::Index(a, b) | Expr::Binary(_, a, b) => a.has_call() || b.has_call(),
            Expr::Compound(_, parts) | Expr::Braces(parts) => parts.iter().any(Expr::has_call),
            Expr::Cond(a, b, c) => a.has_call() || b.has_call() || c.has_call(),
        }
    }

    /// Is this a name, a literal or a field of one: something that can be read twice, or
    /// after other code, and give the same value?
    pub fn is_simple(&self) -> bool {
        match self {
            Expr::Raw(_) => true,
            Expr::Field(b, _) => b.is_simple(),
            // `*self`: a method's object, which nothing in its body points elsewhere.
            Expr::Deref(b) => matches!(**b, Expr::Raw(_)),
            _ => false,
        }
    }

    pub fn print(&self, out: &mut String) {
        match self {
            Expr::Raw(s) => out.push_str(s),
            Expr::Field(b, f) => {
                b.print_operand(out);
                let _ = write!(out, ".{f}");
            }
            Expr::Arrow(b, f) => {
                b.print_operand(out);
                let _ = write!(out, "->{f}");
            }
            Expr::Index(b, i) => {
                b.print_operand(out);
                out.push('[');
                i.print(out);
                out.push(']');
            }
            Expr::Read(e) => e.print(out),
            Expr::Deref(e) => {
                out.push('*');
                e.print_operand(out);
            }
            Expr::Addr(e) => {
                out.push('&');
                e.print_operand(out);
            }
            Expr::Unary(op, e) => {
                out.push_str(op);
                e.print_operand(out);
            }
            Expr::Binary(op, a, b) => {
                // `a + b + c` is `(a + b) + c` in C, so a sum of a thousand terms is not a
                // thousand brackets deep, which clang and MSVC refuse (T-0820). No other pair of
                // operators goes without: `a && b || c` is warned of.
                match &**a {
                    Expr::Binary(before, ..) if before == op && CHAINS.contains(op) => a.print(out),
                    _ => a.print_operand(out),
                }
                let _ = write!(out, " {op} ");
                b.print_operand(out);
            }
            Expr::Cast(t, e) => {
                let _ = write!(out, "({t})");
                e.print_operand(out);
            }
            Expr::Call(f, args) => {
                out.push_str(f);
                print_args(out, args);
            }
            // `(x.vt->max)(…)`: a slot or a field of a name that is a macro with arguments in
            // a C library's header, `max`, `trunc`, was read as the macro (T-1371).
            Expr::CallPtr(f, args) if matches!(**f, Expr::Field(..) | Expr::Arrow(..)) => {
                out.push('(');
                f.print(out);
                out.push(')');
                print_args(out, args);
            }
            Expr::CallPtr(f, args) => {
                f.print_operand(out);
                print_args(out, args);
            }
            Expr::Compound(t, parts) => {
                let _ = write!(out, "({t}){{ ");
                for (i, p) in parts.iter().enumerate() {
                    if i > 0 {
                        out.push_str(", ");
                    }
                    p.print(out);
                }
                if parts.is_empty() {
                    out.push('0');
                }
                out.push_str(" }");
            }
            Expr::Init(path, e) => {
                let _ = write!(out, "{path} = ");
                e.print(out);
            }
            Expr::Braces(parts) => {
                out.push_str("{ ");
                for (i, p) in parts.iter().enumerate() {
                    if i > 0 {
                        out.push_str(", ");
                    }
                    p.print(out);
                }
                out.push_str(" }");
            }
            Expr::Cond(c, a, b) => {
                c.print_operand(out);
                out.push_str(" ? ");
                a.print_operand(out);
                out.push_str(" : ");
                b.print_operand(out);
            }
        }
    }

    /// Printed as an operand of another expression: parenthesised unless it binds tighter
    /// than anything around it.
    fn print_operand(&self, out: &mut String) {
        if let Expr::Read(e) = self {
            return e.print_operand(out);
        }
        let tight = matches!(
            self,
            Expr::Raw(_) | Expr::Field(..) | Expr::Arrow(..) | Expr::Index(..) | Expr::Call(..)
        ) && !matches!(self, Expr::Raw(s) if s.starts_with('-'));
        if tight {
            self.print(out);
        } else {
            out.push('(');
            self.print(out);
            out.push(')');
        }
    }

    pub fn text(&self) -> String {
        let mut s = String::new();
        self.print(&mut s);
        s
    }
}

/// The operators whose chains, `a + b + c`, are written with no brackets.
const CHAINS: &[&str] = &["+", "*", "&&", "||", "&", "|", "^"];

/// What C text may call: a macro or a function with no effect, whose value is the same whenever it
/// is asked for, and what ends the program.
const PURE: &[&str] = &[
    "sizeof",
    "_Alignof",
    "INT64_C",
    "UINT64_C",
    "dz_str_of",
    "dz_passes_inclusive",
    "dz_unreachable",
    "dz_panic_at",
];

/// Whether C text has a call in it but one of [`PURE`]: a name with a `(` straight after it. What
/// is within quotes is text.
fn text_calls(s: &str) -> bool {
    let b = s.as_bytes();
    let word = |c: u8| c.is_ascii_alphanumeric() || c == b'_';
    let mut quote = None;
    let mut i = 0;
    while i < b.len() {
        match (quote, b[i]) {
            (Some(_), b'\\') => i += 1,
            (Some(q), c) if c == q => quote = None,
            (Some(_), _) => {}
            (None, c @ (b'"' | b'\'')) => quote = Some(c),
            (None, b'(') if i > 0 && word(b[i - 1]) => {
                let from = b[..i].iter().rposition(|c| !word(*c)).map_or(0, |p| p + 1);
                if !PURE.contains(&&s[from..i]) {
                    return true;
                }
            }
            _ => {}
        }
        i += 1;
    }
    false
}

fn print_args(out: &mut String, args: &[Expr]) {
    out.push('(');
    for (i, a) in args.iter().enumerate() {
        if i > 0 {
            out.push_str(", ");
        }
        a.print(out);
    }
    out.push(')');
}

#[derive(Clone, Debug)]
pub enum Stmt {
    /// `T name = init;`, or `T name;` left for a later assignment.
    Decl {
        ty: String,
        name: String,
        init: Option<Expr>,
    },
    /// `place op value;`, `op` being `=`, `+=`, ….
    Assign {
        place: Expr,
        op: &'static str,
        value: Expr,
    },
    Expr(Expr),
    If {
        cond: Expr,
        then: Vec<Stmt>,
        els: Vec<Stmt>,
    },
    /// `for (;;) { body }`. `brk` and `cont` name labels when a `break` or `continue` from
    /// further in must reach this loop, which C's own can only do from directly inside.
    Loop {
        body: Vec<Stmt>,
        brk: Option<String>,
        cont: Option<String>,
    },
    /// A counted loop, `for (init; cond; step)`, so that `continue` runs the step.
    For {
        init: Box<Stmt>,
        cond: Expr,
        step: Expr,
        body: Vec<Stmt>,
        brk: Option<String>,
        cont: Option<String>,
    },
    Break,
    Continue,
    Goto(String),
    Return(Option<Expr>),
    Block(Vec<Stmt>),
    /// `switch (subject) { case …: … }`; every case ends in `break` unless it diverges.
    /// `closed` when the cases cover every value the subject can hold, a union's tag: with
    /// no `default`, the last case is the default too.
    Switch {
        subject: Expr,
        cases: Vec<(Vec<Expr>, Vec<Stmt>)>,
        default: Option<Vec<Stmt>>,
        closed: bool,
    },
    /// `#line N "file"` before the statement that follows (spec §16.3).
    Line(u32, String),
    /// What follows in this list is not reached, for an expression that never gives a value was
    /// evaluated here, `f(panic!())`. Not written: only the lowering reads it (T-1496).
    Unreached,
}

/// What the trace frame's line is set with, `dz_tf.line = N`, before a statement's `#line`.
pub const TRACE_LINE: &str = "dz_tf.line = ";

/// What a profiled build sets the line memory is charged to with (T-0511), `dz_prof_at = …`,
/// before a statement's `#line`.
pub const PROFILE_LINE: &str = "dz_prof_at = &";

/// Leaves out of a body the [`PROFILE_LINE`]s nothing is called after before the next: what
/// calls nothing allocates nothing. Text already C counts as a call where it has a bracket in
/// it, so one too many may stay, never one too few.
pub fn drop_idle_lines(stmts: &mut Vec<Stmt>) {
    fn is_line(s: &Stmt) -> bool {
        matches!(s, Stmt::Expr(Expr::Raw(t)) if t.starts_with(PROFILE_LINE))
    }
    fn calls(e: &Expr) -> bool {
        match e {
            Expr::Raw(t) => t.contains('('),
            Expr::Call(..) | Expr::CallPtr(..) => true,
            Expr::Field(b, _)
            | Expr::Arrow(b, _)
            | Expr::Deref(b)
            | Expr::Read(b)
            | Expr::Addr(b)
            | Expr::Unary(_, b)
            | Expr::Cast(_, b)
            | Expr::Init(_, b) => calls(b),
            Expr::Index(a, b) | Expr::Binary(_, a, b) => calls(a) || calls(b),
            Expr::Compound(_, parts) | Expr::Braces(parts) => parts.iter().any(calls),
            Expr::Cond(a, b, c) => calls(a) || calls(b) || calls(c),
        }
    }
    /// Whether something is called in `stmts` before a line of their own: `None` where neither
    /// is met.
    fn first(stmts: &[Stmt]) -> Option<bool> {
        stmts.iter().find_map(|s| {
            if is_line(s) {
                return Some(false);
            }
            let here = match s {
                Stmt::Decl { init, .. } => init.as_ref().is_some_and(calls),
                Stmt::Assign { place, value, .. } => calls(place) || calls(value),
                Stmt::Expr(e) => calls(e),
                Stmt::Return(v) => v.as_ref().is_some_and(calls),
                Stmt::If { cond, .. } => calls(cond),
                // Its condition runs again after its body, whose last line would be charged.
                Stmt::For { init, cond, step, .. } => {
                    first(std::slice::from_ref(init)) == Some(true) || calls(cond) || calls(step)
                }
                Stmt::Switch { subject, .. } => calls(subject),
                Stmt::Loop { .. }
                | Stmt::Block(_)
                | Stmt::Line(..)
                | Stmt::Goto(_)
                | Stmt::Unreached
                | Stmt::Break
                | Stmt::Continue => false,
            };
            if here {
                return Some(true);
            }
            let inside: Vec<&[Stmt]> = match s {
                Stmt::If { then, els, .. } => vec![then, els],
                Stmt::Loop { body, .. } | Stmt::For { body, .. } | Stmt::Block(body) => vec![body],
                Stmt::Switch { cases, default, .. } => {
                    cases.iter().map(|(_, b)| b.as_slice()).chain(default.as_deref()).collect()
                }
                _ => Vec::new(),
            };
            // A branch with no line of its own goes on to what follows the statement, so only
            // a call found stops the search.
            inside.into_iter().any(|b| first(b) == Some(true)).then_some(true)
        })
    }
    let mut idle: Vec<bool> = (0..stmts.len())
        .map(|i| is_line(&stmts[i]) && first(&stmts[i + 1..]) != Some(true))
        .collect();
    let mut at = idle.drain(..);
    stmts.retain(|_| !at.next().unwrap_or(false));
    for s in stmts {
        match s {
            Stmt::If { then, els, .. } => {
                drop_idle_lines(then);
                drop_idle_lines(els);
            }
            Stmt::Loop { body, .. } | Stmt::For { body, .. } | Stmt::Block(body) => {
                drop_idle_lines(body);
            }
            Stmt::Switch { cases, default, .. } => {
                for (_, b) in cases {
                    drop_idle_lines(b);
                }
                if let Some(d) = default {
                    drop_idle_lines(d);
                }
            }
            _ => {}
        }
    }
}

pub fn print_block(stmts: &[Stmt], indent: usize, out: &mut String) {
    block(stmts, indent, out, &mut Anchor::default());
}

/// The last `#line` printed, and whether a C line has been printed under it since.
///
/// A `#line N` names the line after it only: the C line after that is `N + 1` to a C
/// compiler. A statement that lowers to more than one C statement, a call's arguments put in
/// locals first, would have its later ones reported on the lines after it, and on the
/// `print!` two lines down rather than the array literal MSVC refused (T-0739). So each C
/// statement after the first under a `#line` is anchored to it again.
///
/// The file is named where it changes, so once in a body: a `#line` with none keeps the one
/// before it (C11 §6.10.4), and most of a debug build's C was the same path again (T-1578).
#[derive(Default)]
struct Anchor<'a> {
    line: Option<(u32, &'a str)>,
    used: bool,
    /// How many long chains of `else if` have been printed: each has a label of its own.
    chains: usize,
}

/// How many `else if` may each be nested in the `else` before it. A longer chain is written side
/// by side: MSVC stops at 128 blocks in one another and clang at 256 brackets (T-0820).
const NESTED: usize = 16;

/// One `else if`: the `if` an `else` comes to, with the statements around it.
struct Step<'a> {
    /// Its line, and what its condition is worked out in.
    before: &'a [Stmt],
    cond: &'a Expr,
    then: &'a [Stmt],
    els: &'a [Stmt],
    /// The drops of what the condition was worked out in.
    after: &'a [Stmt],
}

fn else_if(els: &[Stmt]) -> Option<Step<'_>> {
    if let [Stmt::Block(b)] = els {
        return else_if(b);
    }
    let at = els.iter().rposition(|s| matches!(s, Stmt::If { .. }))?;
    let (before, rest) = els.split_at(at);
    match rest {
        [Stmt::If { cond, then, els }, after @ ..] => Some(Step { before, cond, then, els, after }),
        _ => None,
    }
}

/// Whether nothing after `stmts` is reached from them.
fn leaves(stmts: &[Stmt]) -> bool {
    match stmts.last() {
        Some(Stmt::Block(b)) => leaves(b),
        Some(Stmt::If { then, els, .. }) => leaves(then) && leaves(els),
        Some(Stmt::Expr(e)) => e.is_unreachable(),
        Some(Stmt::Return(_) | Stmt::Goto(_) | Stmt::Break | Stmt::Continue | Stmt::Unreached) => {
            true
        }
        _ => false,
    }
}

/// Whether a chain of `else if` is longer than [`NESTED`].
fn is_long(mut els: &[Stmt]) -> bool {
    for _ in 0..NESTED {
        match else_if(els) {
            Some(step) => els = step.els,
            None => return false,
        }
    }
    true
}

impl<'a> Anchor<'a> {
    /// Before a statement starts a C line: `#line` again if the last one's line is used.
    fn next_line(&mut self, out: &mut String) {
        if let (true, Some((n, _))) = (self.used, self.line) {
            let _ = writeln!(out, "#line {n}");
        }
        self.used = true;
    }
}

fn block<'a>(stmts: &'a [Stmt], indent: usize, out: &mut String, at: &mut Anchor<'a>) {
    for s in stmts {
        print_stmt(s, indent, out, at);
    }
}

fn pad(indent: usize, out: &mut String) {
    for _ in 0..indent {
        out.push_str("    ");
    }
}

fn print_stmt<'a>(s: &'a Stmt, indent: usize, out: &mut String, at: &mut Anchor<'a>) {
    match s {
        Stmt::Line(..) => {}
        // The trace frame's line, set before the next statement's `#line`: no C compiler
        // reports a mistake in it, and anchoring it would put a second `#line` on every line.
        Stmt::Expr(Expr::Raw(t)) if t.starts_with(TRACE_LINE) || t.starts_with(PROFILE_LINE) => {}
        // A bare `{` has nothing in it to report; the statements inside are anchored.
        Stmt::Block(_) => at.used = true,
        _ => at.next_line(out),
    }
    match s {
        Stmt::Line(n, file) => {
            let _ = match at.line {
                Some((_, named)) if named == file => writeln!(out, "#line {n}"),
                _ => writeln!(out, "#line {n} \"{file}\""),
            };
            at.line = Some((*n, file));
            at.used = false;
        }
        Stmt::Decl { ty, name, init } => {
            pad(indent, out);
            let _ = write!(out, "{ty} {name}");
            if let Some(i) = init {
                out.push_str(" = ");
                i.print(out);
            }
            out.push_str(";\n");
        }
        Stmt::Assign { place, op, value } => {
            pad(indent, out);
            place.print(out);
            let _ = write!(out, " {op} ");
            value.print(out);
            out.push_str(";\n");
        }
        Stmt::Expr(e) => {
            pad(indent, out);
            e.print(out);
            out.push_str(";\n");
        }
        // `if (a) { …; goto end_0; } if (b) { …; goto end_1; } … end_1:; end_0:;`, in a block for
        // what the conditions are worked out in. What a step does after its `if` follows its
        // label, so each branch goes on to what is owed for the conditions before it, last first.
        Stmt::If { cond, then, els } if is_long(els) => {
            at.chains += 1;
            let chain = at.chains;
            pad(indent, out);
            out.push_str("{\n");
            let (mut cond, mut then, mut els) = (cond, &then[..], &els[..]);
            // The label to jump to, and whether one does; and what each label is followed by.
            let mut label = 0;
            let mut used = false;
            let mut owed: Vec<(Option<usize>, &[Stmt])> = Vec::new();
            loop {
                pad(indent + 1, out);
                out.push_str("if (");
                cond.print(out);
                out.push_str(") {\n");
                block(then, indent + 2, out, at);
                // MSVC warns of a statement nothing reaches, and every compiler of a label.
                if !leaves(then) {
                    used = true;
                    pad(indent + 2, out);
                    let _ = writeln!(out, "goto dz_chain_{chain}_{label};");
                }
                pad(indent + 1, out);
                out.push_str("}\n");
                let Some(step) = else_if(els) else { break };
                if !step.after.is_empty() {
                    owed.push((used.then_some(label), step.after));
                    label += 1;
                    used = false;
                }
                block(step.before, indent + 1, out, at);
                at.next_line(out);
                (cond, then, els) = (step.cond, step.then, step.els);
            }
            block(els, indent + 1, out, at);
            let end = |label: Option<usize>, out: &mut String| {
                if let Some(label) = label {
                    pad(indent + 1, out);
                    let _ = writeln!(out, "dz_chain_{chain}_{label}:;");
                }
            };
            end(used.then_some(label), out);
            for (label, after) in owed.into_iter().rev() {
                block(after, indent + 1, out, at);
                end(label, out);
            }
            pad(indent, out);
            out.push_str("}\n");
        }
        Stmt::If { cond, then, els } => {
            pad(indent, out);
            out.push_str("if (");
            cond.print(out);
            out.push_str(") {\n");
            block(then, indent + 1, out, at);
            pad(indent, out);
            if els.is_empty() {
                out.push_str("}\n");
            } else {
                out.push_str("} else {\n");
                block(els, indent + 1, out, at);
                pad(indent, out);
                out.push_str("}\n");
            }
        }
        Stmt::Loop { body, brk, cont } => {
            pad(indent, out);
            out.push_str("for (;;) {\n");
            block(body, indent + 1, out, at);
            if let Some(c) = cont {
                pad(indent + 1, out);
                let _ = writeln!(out, "{c}:;");
            }
            pad(indent, out);
            out.push_str("}\n");
            if let Some(b) = brk {
                pad(indent, out);
                let _ = writeln!(out, "{b}:;");
            }
        }
        Stmt::For { init, cond, step, body, brk, cont } => {
            // The loop variable is declared outside the `for`, so the C stays C89-shaped
            // enough for every compiler's debugger to show it.
            pad(indent, out);
            out.push_str("{\n");
            print_stmt(init, indent + 1, out, at);
            at.next_line(out);
            pad(indent + 1, out);
            out.push_str("for (; ");
            cond.print(out);
            out.push_str("; ");
            step.print(out);
            out.push_str(") {\n");
            block(body, indent + 2, out, at);
            if let Some(c) = cont {
                pad(indent + 2, out);
                let _ = writeln!(out, "{c}:;");
            }
            pad(indent + 1, out);
            out.push_str("}\n");
            pad(indent, out);
            out.push_str("}\n");
            if let Some(b) = brk {
                pad(indent, out);
                let _ = writeln!(out, "{b}:;");
            }
        }
        Stmt::Unreached => {}
        Stmt::Break => {
            pad(indent, out);
            out.push_str("break;\n");
        }
        Stmt::Continue => {
            pad(indent, out);
            out.push_str("continue;\n");
        }
        Stmt::Goto(l) => {
            pad(indent, out);
            let _ = writeln!(out, "goto {l};");
        }
        Stmt::Return(v) => {
            pad(indent, out);
            match v {
                Some(v) => {
                    out.push_str("return ");
                    v.print(out);
                    out.push_str(";\n");
                }
                None => out.push_str("return;\n"),
            }
        }
        Stmt::Block(b) => {
            pad(indent, out);
            out.push_str("{\n");
            block(b, indent + 1, out, at);
            pad(indent, out);
            out.push_str("}\n");
        }
        Stmt::Switch { subject, cases, default, closed } => {
            pad(indent, out);
            out.push_str("switch (");
            subject.print(out);
            out.push_str(") {\n");
            let last = cases.len().wrapping_sub(1);
            for (i, (values, body)) in cases.iter().enumerate() {
                // A union's `switch` with no `default` covers every case (spec §10.3), so
                // its last case is the default too, and C's compilers see no test that
                // cannot fail (T-0222). Not an enum's: one from C can hold a value no
                // variant names, which reaches the `dz_unreachable` after the switch.
                if default.is_none() && *closed && i == last {
                    pad(indent, out);
                    out.push_str("default:\n");
                }
                for v in values {
                    pad(indent, out);
                    out.push_str("case ");
                    v.print(out);
                    out.push_str(":\n");
                }
                pad(indent + 1, out);
                out.push_str("{\n");
                block(body, indent + 2, out, at);
                pad(indent + 1, out);
                out.push_str("}\n");
                pad(indent + 1, out);
                out.push_str("break;\n");
            }
            if let Some(d) = default {
                pad(indent, out);
                out.push_str("default:\n");
                pad(indent + 1, out);
                out.push_str("{\n");
                block(d, indent + 2, out, at);
                pad(indent + 1, out);
                out.push_str("}\n");
                pad(indent + 1, out);
                out.push_str("break;\n");
            }
            pad(indent, out);
            out.push_str("}\n");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn decl(name: &str) -> Stmt {
        Stmt::Decl { ty: "float".into(), name: name.into(), init: Some(Expr::raw("0.0f")) }
    }

    /// Each C statement after the first under a `#line` is anchored to it again, so a C
    /// compiler places it on that line, not the lines after (T-0739); the trace frame's line,
    /// set before the next `#line`, and a bare `{` are not.
    fn ladder(steps: usize) -> Stmt {
        let one = |n: usize| (Expr::raw(format!("x == {n}")), vec![decl(&format!("t_{n}"))]);
        let mut els = vec![decl("last")];
        for n in (0..steps).rev() {
            let (cond, then) = one(n);
            els = vec![Stmt::Block(vec![decl(&format!("c_{n}")), Stmt::If { cond, then, els }])];
        }
        els.remove(0)
    }

    fn deepest(c: &str) -> usize {
        let mut depth = 0usize;
        let step = |b: u8| {
            depth = if matches!(b, b'{' | b'(') { depth + 1 } else { depth };
            depth -= usize::from(matches!(b, b'}' | b')'));
            depth
        };
        c.bytes().map(step).max().unwrap_or(0)
    }

    #[test]
    fn a_long_chain_of_else_ifs_is_written_side_by_side() {
        let print = |s: Stmt| {
            let mut out = String::new();
            print_block(&[s], 0, &mut out);
            out
        };
        assert!(!print(ladder(NESTED)).contains("goto"));
        let (some, more) = (print(ladder(100)), print(ladder(1000)));
        assert_eq!(deepest(&some), deepest(&more));
        // Each step is as long as the one before it, not indented further.
        assert!(more.len() < some.len() * 11, "{} and {}", some.len(), more.len());
        assert_eq!(more.matches("goto dz_chain_1_0;").count(), 1000);
        assert_eq!(more.matches("dz_chain_1_0:;").count(), 1);
    }

    /// What a condition was worked out in is dropped whichever later branch runs, and by none
    /// before it: the drops are after the labels, last first.
    #[test]
    fn a_long_chain_drops_what_its_conditions_made() {
        let call = |n: usize| Stmt::Expr(Expr::call("drop", vec![Expr::raw(n.to_string())]));
        let mut els = vec![decl("last")];
        for n in (0..20).rev() {
            let cond = Expr::raw(format!("x == {n}"));
            let then = vec![decl(&format!("t_{n}"))];
            els = vec![decl(&format!("c_{n}")), Stmt::If { cond, then, els }, call(n)];
        }
        let mut out = String::new();
        print_block(&els, 0, &mut out);
        let at = |s: &str| out.find(s).unwrap_or_else(|| panic!("no {s} in\n{out}"));
        // The first condition's own is dropped after the whole chain, as it always was.
        assert!(at("dz_chain_1_0:;") < at("drop(0)"));
        for n in 1..20 {
            assert_eq!(out.matches(&format!("drop({n});")).count(), 1);
            let own = format!("goto dz_chain_1_{n};");
            assert!(at(&format!("x == {n})")) < at(&own));
            // It goes to a label its own drop follows, and the one before it goes past that drop.
            assert!(at(&format!("dz_chain_1_{n}:;")) < at(&format!("drop({n});")));
            assert!(at(&format!("drop({n});")) < at(&format!("dz_chain_1_{}:;", n - 1)));
        }
    }

    /// A call anywhere in an initialiser is seen, which text would hide (T-1220).
    #[test]
    fn a_call_within_an_initialiser_is_seen() {
        let call = || Expr::call("f", vec![]);
        let lit = |v| Expr::Compound("K".into(), vec![Expr::init(".a", v)]);
        assert!(lit(call()).has_call());
        assert!(lit(Expr::Braces(vec![Expr::raw("1"), lit(call())])).has_call());
        assert!(!lit(Expr::Braces(vec![Expr::raw("1")])).has_call());
        assert_eq!(lit(Expr::Braces(vec![call()])).text(), "(K){ .a = { f() } }");
    }

    #[test]
    fn c_text_is_told_from_a_call() {
        for s in ["f(x)", ".a = f()", "(T){ g(1) }", "a + f (1), f(2)", "'\\'', f()"] {
            assert!(text_calls(s), "{s}");
        }
        for s in [
            "(int)(x)",
            "INT64_C(5)",
            "dz_str_of(\"f()\", 3)",
            "'(' + x",
            "sizeof(T)",
            "\"f(\\\"g(\"",
        ] {
            assert!(!text_calls(s), "{s}");
        }
    }

    #[test]
    fn a_chain_of_one_operator_has_no_brackets() {
        let x = || Expr::raw("x");
        let sum = Expr::binary("+", Expr::binary("+", x(), x()), x());
        assert_eq!(sum.text(), "x + x + x");
        assert_eq!(Expr::binary("*", sum, x()).text(), "(x + x + x) * x");
        assert_eq!(Expr::binary("+", x(), Expr::binary("+", x(), x())).text(), "x + (x + x)");
        assert_eq!(Expr::binary("-", Expr::binary("-", x(), x()), x()).text(), "(x - x) - x");
    }

    #[test]
    fn every_statement_a_line_becomes_is_on_that_line() {
        let s = vec![
            Stmt::Line(3, "m.dz".into()),
            decl("t_1"),
            decl("t_2"),
            Stmt::Block(vec![decl("a")]),
            Stmt::Expr(Expr::raw(format!("{TRACE_LINE}4"))),
            Stmt::Line(4, "m.dz".into()),
            decl("b"),
            Stmt::Line(9, "n.dz".into()),
            decl("c"),
        ];
        let mut out = String::new();
        print_block(&s, 0, &mut out);
        assert_eq!(
            out,
            "#line 3 \"m.dz\"\nfloat t_1 = 0.0f;\n#line 3\nfloat t_2 = 0.0f;\n{\n\
             #line 3\n    float a = 0.0f;\n}\ndz_tf.line = 4;\n#line 4\nfloat b = 0.0f;\n\
             #line 9 \"n.dz\"\nfloat c = 0.0f;\n"
        );
    }
}
