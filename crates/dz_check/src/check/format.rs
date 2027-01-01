//! `print`, `format` and what a hole in their text may hold (spec §14.3).

use super::*;

/// One `{}` or `{:spec}` of a format string: where it is in the file, its spec (`None` when
/// what is between the braces is not one, which was reported), and its byte range in the
/// literal's text.
struct Hole {
    span: Span,
    spec: Option<String>,
    start: usize,
    end: usize,
}

/// How a formatting macro writes one argument (spec §12.9).
enum FormatWrite {
    /// By its own `Format::format`, called directly.
    Value,
    /// A pointer, by what it points at — a `T`, written by `T`'s `Format` — or as `null`.
    Pointee(Ty),
    /// A pointer under `{:p}`, by its address.
    Address,
}

/// The log's levels (spec §12.9), each a macro and the number of its variant of `std`'s
/// `LogLevel`.
const LOG_MACROS: [&str; 4] = ["log_debug", "log_info", "log_warn", "log_error"];

impl Body<'_, '_> {
    /// `println!("…", args)` and the rest of the formatting macros (spec §12.9).
    ///
    /// The format string is parsed here, so a wrong argument count, an unknown `{:spec}` or
    /// an argument with no `Format` is an ordinary compile error pointing into the literal.
    /// The invocation then lowers to what it means — with no intermediate string and nothing
    /// parsed at run time — as a block: a `Formatter` on the output, and per placeholder the
    /// literal text before it and one `Format::format` call, so each argument is evaluated
    /// as its placeholder is written, left to right.
    pub(super) fn format_macro(&mut self, e: &Expr, name: &Ident, args: &[Expr]) -> Checked {
        let which = name.name.as_str();
        let into = self.format_into.take();
        let string = self.cx.prelude_decl("String", SymbolKind::Struct);
        let result = match which {
            _ if into.is_some() => Ty::Void,
            "panic" => Ty::Never,
            "format" => string.map_or(Ty::Error, Ty::plain),
            _ => Ty::Void,
        };
        let split = args
            .iter()
            .position(|a| matches!(a.kind, ExprKind::Named { .. }))
            .unwrap_or(args.len());
        let (positional, named) = args.split_at(split);
        self.format_named_args(which, named);

        let Some(fmt) = positional.first() else {
            self.cx.error_help(
                codes::BAD_FORMAT_STRING,
                e.span,
                format!("`{which}!` needs a format string"),
                "no format string",
                format!("write `{which}!(\"…\")` (spec §12.9)"),
            );
            return self.mk(e, result, hir::ExprKind::Error);
        };
        // `println!("{}", ..xs)` gives a slice whose length is not known until it runs.
        if let Some(a) = positional[1..].iter().find(|a| spread(a).is_some()) {
            self.cx.error_help(
                codes::BAD_FORMAT_STRING,
                a.span,
                "a format string cannot be checked against a spread",
                "how many values `..` gives is not known here",
                "pass the values one by one, so each `{}` has its own; for however many there \
                 are, write a loop — `for x in xs { print!(\"{} \", x) }` — and a macro that \
                 forwards its arguments repeats them in its pattern (spec §12.9)",
            );
            for a in &positional[1..] {
                self.expr(spread(a).unwrap_or(a), None);
            }
            return self.mk(e, result, hir::ExprKind::Error);
        }
        let checked: Vec<Checked> = positional[1..].iter().map(|a| self.expr(a, None)).collect();
        let mut values: &[Checked] = &checked;
        let mut value_args = &positional[1..];
        // `panic!("…", args…, loc)`: a final `SourceLocation` is where the panic reports it
        // happened, not something to write — which is how `assert` names its caller's line
        // (spec §9.8, §12.7). It cannot be mistaken for a value, since it has no `Format`. The
        // log's place is given the same way.
        let mut loc = None;
        let log = LOG_MACROS.iter().position(|m| *m == which);
        let placed = which == "panic" || log.is_some();
        if placed && values.last().is_some_and(|v| is_source_location(&v.ty)) {
            loc = values.last().map(|v| v.id);
            values = &values[..values.len() - 1];
            value_args = &value_args[..value_args.len() - 1];
        }
        let Some(raw) = format_literal(fmt) else {
            self.expr(fmt, None);
            self.not_a_format_literal(fmt);
            return self.mk(e, result, hir::ExprKind::Error);
        };
        let raw_string = matches!(fmt.kind, ExprKind::RawStr(_));
        let Some(holes) = self.format_holes(fmt, raw) else {
            return self.mk(e, result, hir::ExprKind::Error);
        };
        if holes.iter().any(|h| h.spec.is_none()) {
            let args: Vec<Span> = value_args.iter().map(|a| a.span).collect();
            self.names_in_format(which, fmt, raw, &holes, &args, loc.is_some());
            return self.mk(e, result, hir::ExprKind::Error);
        }
        let typed: Vec<(Span, Ty)> = values
            .iter()
            .zip(value_args)
            .map(|(v, a)| (a.span, self.subst(&v.ty).defaulted()))
            .collect();
        // One that never gives a value ends the invocation: those before it are evaluated, and
        // nothing is written (T-1496).
        if let Some(last) = typed.iter().position(|(_, t)| matches!(t, Ty::Never)) {
            if typed[..last].iter().any(|(_, t)| t.mentions_error()) {
                return self.mk(e, result, hir::ExprKind::Error);
            }
            let mut stmts = Vec::with_capacity(last + 1);
            for (v, (at, t)) in values.iter().zip(&typed).take(last) {
                let kind = hir::ExprKind::Ref { mutable: false, place: v.id, temporary: true };
                let read = self.hir.expr(*at, Ty::reference(false, t.clone()), kind).id;
                stmts
                    .push(self.hir.stmt(*at, hir::StmtKind::Let { local: None, init: Some(read) }));
            }
            stmts.push(self.hir.stmt(typed[last].0, hir::StmtKind::Expr(values[last].id)));
            let block = self.hir.block(e.span, stmts);
            return self.mk(e, Ty::Never, hir::ExprKind::Block(block));
        }
        let (Some(formatter), Some(format_trait)) = (
            self.cx.prelude_decl("Formatter", SymbolKind::Struct),
            self.cx.prelude_trait("Format"),
        ) else {
            return self.mk(e, result, hir::ExprKind::Error);
        };
        if !self.check_format_args(&holes, &typed, fmt.span, format_trait) {
            return self.mk(e, result, hir::ExprKind::Error);
        }

        let span = e.span;
        let piece = |from: usize, to: usize| format_piece(&raw[from..to], raw_string);

        // A panic with nothing to fill in says its text as it is: nothing to build.
        if which == "panic" && holes.is_empty() {
            let text = self.hir.expr(fmt.span, Ty::Str, hir::ExprKind::Str(piece(0, raw.len())));
            let args = std::iter::once(text.id).chain(loc).collect();
            return self.mk(e, Ty::Never, hir::ExprKind::Builtin { name: "panic".into(), args });
        }

        // Text alone, given to the log as it is.
        if let (Some(level), true) = (log, values.is_empty()) {
            let text = self.hir.expr(fmt.span, Ty::Str, hir::ExprKind::Str(piece(0, raw.len())));
            let call = self.log_call(level, "log_write", text.id, loc, span);
            return self.logged(e, level, call);
        }

        // The text around the placeholders, split here; `println!`'s line break joins the
        // last piece.
        let mut pieces = Vec::with_capacity(holes.len() + 1);
        let mut at = 0;
        for hole in &holes {
            pieces.push(piece(at, hole.start));
            at = hole.end;
        }
        let mut tail = piece(at, raw.len());
        if which.ends_with("ln") {
            tail.push('\n');
        }
        pieces.push(tail);
        let stream = i128::from(which.starts_with('e'));

        // With nothing to fill in, the text is all there is: written as it is, or copied.
        if values.is_empty() {
            let text = self.hir.expr(fmt.span, Ty::Str, hir::ExprKind::Str(pieces.concat()));
            return match (which, string) {
                ("format", Some(string)) => {
                    let args = vec![text.id];
                    let callee = hir::Callee::Ctor { owner: string, index: 0 };
                    self.mk(e, result, hir::ExprKind::Call { callee, args })
                }
                ("format", None) => self.mk(e, result, hir::ExprKind::Error),
                _ => match self.cx.prelude_decl("stream_write", SymbolKind::Fn) {
                    Some(sym) => {
                        let which =
                            self.hir.expr(span, Ty::Int(IntTy::I32), hir::ExprKind::Int(stream));
                        let callee = hir::Callee::Fn { sym, type_args: Vec::new() };
                        let args = vec![which.id, text.id];
                        self.mk(e, Ty::Void, hir::ExprKind::Call { callee, args })
                    }
                    None => self.mk(e, result, hir::ExprKind::Error),
                },
            };
        }

        // The arguments are evaluated as a call's are — left to right, all before anything is
        // written — and bound, so what their evaluation made lives until the text is written
        // (D-0080). Then each is written by its own `Format::format`, called directly, so a
        // generic implementation needs no vtable.
        let mut bound: Vec<(hir::ExprId, Ty)> = Vec::with_capacity(values.len() + 2);
        let mut writes = Vec::with_capacity(values.len());
        for (((v, (at, t)), a), hole) in values.iter().zip(&typed).zip(value_args).zip(&holes) {
            // A pointer is written as what it points at, or under `{:p}` as its address.
            if let Ty::Ptr { inner, .. } | Ty::OwnPtr { inner, .. } = t {
                if spec_kind(hole.spec.as_deref().unwrap_or("")) == "p" {
                    let usize_ty = Ty::Int(IntTy::Usize);
                    let cast = hir::ExprKind::Cast { operand: v.id, explicit: false };
                    bound.push((self.hir.expr(*at, usize_ty.clone(), cast).id, usize_ty));
                    writes.push(FormatWrite::Address);
                    continue;
                }
                let read_only = Ty::Ptr { mutable: false, inner: inner.clone() };
                let arg = if *t == read_only {
                    v.id
                } else {
                    let cast = hir::ExprKind::Cast { operand: v.id, explicit: false };
                    self.hir.expr(*at, read_only.clone(), cast).id
                };
                bound.push((arg, read_only));
                writes.push(FormatWrite::Pointee((**inner).clone()));
                continue;
            }
            writes.push(FormatWrite::Value);
            // What is written straight into a `String` is read before it changes: `out +=
            // format!("{}", out.as_bytes()[0])`.
            let (id, t) = match t {
                Ty::Ref { inner, .. } if into.is_some() => {
                    let read = hir::ExprKind::Deref(v.id);
                    (self.hir.expr(*at, (**inner).clone(), read).id, &**inner)
                }
                Ty::Ref { .. } => {
                    bound.push((v.id, t.clone()));
                    continue;
                }
                _ => (v.id, t),
            };
            // A C bit-field has no address, so it is referred to through a copy (§15.2).
            let place = match self.bitfield_name(a).is_some() || into.is_some() {
                true => {
                    self.hir
                        .expr(*at, t.clone(), hir::ExprKind::Cast { operand: id, explicit: false })
                        .id
                }
                false => id,
            };
            let r = Ty::reference(false, t.clone());
            let kind = hir::ExprKind::Ref { mutable: false, place, temporary: true };
            bound.push((self.hir.expr(*at, r.clone(), kind).id, r));
        }
        // What the invocation is given besides the values is evaluated with them, in the
        // order it is written: `panic!`'s location, or the log's, last of all.
        let extra_from = bound.len();
        if let Some(l) = loc {
            bound.push((l, Ty::Builtin(dz_hir::ty::BuiltinTy::SourceLocation)));
        }
        let mut args = Vec::with_capacity(bound.len());
        let mut params = Vec::with_capacity(bound.len());
        for (arg, ty) in bound {
            args.push(arg);
            params.push(self.hir.local("arg·", ty, false, span, LocalKind::Binding));
        }
        let extras = &params[extra_from..];
        let loc_param = if loc.is_some() { extras.last().copied() } else { None };

        let fmt_ty = Ty::plain(formatter);
        let f = self.hir.local("fmt·", fmt_ty.clone(), true, span, LocalKind::Let);
        let mut outer = Vec::new();
        // `format!` builds its `String` once the arguments are in hand, and appends to it.
        let text = match (which, string) {
            ("format", Some(string)) if into.is_none() => {
                let string_ty = Ty::plain(string);
                let text = self.hir.local("text·", string_ty.clone(), true, span, LocalKind::Let);
                let empty = self.hir.expr(span, Ty::Str, hir::ExprKind::Str(String::new())).id;
                let callee = hir::Callee::Ctor { owner: string, index: 0 };
                let call = hir::ExprKind::Call { callee, args: vec![empty] };
                let init = self.hir.expr(span, string_ty.clone(), call).id;
                let local = Some(text);
                outer.push(self.hir.stmt(span, hir::StmtKind::Let { local, init: Some(init) }));
                Some(text)
            }
            _ => None,
        };
        let usize_ty = Ty::Int(IntTy::Usize);
        let string_call = |this: &mut Self, recv: hir::ExprId, name: &str, args, ty: Ty| {
            let owner = string.expect("only `format!` makes a `String`");
            let callee =
                hir::Callee::Method { recv, owner, name: name.into(), method_args: Vec::new() };
            this.hir.expr(span, ty, hir::ExprKind::Call { callee, args }).id
        };
        // Text made only of text, every placeholder a `str` or a `String` with no spec, is
        // appended piece by piece into a string sized once from their lengths, with no
        // `Formatter`: an error's message is most often this, and is made on a failing path
        // that may run on every pass of a loop (T-0617).
        let value_ty = |this: &Self, p: LocalId| match this.hir_local_ty(p) {
            Ty::Ref { inner, .. } => (*inner).clone(),
            t => t,
        };
        let plain = |t: &Ty| *t == Ty::Str || string.is_some_and(|s| *t == Ty::plain(s));
        if let Some(text) = text.filter(|_| {
            holes.iter().all(|h| h.spec.as_deref().is_none_or(str::is_empty))
                && writes.iter().all(|w| matches!(w, FormatWrite::Value))
                && params.iter().all(|&p| plain(&value_ty(self, p)))
        }) {
            let string_ty = self.hir_local_ty(text);
            // The value `p` holds, as a `str`: read anew at each use, so no node of the
            // tree is in it twice.
            let read = |this: &mut Self, i: usize, p: LocalId, len: bool| {
                let (at, ty, value_ty) = (typed[i].0, this.hir_local_ty(p), value_ty(this, p));
                let arg = this.hir.expr(at, ty.clone(), hir::ExprKind::Local(p)).id;
                let value = match ty {
                    Ty::Ref { .. } => {
                        this.hir.expr(at, value_ty.clone(), hir::ExprKind::Deref(arg)).id
                    }
                    _ => arg,
                };
                match (value_ty == Ty::Str, len) {
                    (true, false) => value,
                    (true, true) => {
                        this.hir.expr(at, usize_ty.clone(), hir::ExprKind::Len(value)).id
                    }
                    (false, false) => string_call(this, value, "as_str", Vec::new(), Ty::Str),
                    (false, true) => {
                        string_call(this, value, "byte_len", Vec::new(), usize_ty.clone())
                    }
                }
            };
            // Its length: the pieces' and the values'.
            let fixed: usize = pieces.iter().map(String::len).sum();
            let mut room = (fixed > 0).then(|| {
                self.hir.expr(span, usize_ty.clone(), hir::ExprKind::Int(fixed as i128)).id
            });
            for (i, &p) in params.iter().enumerate() {
                let n = read(self, i, p, true);
                room = Some(match room {
                    None => n,
                    Some(lhs) => {
                        let sum = hir::ExprKind::Binary { op: BinaryOp::Add, lhs, rhs: n };
                        self.hir.expr(span, usize_ty.clone(), sum).id
                    }
                });
            }
            let mut parts = Vec::with_capacity(pieces.len() + params.len());
            for (i, piece) in pieces.iter().enumerate() {
                if !piece.is_empty() {
                    let piece = hir::ExprKind::Str(piece.clone());
                    parts.push(self.hir.expr(fmt.span, Ty::Str, piece).id);
                }
                if let Some(&p) = params.get(i) {
                    parts.push(read(self, i, p, false));
                }
            }
            if let Some(room) = room {
                let recv = self.hir.expr(span, string_ty.clone(), hir::ExprKind::Local(text)).id;
                let call = string_call(self, recv, "reserve", vec![room], Ty::Void);
                outer.push(self.hir.stmt(span, hir::StmtKind::Expr(call)));
            }
            for part in parts {
                let recv = self.hir.expr(span, string_ty.clone(), hir::ExprKind::Local(text)).id;
                let call = string_call(self, recv, "push_str", vec![part], Ty::Void);
                outer.push(self.hir.stmt(span, hir::StmtKind::Expr(call)));
            }
            let local = self.hir.expr(span, string_ty.clone(), hir::ExprKind::Local(text)).id;
            let moved = self.hir.expr(span, string_ty, hir::ExprKind::Move(local)).id;
            outer.push(self.hir.stmt(span, hir::StmtKind::Expr(moved)));
            let body = self.hir.block(span, outer);
            return self.mk(e, result, hir::ExprKind::Formatted { args, params, body });
        }
        let assoc = |name: &str| hir::Callee::Assoc {
            owner: formatter,
            type_args: Vec::new(),
            name: name.into(),
            method_args: Vec::new(),
        };
        let init = match text {
            None if into.is_some() => {
                let (place, ty) = (into.unwrap_or(args[0]), string.map_or(Ty::Error, Ty::plain));
                let kind = hir::ExprKind::Ref { mutable: true, place, temporary: false };
                let out = self.hir.expr(span, Ty::reference(true, ty), kind).id;
                hir::ExprKind::Call { callee: assoc("appending"), args: vec![out] }
            }
            Some(text) => {
                let ty = self.hir_local_ty(text);
                let place = self.hir.expr(span, ty.clone(), hir::ExprKind::Local(text)).id;
                let kind = hir::ExprKind::Ref { mutable: true, place, temporary: false };
                let out = self.hir.expr(span, Ty::reference(true, ty), kind).id;
                hir::ExprKind::Call { callee: assoc("string"), args: vec![out] }
            }
            // A panic must not allocate, since the allocators panic too: its message is
            // written into the `Formatter` itself.
            None if which == "panic" => {
                hir::ExprKind::Call { callee: assoc("message"), args: Vec::new() }
            }
            // The log is given a line whole, so two threads' never mix.
            None if log.is_some() => {
                hir::ExprKind::Call { callee: assoc("line"), args: Vec::new() }
            }
            None => {
                let which = self.hir.expr(span, Ty::Int(IntTy::I32), hir::ExprKind::Int(stream));
                hir::ExprKind::Call { callee: assoc("stream"), args: vec![which.id] }
            }
        };
        let init = self.hir.expr(span, fmt_ty.clone(), init).id;
        let mut stmts =
            vec![self.hir.stmt(span, hir::StmtKind::Let { local: Some(f), init: Some(init) })];

        let tail = pieces.pop().unwrap_or_default();
        for (i, (write, piece)) in writes.into_iter().zip(pieces).enumerate() {
            let spec = holes[i].spec.clone().unwrap_or_default();
            // A formatter just made has nothing asked of it, so a `{}` with no text before it has
            // nothing to begin.
            let fresh = i == 0 && piece.is_empty() && spec.is_empty();
            let piece = self.hir.expr(fmt.span, Ty::Str, hir::ExprKind::Str(piece)).id;
            let (name, args) = match SpecRead::of(&spec) {
                None if text.is_some() || into.is_some() => ("begin_arg", vec![piece]),
                None => ("begin_line_arg", vec![piece]),
                Some(s) => {
                    let mut int = |ty, n: i128| {
                        self.hir.expr(fmt.span, Ty::Int(ty), hir::ExprKind::Int(n)).id
                    };
                    let width = int(IntTy::U32, s.width.into());
                    let side = int(IntTy::U8, s.side.into());
                    let precision = int(IntTy::I32, s.precision.map_or(-1, i128::from));
                    let mut flag = |b| self.hir.expr(fmt.span, Ty::Bool, hir::ExprKind::Bool(b)).id;
                    let (zero, hex, upper) = (flag(s.zero), flag(s.hex), flag(s.upper));
                    ("begin_spec", vec![piece, width, side, zero, hex, upper, precision])
                }
            };
            if !fresh {
                stmts.push(self.formatter_call(f, formatter, name, args, span));
            }
            let arg_span = typed[i].0;
            let param = params[i];
            let param_ty = self.hir_local_ty(param);
            let arg = self.hir.expr(arg_span, param_ty, hir::ExprKind::Local(param)).id;
            let write = match write {
                FormatWrite::Value => {
                    // The receiver is what the reference refers to: a `cstr` is a C++ pointer,
                    // which a reference receiver would be read through.
                    let value_ty = match self.hir_local_ty(param) {
                        Ty::Ref { inner, .. } => (*inner).clone(),
                        t => t,
                    };
                    let value = self.hir.expr(arg_span, value_ty, hir::ExprKind::Deref(arg)).id;
                    let recv = self.hir.expr(arg_span, fmt_ty.clone(), hir::ExprKind::Local(f)).id;
                    let kind = hir::ExprKind::Ref { mutable: true, place: recv, temporary: false };
                    let out = self.hir.expr(arg_span, Ty::reference(true, fmt_ty.clone()), kind);
                    let callee = hir::Callee::Method {
                        recv: value,
                        owner: format_trait,
                        name: "format".into(),
                        method_args: Vec::new(),
                    };
                    let call = hir::ExprKind::Call { callee, args: vec![out.id] };
                    let call = self.hir.expr(arg_span, Ty::Void, call);
                    self.hir.stmt(arg_span, hir::StmtKind::Expr(call.id))
                }
                FormatWrite::Pointee(t) => {
                    self.formatter_generic_call(f, formatter, "write_pointee", t, arg, arg_span)
                }
                FormatWrite::Address => {
                    self.formatter_call(f, formatter, "write_address", vec![arg], arg_span)
                }
            };
            stmts.push(write);
            // Only a width has anything to finish, and whether there is one is known here.
            if spec_kind(&holes[i].spec.clone().unwrap_or_default()).len()
                != holes[i].spec.as_ref().map_or(0, String::len)
            {
                stmts.push(self.formatter_call(f, formatter, "end_arg", Vec::new(), span));
            }
        }
        let tail = self.hir.expr(fmt.span, Ty::Str, hir::ExprKind::Str(tail)).id;
        stmts.push(self.formatter_call(f, formatter, "finish", vec![tail], span));

        let body = match text {
            // The `Formatter` is done with the text before it is handed back.
            Some(text) => {
                let inner = self.hir.block(span, stmts);
                let inner = self.hir.expr(span, Ty::Void, hir::ExprKind::Block(inner)).id;
                outer.push(self.hir.stmt(span, hir::StmtKind::Expr(inner)));
                let ty = self.hir_local_ty(text);
                let local = self.hir.expr(span, ty.clone(), hir::ExprKind::Local(text)).id;
                let moved = self.hir.expr(span, ty, hir::ExprKind::Move(local)).id;
                outer.push(self.hir.stmt(span, hir::StmtKind::Expr(moved)));
                self.hir.block(span, outer)
            }
            None if which == "panic" => {
                let recv = self.hir.expr(span, fmt_ty, hir::ExprKind::Local(f)).id;
                let callee = hir::Callee::Method {
                    recv,
                    owner: formatter,
                    name: "message_text".into(),
                    method_args: Vec::new(),
                };
                let call = hir::ExprKind::Call { callee, args: Vec::new() };
                let message = self.hir.expr(span, Ty::Str, call).id;
                let mut args = vec![message];
                if let Some(p) = loc_param {
                    let ty = self.hir_local_ty(p);
                    args.push(self.hir.expr(span, ty, hir::ExprKind::Local(p)).id);
                }
                let panic = hir::ExprKind::Builtin { name: "panic".into(), args };
                let panic = self.hir.expr(span, Ty::Never, panic);
                stmts.push(self.hir.stmt(span, hir::StmtKind::Expr(panic.id)));
                self.hir.block(span, stmts)
            }
            None => {
                if let Some(level) = log {
                    let place = self.hir.expr(span, fmt_ty.clone(), hir::ExprKind::Local(f)).id;
                    let kind = hir::ExprKind::Ref { mutable: true, place, temporary: false };
                    let line = self.hir.expr(span, Ty::reference(true, fmt_ty), kind).id;
                    let loc = loc_param.map(|p| {
                        let ty = self.hir_local_ty(p);
                        self.hir.expr(span, ty, hir::ExprKind::Local(p)).id
                    });
                    let call = self.log_call(level, "log_line", line, loc, span);
                    stmts.push(self.hir.stmt(span, hir::StmtKind::Expr(call)));
                }
                self.hir.block(span, stmts)
            }
        };
        let formatted = hir::ExprKind::Formatted { args, params, body };
        if let Some(level) = log {
            let formatted = self.hir.expr(span, Ty::Void, formatted).id;
            return self.logged(e, level, formatted);
        }
        if which != "panic" {
            return self.mk(e, result, formatted);
        }
        // A panic is a statement of its own, as `panic!` with nothing to fill in is.
        let formatted = self.hir.expr(span, Ty::Never, formatted).id;
        let stmt = self.hir.stmt(span, hir::StmtKind::Expr(formatted));
        let block = self.hir.block(span, vec![stmt]);
        self.mk(e, Ty::Never, hir::ExprKind::Block(block))
    }

