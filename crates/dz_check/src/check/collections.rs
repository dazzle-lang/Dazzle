//! `[1, 2, 3]` where a `List`, a set or a map is wanted, and `List([1, 2, 3])` (spec §14.2, D-0278).
//!
//! The collection is made with room for all of it, and each element given to it in the order they are
//! written, as `push` and `insert` take one: an element moves in, and what `push` asks of it, that it
//! is no view the list cannot hold say, is asked here too. Every later phase sees those calls.

use super::*;

/// What a collection does with an element of a literal.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum CollectionKind {
    /// The method that takes one element.
    Each(&'static str),
    /// `insert`, which takes a key and a value.
    Entries,
    /// A `BinaryHeap`: made from a list of them, in fewer steps than a push of each.
    Heap,
}

/// How many numbers are a table to copy rather than a push of each.
const TABLE: usize = 8;

/// The local a literal is built in, a name no program can write.
pub(super) const MADE: &str = "made·";

impl Body<'_, '_> {
    /// Whether `sym` is one of `std`'s collections that a literal may be.
    pub(super) fn collection_kind(&self, sym: SymbolId) -> Option<CollectionKind> {
        let s = self.cx.res.symbol(sym);
        if s.module != self.cx.res.prelude || s.kind != SymbolKind::Struct {
            return None;
        }
        match s.name.as_str() {
            "List" => Some(CollectionKind::Each("push")),
            "Deque" => Some(CollectionKind::Each("push_back")),
            "HashSet" => Some(CollectionKind::Each("insert")),
            "HashMap" => Some(CollectionKind::Entries),
            "BinaryHeap" => Some(CollectionKind::Heap),
            _ => None,
        }
    }

    /// `List([1, 2, 3])`: what it is of is written, `List<u8>([1, 2])`, or the type wanted, or its
    /// elements', solved as a generic call's arguments are.
    pub(super) fn collection_of_literal(
        &mut self,
        sym: SymbolId,
        last: &PathSegment,
        kind: CollectionKind,
        elems: &[Expr],
        expected: Option<&Ty>,
        e: &Expr,
    ) -> Checked {
        let wanted = match self.wanted_inside(expected) {
            Some(Ty::Named { sym: s, args }) if s == sym && last.generics.is_empty() => Some(args),
            _ => None,
        };
        let args = match wanted {
            Some(args) if !args.iter().any(Ty::mentions_error) => args,
            _ => match self.element_types(sym, last, kind, elems, e.span) {
                Some(args) => args,
                None => return self.mk(e, Ty::Error, hir::ExprKind::Error),
            },
        };
        self.collection_literal(sym, &args, kind, elems, e)
    }

    /// What a literal's elements make the type parameters of `sym`; `None` where one of them is
    /// wrong, which was said.
    fn element_types(
        &mut self,
        sym: SymbolId,
        last: &PathSegment,
        kind: CollectionKind,
        elems: &[Expr],
        span: Span,
    ) -> Option<Vec<Ty>> {
        let generics = self.cx.table.type_params(sym).to_vec();
        let args = columns(generics.len(), kind, elems);
        // The constructor's signature, taking those.
        if last.generics.is_empty() {
            let wrong: Vec<&Expr> =
                args.iter().filter(|a| self.own_quiet(a).mentions_error()).collect();
            if !wrong.is_empty() {
                for a in wrong {
                    self.expr(a, None);
                }
                return None;
            }
        }
        let ctor = self.cx.table.struct_sig(sym)?.ctors.first()?;
        let any = ctor.params.first()?;
        let params = generics.iter().zip(&args).map(|(d, a)| {
            let len = if let ExprKind::ArrayLit(xs) = &a.kind { xs.len() as u64 } else { 0 };
            let elem = Arc::new(Ty::Param(d.param.clone()));
            let ty = Ty::Array { len, elem };
            crate::ParamSig { name: "items".to_owned(), ty, has_default: false, ..any.clone() }
        });
        let sig = FnSig { params: params.collect(), generics, ..ctor.clone() };
        let name = self.cx.res.symbol(sym).name.clone();
        let made = Some((Ty::Error, Ty::Error));
        Some(self.solve_call(&sig, last, &args, span, &name, false, made).1)
    }

