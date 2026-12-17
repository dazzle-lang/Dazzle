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
    /// A literal, a name, or anything else already C text.
    Raw(String),
    Field(Box<Expr>, String),
    /// `p->f`.
    Arrow(Box<Expr>, String),
    Index(Box<Expr>, Box<Expr>),
    Deref(Box<Expr>),
    Addr(Box<Expr>),
    Unary(&'static str, Box<Expr>),
    Binary(&'static str, Box<Expr>, Box<Expr>),
    Cast(String, Box<Expr>),
    Call(String, Vec<Expr>),
    /// A call through a function pointer.
    CallPtr(Box<Expr>, Vec<Expr>),
    /// `(T){ a, b }`, a C99 compound literal.
    Compound(String, Vec<Expr>),
    /// `c ? a : b`, only ever over operands with no effects.
    Cond(Box<Expr>, Box<Expr>, Box<Expr>),
}

impl Expr {
    pub fn raw(s: impl Into<String>) -> Expr {
        Expr::Raw(s.into())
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

    /// Is this a name, a literal or a field of one: something that can be read twice, or
    /// after other code, and give the same value?
    /// Whether evaluating it calls a function, which may have effects. Text already C
    /// (`Raw`) is a name or a literal here.
    pub fn has_call(&self) -> bool {
        match self {
            Expr::Raw(_) => false,
            Expr::Call(..) | Expr::CallPtr(..) => true,
            Expr::Field(b, _)
            | Expr::Arrow(b, _)
            | Expr::Deref(b)
            | Expr::Addr(b)
            | Expr::Unary(_, b)
            | Expr::Cast(_, b) => b.has_call(),
            Expr::Index(a, b) | Expr::Binary(_, a, b) => a.has_call() || b.has_call(),
            Expr::Compound(_, parts) => parts.iter().any(Expr::has_call),
            Expr::Cond(a, b, c) => a.has_call() || b.has_call() || c.has_call(),
        }
    }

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
                a.print_operand(out);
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
}

/// What the trace frame's line is set with, `dz_tf.line = N`, before a statement's `#line`.
pub const TRACE_LINE: &str = "dz_tf.line = ";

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
#[derive(Default)]
struct Anchor<'a> {
    line: Option<(u32, &'a str)>,
    used: bool,
}

impl<'a> Anchor<'a> {
    /// Before a statement starts a C line: `#line` again if the last one's line is used.
    fn next_line(&mut self, out: &mut String) {
        if let (true, Some((n, file))) = (self.used, self.line) {
            let _ = writeln!(out, "#line {n} \"{file}\"");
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
        Stmt::Expr(Expr::Raw(t)) if t.starts_with(TRACE_LINE) => {}
        // A bare `{` has nothing in it to report; the statements inside are anchored.
        Stmt::Block(_) => at.used = true,
        _ => at.next_line(out),
    }
    match s {
        Stmt::Line(n, file) => {
            let _ = writeln!(out, "#line {n} \"{file}\"");
            *at = Anchor { line: Some((*n, file)), used: false };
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
        ];
        let mut out = String::new();
        print_block(&s, 0, &mut out);
        assert_eq!(
            out,
            "#line 3 \"m.dz\"\nfloat t_1 = 0.0f;\n#line 3 \"m.dz\"\nfloat t_2 = 0.0f;\n{\n\
             #line 3 \"m.dz\"\n    float a = 0.0f;\n}\ndz_tf.line = 4;\n#line 4 \"m.dz\"\nfloat b = 0.0f;\n"
        );
    }
}