    /// `out += format!(…)` where every value is a number, a `bool` or a `char`: written straight
    /// into `out`, with no `String` made for it (T-1539). Each value is copied first, so none is
    /// read from `out` once it changes, and none has a `format` of the program's own, which could
    /// see it half written. `out` is a plain place too: what a call in it made, a lock's guard, would
    /// go before the values are written. `None` for any other, which is built and then appended.
    pub(super) fn append_format(
        &mut self,
        target: &Checked,
        target_ast: &Expr,
        value: &Expr,
    ) -> Option<hir::StmtKind> {
        let ExprKind::Intrinsic { name, args } = &value.kind else { return None };
        let string = self.cx.prelude_decl("String", SymbolKind::Struct)?;
        let plain = |t: &Ty| {
            let t = match t {
                Ty::Ref { inner, .. } => &**inner,
                t => t,
            };
            t.is_numeric() || matches!(t, Ty::Bool | Ty::Char)
        };
        if name.name != "format"
            || args.len() < 2
            || target.ty != Ty::plain(string)
            || !makes_nothing(target_ast)
        {
            return None;
        }
        for a in &args[1..] {
            let t = self.expr_quiet(a);
            if !plain(&self.subst(&t).defaulted()) {
                return None;
            }
        }
        self.require_mutable(target_ast);
        self.format_into = Some(target.id);
        let appended = self.expr(value, None);
        Some(hir::StmtKind::Expr(appended.id))
    }