    /// What `a`, a literal given for `param`, says of the types a call has yet to solve: `[1, n]` for a
    /// `List<T>` or a `&[]T` that `T` is its elements', a bare number among them waiting for the rest as
    /// any other does (spec §8.1). Whether it is such a literal.
    pub(super) fn tell_literal(
        &mut self,
        a: &Expr,
        param: &Ty,
        told: &mut Vec<(Ty, Ty)>,
        literals: &mut Vec<usize>,
    ) -> bool {
        match (&a.kind, param) {
            (ExprKind::Ref { expr, .. }, Ty::Ref { inner, .. }) => {
                self.tell_literal(expr, inner, told, literals)
            }
            (ExprKind::ArrayLit(elems), Ty::Named { sym, args }) => {
                let Some(kind) = self.collection_kind(*sym) else { return false };
                for x in elems {
                    match entry(x) {
                        Some((k, v)) if kind == CollectionKind::Entries => {
                            self.tell_element(k, &args[0], told, literals);
                            self.tell_element(v, &args[1], told, literals);
                        }
                        _ => self.tell_element(x, &args[0], told, literals),
                    }
                }
                true
            }
            (ExprKind::ArrayLit(elems), Ty::Slice { elem, .. }) => {
                for x in elems {
                    self.tell_element(x, elem, told, literals);
                }
                true
            }
            _ => false,
        }
    }

    fn tell_element(
        &mut self,
        x: &Expr,
        of: &Ty,
        told: &mut Vec<(Ty, Ty)>,
        literals: &mut Vec<usize>,
    ) {
        if self.tell_literal(x, of, told, literals) {
            return;
        }
        if matches!(x.kind, ExprKind::Str(_) | ExprKind::RawStr(_)) {
            literals.push(told.len());
        }
        told.push((of.clone(), self.own_quiet(x)));
    }

    /// The literal, as a `sym` of `args`.
    pub(super) fn collection_literal(
        &mut self,
        sym: SymbolId,
        args: &[Ty],
        kind: CollectionKind,
        elems: &[Expr],
        e: &Expr,
    ) -> Checked {
        let ty = Ty::Named { sym, args: args.to_vec() };
        let span = e.span;
        if let (CollectionKind::Heap, Some(list)) =
            (kind, self.cx.prelude_decl("List", SymbolKind::Struct))
        {
            let index = self.cx.table.struct_sig(sym).and_then(|s| {
                s.ctors
                    .iter()
                    .position(|c| matches!(c.params.first(), Some(p) if p.ty.named() == Some(list)))
            });
            let inner = CollectionKind::Each("push");
            let items = self.collection_literal(list, args, inner, elems, e).id;
            let callee = hir::Callee::Ctor { owner: sym, index: index.unwrap_or(0) };
            return self.mk(e, ty, hir::ExprKind::Call { callee, args: vec![items] });
        }
        // Each element, held to what it is one of, in the order they are written.
        let mut given: Vec<(Span, Vec<hir::ExprId>)> = Vec::with_capacity(elems.len());
        for x in elems {
            match (kind, entry(x)) {
                (CollectionKind::Entries, Some((k, v))) => {
                    let ids = vec![self.argument(k, &args[0]), self.argument(v, &args[1])];
                    given.push((x.span, ids));
                }
                (CollectionKind::Entries, None) => {
                    let c = self.expr(x, None);
                    if !c.ty.mentions_error() {
                        let shown = self.cx.name_of(&ty);
                        self.cx.error_help(
                            codes::TYPE_MISMATCH,
                            x.span,
                            "a map's entry is a key and a value",
                            "one value",
                            format!("a `{shown}` holds entries: write `key: value` (spec §14.2)"),
                        );
                    }
                }
                (_, Some((k, _))) if matches!(x.kind, ExprKind::Pair { .. }) => {
                    let shown = self.cx.name_of(&ty);
                    let keys = Span { start: k.span.start, end: x.span.end };
                    self.cx.error_help(
                        codes::TYPE_MISMATCH,
                        keys,
                        format!("a `{shown}` holds no keys"),
                        "a map's entry",
                        "a `HashMap` is what has entries; write the value alone (spec §14.2)",
                    );
                }
                _ => given.push((x.span, vec![self.argument(x, &args[0])])),
            }
        }
        let made = self.hir.local(MADE, ty.clone(), true, span, LocalKind::Let);
        let room = hir::ExprKind::Int(given.len() as i128);
        let room = self.hir.expr(span, Ty::Int(IntTy::Usize), room).id;
        let callee = hir::Callee::Ctor { owner: sym, index: 0 };
        let call = hir::ExprKind::Call { callee, args: vec![room] };
        let init = self.hir.expr(span, ty.clone(), call).id;
        let mut stmts =
            vec![self.hir.stmt(span, hir::StmtKind::Let { local: Some(made), init: Some(init) })];
        // Many numbers go in at once, as one table to copy, where a push of each is that much more C
        // to compile and to run.
        let numbers = matches!(args[0], Ty::Int(_) | Ty::Float(_) | Ty::Bool | Ty::Char);
        let extend = (sym == self.cx.prelude_decl("List", SymbolKind::Struct).unwrap_or(sym))
            .then(|| self.cx.prelude_decl("Extend", SymbolKind::Trait))
            .flatten()
            .filter(|_| numbers && given.len() >= TABLE && kind == CollectionKind::Each("push"));
        if let Some(owner) = extend {
            let parts = given.drain(..).flat_map(|(_, ids)| ids).collect::<Vec<_>>();
            let table = Ty::Array { len: parts.len() as u64, elem: Arc::new(args[0].clone()) };
            let table = self.hir.expr(span, table, hir::ExprKind::ArrayLit(parts)).id;
            let recv = self.hir.expr(span, ty.clone(), hir::ExprKind::Local(made)).id;
            let (name, method_args) = ("extend".to_owned(), Vec::new());
            let callee = hir::Callee::Method { recv, owner, name, method_args };
            let call = hir::ExprKind::Call { callee, args: vec![table] };
            let call = self.hir.expr(span, Ty::Void, call).id;
            stmts.push(self.hir.stmt(span, hir::StmtKind::Expr(call)));
        }
        let (method, ret) = match kind {
            CollectionKind::Each("insert") => ("insert", Ty::Bool),
            CollectionKind::Each(name) => (name, Ty::Void),
            _ => ("insert", Ty::Void),
        };
        for (at, args) in given {
            let recv = self.hir.expr(span, ty.clone(), hir::ExprKind::Local(made)).id;
            let (name, method_args) = (method.to_owned(), Vec::new());
            let callee = hir::Callee::Method { recv, owner: sym, name, method_args };
            let call = self.hir.expr(at, ret.clone(), hir::ExprKind::Call { callee, args }).id;
            stmts.push(self.hir.stmt(at, hir::StmtKind::Expr(call)));
        }
        let local = self.hir.expr(span, ty.clone(), hir::ExprKind::Local(made)).id;
        let moved = self.hir.expr(span, ty.clone(), hir::ExprKind::Move(local)).id;
        stmts.push(self.hir.stmt(span, hir::StmtKind::Expr(moved)));
        let body = self.hir.block(span, stmts);
        self.mk(e, ty, hir::ExprKind::Block(body))
    }