    /// `std`'s `name(level, line, loc)`, which gives the log a line: `loc` when the invocation
    /// was given one, else where it is written (spec §12.9).
    fn log_call(
        &mut self,
        level: usize,
        name: &str,
        line: hir::ExprId,
        loc: Option<hir::ExprId>,
        span: Span,
    ) -> hir::ExprId {
        let found = (
            self.cx.prelude_decl(name, SymbolKind::Fn),
            self.cx.prelude_decl("LogLevel", SymbolKind::Enum),
        );
        let (Some(sym), Some(owner)) = found else {
            return self.hir.expr(span, Ty::Void, hir::ExprKind::Error).id;
        };
        let variant = hir::ExprKind::EnumVariant { owner, index: level };
        let level = self.hir.expr(span, Ty::plain(owner), variant).id;
        let loc = loc.unwrap_or_else(|| {
            let here = hir::ExprKind::Intrinsic { name: "location".into(), args: Vec::new() };
            self.hir.expr(span, Ty::Builtin(dz_hir::ty::BuiltinTy::SourceLocation), here).id
        });
        let callee = hir::Callee::Fn { sym, type_args: Vec::new() };
        let args = vec![level, line, loc];
        self.hir.expr(span, Ty::Void, hir::ExprKind::Call { callee, args }).id
    }

    /// `call`, made only in a build whose log says `level`: under an `if` whose answer is known
    /// here, from `std`'s `LOG_LEVEL`. So the arguments are checked, and what they do to the
    /// program's values is the same, in every build, and a call that is not made leaves nothing
    /// in the C (spec §12.9).
    fn logged(&mut self, e: &Expr, level: usize, call: hir::ExprId) -> Checked {
        let least = self.cx.prelude_decl("LOG_LEVEL", SymbolKind::Const);
        let least = least.and_then(|sym| self.cx.const_value(sym));
        let said = least.is_none_or(|least| level as i128 >= least);
        let cond = self.hir.expr(e.span, Ty::Bool, hir::ExprKind::Bool(said)).id;
        let stmt = self.hir.stmt(e.span, hir::StmtKind::Expr(call));
        let then = self.hir.block(e.span, vec![stmt]);
        self.mk(e, Ty::Void, hir::ExprKind::If { cond, then, else_branch: None })
    }

    /// The type of a local this body has made.
    fn hir_local_ty(&self, l: LocalId) -> Ty {
        self.hir.local_ty(l).clone()
    }

    /// `f.name(args)` on a formatting macro's `Formatter`, as a statement (spec §12.9).
    fn formatter_call(
        &mut self,
        f: LocalId,
        formatter: SymbolId,
        name: &str,
        args: Vec<hir::ExprId>,
        span: Span,
    ) -> StmtId {
        let recv = self.hir.expr(span, Ty::plain(formatter), hir::ExprKind::Local(f)).id;
        let callee =
            hir::Callee::Method { recv, owner: formatter, name: name.into(), method_args: vec![] };
        let call = self.hir.expr(span, Ty::Void, hir::ExprKind::Call { callee, args });
        self.hir.stmt(span, hir::StmtKind::Expr(call.id))
    }