    /// `["sword": 10]` where no map is wanted.
    pub(super) fn entries_of_no_map(
        &mut self,
        entry: &Expr,
        want: Option<&Ty>,
        elems: &[Expr],
        e: &Expr,
    ) -> Checked {
        let (at, message) = match want {
            Some(t) if !t.is_wildcard() => (
                entry.span,
                format!("expected `{}`, found the entries of a map", self.cx.name_of(t)),
            ),
            _ => (e.span, "nothing here says what these entries are of".to_owned()),
        };
        self.cx.error_help(
            codes::TYPE_MISMATCH,
            at,
            message,
            "a key and a value",
            "give it a type, `let prices: HashMap<&str, i32> = [\"sword\": 10]`, or write \
             `HashMap([\"sword\": 10])` (spec §14.2)",
        );
        for x in elems {
            self.expr(x, None);
        }
        self.mk(e, Ty::Error, hir::ExprKind::Error)
    }
}

/// An array of what each of a collection's `n` type parameters is read from: the elements, or the
/// keys and the values.
fn columns(n: usize, kind: CollectionKind, elems: &[Expr]) -> Vec<Expr> {
    let mut columns: Vec<Vec<Expr>> = vec![Vec::new(); n];
    for x in elems {
        match entry(x) {
            Some((k, v)) if kind == CollectionKind::Entries => {
                columns[0].push(k.clone());
                columns[1].push(v.clone());
            }
            _ => columns[0].push(x.clone()),
        }
    }
    let array = |xs: Vec<Expr>| {
        let span = Span { start: xs.first()?.span.start, end: xs.last()?.span.end };
        Some(Expr { span, kind: ExprKind::ArrayLit(xs) })
    };
    columns.into_iter().filter_map(array).collect()
}

/// A map's entry, `key: value` or `(key, value)`.
fn entry(x: &Expr) -> Option<(&Expr, &Expr)> {
    match &x.kind {
        ExprKind::Pair { key, value } => Some((key, value)),
        ExprKind::Tuple(parts) => match parts.as_slice() {
            [key, value] => Some((key, value)),
            _ => None,
        },
        _ => None,
    }
}