    /// `f.name<t>(arg)` on a formatting macro's `Formatter`, as a statement: one of its
    /// generic methods, instantiated for what a pointer argument points at.
    fn formatter_generic_call(
        &mut self,
        f: LocalId,
        formatter: SymbolId,
        name: &str,
        t: Ty,
        arg: hir::ExprId,
        span: Span,
    ) -> StmtId {
        let recv = self.hir.expr(span, Ty::plain(formatter), hir::ExprKind::Local(f)).id;
        let callee =
            hir::Callee::Method { recv, owner: formatter, name: name.into(), method_args: vec![t] };
        let call = self.hir.expr(span, Ty::Void, hir::ExprKind::Call { callee, args: vec![arg] });
        self.hir.stmt(span, hir::StmtKind::Expr(call.id))
    }

    /// What a formatting macro is given by name, which is nothing: each one is reported
    /// (spec §7.2, §12.9). `format!`'s text is placed by the compiler (spec §14.6).
    fn format_named_args(&mut self, which: &str, named: &[Expr]) {
        for a in named {
            let ExprKind::Named { name, value } = &a.kind else {
                self.cx.error_help(
                    codes::BAD_NAMED_ARG,
                    a.span,
                    "an argument without a name after one with a name",
                    "positional argument after a named one",
                    "arguments passed by name come last — pass this one before them \
                     (spec §7.2)",
                );
                self.expr(a, None);
                continue;
            };
            let help = if which == "format" && name.name == "allocator" {
                "the compiler places the text `format!` builds, so no allocator is passed \
                 (spec §14.6)"
                    .to_owned()
            } else {
                format!("`{which}!` takes nothing by name (spec §12.9)")
            };
            self.cx.error_help(
                codes::BAD_NAMED_ARG,
                name.span,
                format!("`{which}!` has no parameter `{}` to pass by name", name.name),
                "no such parameter",
                help,
            );
            self.expr(value, None);
        }
    }

    /// Each argument of a formatting macro has a way to be written — an implementation of
    /// `Format`, which `std` gives the numbers, `bool`, `char`, `str`, `cstr` and `String`
    /// — and suits its placeholder's spec, and there is one argument per placeholder
    /// (spec §12.9). False when anything was reported, so nothing is lowered.
    fn check_format_args(
        &mut self,
        holes: &[Hole],
        values: &[(Span, Ty)],
        fmt: Span,
        format_trait: SymbolId,
    ) -> bool {
        let mut ok = holes.iter().all(|h| h.spec.is_some());
        for (i, (at, t)) in values.iter().enumerate() {
            // An argument already reported has nothing more to say about itself, nor one
            // whose type has a refused part, `parts.peek()` of a refused `BinaryHeap<&str>`.
            if t.peeled().is_wildcard() || t.mentions_error() {
                ok = false;
                continue;
            }
            let hole = holes.get(i);
            // `{:p}` writes a pointer's address, whatever it points at.
            if let Some(Hole { spec: Some(spec), span, .. }) = hole {
                if spec_kind(spec) == "p" {
                    ok &= self.check_spec(spec, *span, t);
                    continue;
                }
            }
            // A pointer is written as what it points at, as a reference is.
            let inner = match t {
                Ty::Ptr { inner, .. } | Ty::OwnPtr { inner, .. } => inner.peeled_refs(),
                _ => t.peeled_refs(),
            };
            let r = TraitRef { trait_sym: format_trait, args: Vec::new(), span: *at };
            if !self.satisfies(inner, &r) {
                self.not_formattable(inner, *at);
                ok = false;
                continue;
            }
            let Some(Hole { spec: Some(spec), span, .. }) = hole else { continue };
            // A type's own `Format` reads the spec itself, through `Formatter::hex` and
            // `precision`, so it decides what `{:x}` means for it — and so does whatever a
            // type parameter turns out to be; the built-in kinds' answers are known here.
            if matches!(inner, Ty::Named { .. } | Ty::Param(_) | Ty::Assoc(_)) {
                // But where it goes in its width is the formatter's.
                if let Err(why) = alignment_fits(spec, false) {
                    self.misfit(spec, *span, inner, why);
                    ok = false;
                }
                continue;
            }
            ok &= self.check_spec(spec, *span, inner);
        }
        ok & self.check_format_count(holes.len(), values.len(), fmt)
    }

    /// An argument of a formatting macro with no `Format`, said as what to do about it.
    fn not_formattable(&mut self, t: &Ty, at: Span) {
        // An argument already wrong inside, `max!(hp, "seven")` whose comparison was refused and
        // whose arms then disagree, has no type worth naming: one mistake, one error (T-0590).
        let file = self.cx.file;
        let inside = self.cx.diags.iter().any(|d| {
            d.primary_span()
                .is_some_and(|(f, s)| f == file && at.start <= s.start && s.end <= at.end)
        });
        if inside {
            return;
        }
        let shown = self.cx.name_of(t);
        let skipped = self
            .cx
            .prelude_trait("Format")
            .and_then(|tr| Some((tr, self.cx.table.not_inherited_from(t, tr)?)));
        let by_what_it_holds = self.cx.prelude_trait("Format").and_then(|trait_sym| {
            let wanted = TraitRef { trait_sym, args: Vec::new(), span: at };
            self.cx.by_what_it_holds(t.peeled_refs(), &wanted)
        });
        let help = match t {
            _ if by_what_it_holds.is_some() => by_what_it_holds.unwrap_or_default(),
            _ if skipped.is_some() => {
                let (tr, base) = skipped.expect("tested");
                self.cx.not_inherited_help(t, tr, base)
            }
            Ty::Named { sym, .. } if self.cx.res.symbol(*sym).kind == SymbolKind::Enum => {
                "an enum is written through its backing integer: `x as i32` (spec §7.4)".to_owned()
            }
            Ty::Optional(_) => {
                "take the value out first, with `or` or `if let` (spec §9.4)".to_owned()
            }
            Ty::Ptr { .. } | Ty::OwnPtr { .. } => "`{}` writes what a pointer points at, one \
                                                   level down: write `p^` to reach further, or \
                                                   `{:p}` for the address (spec §12.9)"
                .to_owned(),
            _ if self.held_help(t).is_some() => self.held_help(t).unwrap_or_default(),
            Ty::Named { .. } => format!(
                "write `impl Format for {shown}` to give it a way to be written, or format the \
                 fields you mean (spec §12.9)"
            ),
            Ty::Param(p) if p.is_field() => "say so of every field, `#for f: Format in …` \
                                             (spec §13.6)"
                .to_owned(),
            _ => "the numbers, `bool`, `char`, `str`, `cstr`, `String`, the containers and every \
                  type with `impl Format` can be formatted (spec §12.9)"
                .to_owned(),
        };
        self.cx.error_help(
            codes::NOT_FORMATTABLE,
            at,
            format!("`{shown}` does not implement `Format`"),
            "no way to write this",
            help,
        );
    }

    /// Whether `{:spec}` suits a value of a built-in kind, reported at the placeholder when
    /// it does not (spec §12.9).
    fn check_spec(&mut self, spec: &str, here: Span, t: &Ty) -> bool {
        let Err(why) = spec_fits(spec, t) else { return true };
        self.misfit(spec, here, t, why);
        false
    }

    /// `{:spec}` at `here` is not one for a value of type `t`, for the reason `why`.
    fn misfit(&mut self, spec: &str, here: Span, t: &Ty, why: &'static str) {
        // `{:p}` is about the pointer itself; every other spec about what it points at.
        let shown = if spec_kind(spec) == "p" {
            self.cx.name_of(t.peeled_refs())
        } else {
            self.cx.name_of(t.peeled())
        };
        self.cx.error_help(
            codes::BAD_FORMAT_STRING,
            here,
            format!("`{{:{spec}}}` does not suit `{shown}`"),
            why,
            "`{:x}` and `{:X}` write an integer in hex, `{:.N}` a float with N decimals, \
             `{:p}` a pointer's address; `{:N}` pads anything to N characters, at the left with \
             `{:<N}`, in the middle with `{:^N}` and at the right with `{:>N}`, and `{:0N}` a \
             number with zeros, as in `{:08x}` (spec §12.9)",
        );
    }

    /// One argument per placeholder, or an error at the format string saying how many of
    /// each there are.
    fn check_format_count(&mut self, holes: usize, values: usize, fmt: Span) -> bool {
        if holes == values {
            return true;
        }
        let (h, v) = (holes, values);
        self.cx.error_help(
            codes::BAD_FORMAT_STRING,
            fmt,
            format!(
                "this format string has {h} {} but {v} {} given",
                plural(h, "placeholder"),
                if v == 1 { "argument was" } else { "arguments were" }
            ),
            format!("{h} `{{}}` here"),
            "each `{}` takes one argument, in order; write `{{` or `}}` for a literal brace \
             (spec §12.9)",
        );
        false
    }

    fn not_a_format_literal(&mut self, fmt: &Expr) {
        self.cx.error_help(
            codes::BAD_FORMAT_STRING,
            fmt.span,
            "the format string must be a string literal",
            "not a literal",
            "it is parsed at compile time, which is what makes a mismatch an error rather \
             than garbage — write `println!(\"{}\", value)` (spec §12.9)",
        );
    }

    /// `println!("{x}")`: a format string that names what it would write, which Dazzle does
    /// not do (spec §12.9). One error for the whole string, whatever its placeholders and
    /// arguments then count (T-0629), with a fix that writes `{}` for each name and passes
    /// the names as arguments, in order: certain when each name is a path of fields, and
    /// the arguments given are those of the other placeholders, or all of them already.
    fn names_in_format(
        &mut self,
        which: &str,
        fmt: &Expr,
        raw: &str,
        holes: &[Hole],
        args: &[Span],
        has_loc: bool,
    ) {
        let named: Vec<&Hole> = holes.iter().filter(|h| h.spec.is_none()).collect();
        // `x` and its spec, `>5`, from `{x:>5}`.
        let parts = |h: &Hole| {
            let inner = &raw[h.start + 1..h.end - 1];
            match inner.split_once(':') {
                Some((name, spec)) => (name.to_owned(), Some(spec.to_owned())),
                None => (inner.to_owned(), None),
            }
        };
        let names: Vec<String> = named.iter().map(|h| parts(h).0).collect();
        let quoted = names.iter().map(|n| format!("`{n}`")).collect::<Vec<_>>().join(", ");
        let first = named[0].span;
        let mut d = dz_diag::Diagnostic::error(
            codes::BAD_FORMAT_STRING,
            "format strings do not interpolate names",
        )
        .at(self.cx.file, first, "not a placeholder");
        for h in &named[1..] {
            d = d.with_secondary(self.cx.file, h.span, "nor this");
        }
        let help = if holes.len() == 1 {
            format!(
                "write `{{}}` and pass {quoted} as an argument: `{which}!(\"{{}}\", {})` — \
                 interpolation is deliberately absent (spec §12.9)",
                names[0]
            )
        } else {
            format!(
                "write `{{}}` for each and pass {quoted} as arguments, where they come among \
                 the placeholders — interpolation is deliberately absent (spec §12.9)"
            )
        };
        d = d.with_help(help);
        let path = |n: &str| {
            !n.is_empty()
                && n.split('.').all(|w| {
                    let mut c = w.chars();
                    c.next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
                        && c.all(|c| c.is_ascii_alphanumeric() || c == '_')
                })
        };
        let text = self.cx.map.try_get(self.cx.file).map(|f| f.text().to_owned());
        let given = args.len();
        let fits = given == holes.len() - named.len() || given == holes.len();
        if let (Some(text), true, false, true) =
            (text, fits, has_loc, names.iter().all(|n| path(n)))
        {
            let file = self.cx.file;
            let mut edits: Vec<dz_diag::Edit> = named
                .iter()
                .map(|h| {
                    let spec = parts(h).1.map(|sp| format!(":{sp}")).unwrap_or_default();
                    dz_diag::Edit { file, span: h.span, text: format!("{{{spec}}}") }
                })
                .collect();
            if given < holes.len() {
                // Every argument, in the order of the placeholders: the given ones for `{}`,
                // the names for the rest.
                let src = |s: Span| text[s.start as usize..s.end as usize].to_owned();
                let mut given_args = args.iter();
                let list: Vec<String> = holes
                    .iter()
                    .map(|h| match h.spec {
                        Some(_) => given_args.next().map(|s| src(*s)).unwrap_or_default(),
                        None => parts(h).0,
                    })
                    .collect();
                let span = match (args.first(), args.last()) {
                    (Some(a), Some(b)) => Span { start: a.start, end: b.end },
                    _ => Span { start: fmt.span.end, end: fmt.span.end },
                };
                let joined = list.join(", ");
                let text = if args.is_empty() { format!(", {joined}") } else { joined };
                edits.push(dz_diag::Edit { file, span, text });
            }
            d = d.with_fix(
                format!(
                    "pass {quoted} as {}",
                    if names.len() == 1 { "an argument" } else { "arguments" }
                ),
                edits,
            );
        }
        self.cx.diags.push(d);
    }

    /// The `{}` and `{:spec}` placeholders of a format string literal, each with where it
    /// is in the file and its spec — `None` for a name written where a spec goes, which is
    /// reported here. `None` altogether for an unbalanced brace, also reported.
    fn format_holes(&mut self, fmt: &Expr, raw: &str) -> Option<Vec<Hole>> {
        // Offsets inside the literal map straight onto the file: the AST keeps the exact
        // source text. `\u{…}` is the one escape with a brace in it, and is stepped over.
        let base = fmt.span.start
            + match &fmt.kind {
                // `` #`…`# ``: past the hashes too.
                ExprKind::RawStr(t) => dz_lex::raw_string_body_offset(t) as u32,
                _ => 1,
            };
        let span_of = |s: usize, e: usize| Span { start: base + s as u32, end: base + e as u32 };
        let escapes = matches!(fmt.kind, ExprKind::Str(_));

        let bytes = raw.as_bytes();
        let mut holes = Vec::new();
        let mut i = 0;
        while i < bytes.len() {
            match bytes[i] {
                b'\\' if escapes => i = escape_end(raw, i),
                b'{' if bytes.get(i + 1) == Some(&b'{') => i += 2,
                b'}' if bytes.get(i + 1) == Some(&b'}') => i += 2,
                b'{' => {
                    let Some(rel) = raw[i + 1..].find('}') else {
                        self.cx.error_help(
                            codes::BAD_FORMAT_STRING,
                            span_of(i, bytes.len()),
                            "unclosed `{` in a format string",
                            "this `{` is never closed",
                            "write `{{` for a literal brace (spec §12.9)",
                        );
                        return None;
                    };
                    let here = span_of(i, i + 2 + rel);
                    let inner = &raw[i + 1..i + 1 + rel];
                    // `None` for a name, `{x}` or `{x:5}`: reported by the caller, once for
                    // the whole string, where the arguments are known (T-0629).
                    let spec = if inner.is_empty() {
                        Some(String::new())
                    } else {
                        inner.strip_prefix(':').map(str::to_owned)
                    };
                    holes.push(Hole { span: here, spec, start: i, end: i + 2 + rel });
                    i += 2 + rel;
                }
                b'}' => {
                    self.cx.error_help(
                        codes::BAD_FORMAT_STRING,
                        span_of(i, i + 1),
                        "unmatched `}` in a format string",
                        "nothing opened this",
                        "write `}}` for a literal brace (spec §12.9)",
                    );
                    return None;
                }
                _ => i += 1,
            }
        }
        Some(holes)
    }
}

/// Return types of the builtin calls (spec §5.5, §9.1, §12.9, §13.1).
/// What the runtime shim can write today (spec §12.9). A user type's own `Format`
/// implementation needs `Formatter` to have somewhere to write, which is the stdlib's
/// `String` (§19 M12), so structs, enums and containers are refused rather than miswritten.
/// The text of a format string written as a literal, between its quotes.
pub(super) fn format_literal(fmt: &Expr) -> Option<&str> {
    match &fmt.kind {
        ExprKind::Str(t) => t.strip_prefix('"').and_then(|t| t.strip_suffix('"')),
        ExprKind::RawStr(t) => Some(dz_lex::raw_string_body(t)),
        _ => None,
    }
}

/// The characters that say which side of a width a value goes: left, middle and right.
const SIDES: [char; 3] = ['<', '^', '>'];

/// The most columns `{:>N}` puts anything but a number at the right of, and `{:^N}` anything in
/// the middle of. What pads it goes before it, so it is kept in the formatter's buffer of 512
/// bytes until it ends, and 128 characters may take that many.
const MOST_BEFORE: u32 = 128;

/// Whether a spec's `<`, `^` or `>` has the width it needs: `Err` carries the label. `number`:
/// what is written is known to be one.
fn alignment_fits(spec: &str, number: bool) -> Result<(), &'static str> {
    let Some(rest) = spec.strip_prefix(SIDES) else { return Ok(()) };
    let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
    let width = &rest[..digits];
    if width.is_empty() {
        return Err("a `<`, `^` or `>` needs a width after it");
    }
    if !spec.starts_with('>') && width.starts_with('0') {
        return Err("zeros go before a number, so only one at the right of a width has them");
    }
    let too_wide = width.parse::<u32>().map_or(true, |w| w > MOST_BEFORE);
    match spec.as_bytes()[0] {
        b'>' if !number && too_wide => {
            Err("only a number goes to the right of more than 128 characters")
        }
        b'^' if too_wide => Err("a value goes in the middle of at most 128 characters"),
        _ => Ok(()),
    }
}

/// What a spec asks to be written, its width left out: `""`, `"x"`, `".2"`, `"p"`.
fn spec_kind(spec: &str) -> &str {
    let spec = spec.strip_prefix(SIDES).unwrap_or(spec);
    let after_zero = spec.strip_prefix('0').filter(|_| spec.len() > 1).unwrap_or(spec);
    after_zero.trim_start_matches(|c: char| c.is_ascii_digit())
}

/// What a placeholder's spec asks for, as `Formatter::begin_spec` takes it. `{:p}` alone asks nothing of
/// the formatter: it is written by another call.
struct SpecRead {
    /// 0 for none, which `{:0}` cannot ask for.
    width: u32,
    /// `<`, `^` or `>`, or 0.
    side: u8,
    zero: bool,
    hex: bool,
    upper: bool,
    precision: Option<i32>,
}

impl SpecRead {
    /// `spec`, which [`spec_fits`] took; `None` for one that is empty.
    fn of(spec: &str) -> Option<SpecRead> {
        if spec.is_empty() {
            return None;
        }
        let rest = spec.strip_prefix(SIDES).unwrap_or(spec);
        let kind = spec_kind(spec);
        let width = &rest[..rest.len() - kind.len()];
        Some(SpecRead {
            width: width.parse().unwrap_or(0),
            side: if rest.len() < spec.len() { spec.as_bytes()[0] } else { 0 },
            zero: width.starts_with('0'),
            hex: kind == "x" || kind == "X",
            upper: kind == "X",
            precision: kind.strip_prefix('.').map(|n| n.parse().unwrap_or(i32::MAX)),
        })
    }
}

/// Where the escape sequence at `raw[i]` (a `\`) ends: past `\u{…}`'s closing brace, or
/// past the one character after the backslash.
fn escape_end(raw: &str, i: usize) -> usize {
    let rest = &raw[i + 1..];
    if rest.starts_with("u{") {
        return rest.find('}').map_or(raw.len(), |c| i + 1 + c + 1);
    }
    i + 1 + rest.chars().next().map_or(0, char::len_utf8)
}

/// The text a run of a format string between placeholders writes: `{{` and `}}` as one
/// brace, and an ordinary literal's escapes decoded.
fn format_piece(raw: &str, raw_string: bool) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut i = 0;
    while i < raw.len() {
        let rest = &raw[i..];
        if rest.starts_with("{{") || rest.starts_with("}}") {
            out.push_str(&rest[..1]);
            i += 2;
        } else if rest.starts_with('\\') && !raw_string {
            let end = escape_end(raw, i);
            out.push_str(&crate::decode_escapes(&raw[i..end]));
            i = end;
        } else {
            let c = rest.chars().next().unwrap_or('\0');
            out.push(c);
            i += c.len_utf8();
        }
    }
    out
}

/// Does a `{:spec}` suit its argument? `Err` carries the label for the diagnostic.
///
/// A spec is an optional width — `N`, `<N`, `^N` or `>N` to say where in it, or `0N` to fill a
/// number with zeros — then what the value is written as: nothing, `x`/`X`, or `.N`. A width
/// suits anything.
fn spec_fits(spec: &str, t: &Ty) -> Result<(), &'static str> {
    alignment_fits(spec, matches!(t.peeled(), Ty::Int(_) | Ty::Float(_)))?;
    let spec = spec.strip_prefix(SIDES).unwrap_or(spec);
    let pointer = matches!(t.peeled_refs(), Ty::Ptr { .. } | Ty::OwnPtr { .. });
    if spec_kind(spec) == "p" {
        // An address is a pointer's alone, and has no sign for zeros to follow.
        if !pointer {
            return Err("an address needs a pointer");
        }
        if spec.len() > 1 && spec.starts_with('0') {
            return Err("an address is padded with spaces, not zeros");
        }
    }
    let t = t.peeled();
    let zero = spec.len() > 1 && spec.starts_with('0');
    let after_zero = &spec[usize::from(zero)..];
    let digits = after_zero.bytes().take_while(u8::is_ascii_digit).count();
    let (width, spec) = after_zero.split_at(digits);
    if zero && width.is_empty() {
        return Err("a zero fill needs a width after it");
    }
    if !width.is_empty() {
        match width.parse::<u32>() {
            Ok(0) => return Err("a width of zero pads nothing"),
            Ok(_) => {}
            Err(_) => return Err("too wide to be a width"),
        }
    }
    if zero && !matches!(t, Ty::Int(_) | Ty::Float(_)) {
        return Err("a zero fill needs a number");
    }
    match spec {
        "" | "p" => Ok(()),
        "x" | "X" if matches!(t, Ty::Int(_)) => Ok(()),
        "x" | "X" => Err("hex needs an integer"),
        s if s.len() > 1 && s.starts_with('.') && s[1..].bytes().all(|b| b.is_ascii_digit()) => {
            if matches!(t, Ty::Float(_)) {
                Ok(())
            } else {
                Err("a precision needs a float")
            }
        }
        _ => Err("not a format spec"),
    }
}

/// Is `e` a name, its fields and elements, with no call that could make a temporary?
fn makes_nothing(e: &Expr) -> bool {
    match &e.kind {
        ExprKind::Path(_) | ExprKind::Int(_) => true,
        ExprKind::Field { base, .. } => makes_nothing(base),
        ExprKind::Index { base, index } => makes_nothing(base) && makes_nothing(index),
        ExprKind::Deref(inner) => makes_nothing(inner),
        ExprKind::Unary { operand, .. } => makes_nothing(operand),
        ExprKind::Binary { lhs, rhs, .. } => makes_nothing(lhs) && makes_nothing(rhs),
        ExprKind::Cast { expr, .. } => makes_nothing(expr),
        _ => false,
    }
}
