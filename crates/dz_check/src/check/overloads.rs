//! Which overload a call means (spec §7.2, §15.2).

use super::*;

impl Body<'_, '_> {
    /// Which of several same-named methods a first argument picks (spec §18.27): the one
    /// its type fits, preferring an exact match and then the type an untyped literal would
    /// default to. A literal that fits several and defaults to none of them is ambiguous.
    /// With nothing fitting, the first is returned and the argument check reports.
    pub(super) fn pick_overload(
        &mut self,
        sigs: &[FnSig],
        arg: Option<&Ty>,
        span: Span,
        name: &str,
    ) -> usize {
        let Some(arg) = arg else { return 0 };
        let first = |s: &FnSig| s.params.first().map(|p| p.ty.peeled().clone());
        let fits: Vec<usize> = (0..sigs.len())
            .filter(|&i| first(&sigs[i]).is_some_and(|p| assignable(&p, arg.peeled())))
            .collect();
        if fits.len() <= 1 {
            return fits.first().copied().unwrap_or(0);
        }
        for want in [arg.peeled().clone(), arg.defaulted()] {
            let exact: Vec<usize> =
                fits.iter().copied().filter(|&i| first(&sigs[i]).as_ref() == Some(&want)).collect();
            if exact.len() == 1 {
                return exact[0];
            }
        }
        let shown = self.cx.name_of(arg);
        self.cx.error_help(
            codes::AMBIGUOUS_CALL,
            span,
            format!("more than one `{name}` accepts `{shown}`"),
            "ambiguous call",
            "give the argument a type — `3 as i64`, say — so that exactly one fits \
             (spec §18.27)",
        );
        fits[0]
    }

    /// Which of a type's constructors a call reaches (spec §7.2): one that takes this many
    /// arguments — counting the ones its defaults supply — and whose parameters each
    /// argument fits. Several fitting is settled by exact types, as for an overload set
    /// (§18.27), and is otherwise ambiguous. With none fitting, the first that takes this
    /// many arguments is returned, and checking the arguments against it reports why.
    pub(super) fn pick_ctor(
        &mut self,
        ctors: &[FnSig],
        args: &[Expr],
        span: Span,
        name: &str,
    ) -> usize {
        self.pick_by_args(ctors, args, span, &format!("constructor of `{name}`"), false)
    }

    /// An imported C++ function's overload, chosen as a constructor is (spec §15.3): by
    /// how many arguments the call gives, counting defaults, and then by their types,
    /// exact matches settling a tie. Returns `sym` itself when it is not overloaded.
    pub(super) fn pick_foreign_overload(
        &mut self,
        sym: SymbolId,
        args: &[Expr],
        span: Span,
    ) -> SymbolId {
        let Some(set) = self.cx.res.overloads.get(&sym).cloned() else { return sym };
        let sigs: Vec<FnSig> = set
            .iter()
            .filter_map(|s| match self.cx.table.get(*s) {
                Some(ItemSig::Fn(f)) => Some(f.clone()),
                _ => None,
            })
            .collect();
        if sigs.len() != set.len() {
            return sym;
        }
        let name = self.cx.res.symbol(sym).name.clone();
        let index = self.pick_by_args(&sigs, args, span, &format!("`{name}`"), true);
        set[index]
    }

    /// The shared half of [`Self::pick_ctor`] and [`Self::pick_foreign_overload`]; `what`
    /// names the candidates in the ambiguity error, and `by_param` types each argument
    /// against each candidate's parameter rather than once on its own.
    pub(super) fn pick_by_args(
        &mut self,
        ctors: &[FnSig],
        args: &[Expr],
        span: Span,
        what: &str,
        by_param: bool,
    ) -> usize {
        if ctors.len() <= 1 {
            return 0;
        }
        let positional = args.iter().take_while(|a| !matches!(a.kind, ExprKind::Named { .. }));
        let positional: Vec<&Expr> = positional.collect();
        let n = positional.len();
        // The names passed, which a candidate must have, past those given by position, and
        // with them every parameter it has no default for (spec §7.2).
        let names: Vec<&str> = args[n..]
            .iter()
            .filter_map(|a| match &a.kind {
                ExprKind::Named { name, .. } => Some(name.name.as_str()),
                _ => None,
            })
            .collect();
        let takes = |s: &FnSig| match s.variadic {
            Some(v) => n >= v,
            None if names.is_empty() => s.required() <= n && n <= s.params.len(),
            None => {
                let at = |m: &str| s.params.iter().position(|p| p.name == m);
                n <= s.params.len()
                    && names.iter().all(|m| at(m).is_some_and(|k| k >= n))
                    && s.params
                        .iter()
                        .enumerate()
                        .all(|(k, p)| k < n || p.has_default || names.contains(&p.name.as_str()))
            }
        };
        let by_count: Vec<usize> = (0..ctors.len()).filter(|&i| takes(&ctors[i])).collect();
        if by_count.len() <= 1 {
            return by_count.first().copied().unwrap_or(0);
        }
        let tys: Vec<Ty> = positional.iter().map(|a| self.expr_quiet(a)).collect();
        // An imported overload's arguments are typed as its own parameters would type them,
        // so a literal takes the type its context gives it: `"Flag"` is a `cstr` where one
        // is wanted, and a `str` with no context at all (spec §15.3).
        let per: Vec<Vec<Ty>> = (0..ctors.len())
            .map(|i| {
                if !by_param {
                    return tys.clone();
                }
                let params = &ctors[i].params;
                positional
                    .iter()
                    .enumerate()
                    .map(|(k, a)| match params.get(k) {
                        Some(p) => self.expr_quiet_as(a, &p.ty),
                        None => tys[k].clone(),
                    })
                    .collect()
            })
            .collect();
        // A generic struct's type parameter fits anything here: what it is solved to is
        // decided once the constructor is chosen. The type around it still has to fit, so
        // `items: List<T>` is not a candidate for `BinaryHeap(16)`, which only
        // `capacity: usize` takes.
        let fits = |i: usize, exact: bool| {
            let s = &ctors[i];
            s.params.iter().zip(&per[i]).take(s.variadic.unwrap_or(usize::MAX)).all(|(p, a)| {
                if p.ty.has_params() || a.is_wildcard() {
                    return !exact && (a.is_wildcard() || shape_fits(&p.ty, a));
                }
                if exact {
                    p.ty == *a || p.ty == a.defaulted()
                } else {
                    assignable(&p.ty, a)
                }
            })
        };
        let fitting: Vec<usize> = by_count.iter().copied().filter(|&i| fits(i, false)).collect();
        match fitting.as_slice() {
            [] => return by_count[0],
            [one] => return *one,
            _ => {}
        }
        let exact: Vec<usize> = fitting.iter().copied().filter(|&i| fits(i, true)).collect();
        if let [one] = exact.as_slice() {
            return *one;
        }
        let shown: Vec<String> = tys.iter().map(|t| self.cx.name_of(t)).collect();
        self.cx.error_help(
            codes::AMBIGUOUS_CALL,
            span,
            format!("more than one {what} accepts ({})", shown.join(", ")),
            if by_param { "ambiguous call" } else { "ambiguous constructor call" },
            if by_param {
                "give an argument a type — `3 as i64`, say — or pass the argument a default \
                 would have supplied, so that exactly one overload fits (spec §15.3)"
            } else {
                "give an argument a type — `3 as i64`, say — or pass the argument a default \
                 would have supplied, so that exactly one constructor fits (spec §7.2)"
            },
        );
        fitting[0]
    }
}

/// Is `e` a number written out, `0.5`, `-1` or `2.0 * 3.0`, which has no type of its own
/// until its context gives it one (spec §2.5)? Decided from the syntax, so asking costs
/// nothing: probing the left operand of every operator instead would check a long sum
/// `a + b + c + …` once more at each level.
pub(super) fn literal_shaped(e: &Expr) -> bool {
    use BinaryOp::*;
    match &e.kind {
        ExprKind::Int(_) | ExprKind::Float(_) => true,
        ExprKind::Unary { op: UnaryOp::Neg | UnaryOp::BitNot, operand } => literal_shaped(operand),
        ExprKind::Binary {
            op: Add | Sub | Mul | Div | Rem | BitAnd | BitOr | BitXor | Shl | Shr,
            lhs,
            rhs,
        } => literal_shaped(lhs) && literal_shaped(rhs),
        _ => false,
    }
}

/// Can `actual` be passed where some instantiation of the generic `pattern` is wanted? Its
/// parameters are solved from `actual` as a call solves them, any left unsolved become
/// wildcards, which fit anything, and the result must fit as `assignable` says. A type that
/// is still generic after that (a projection, `T::Item`) is taken to fit, since only
/// solving it could tell.
fn shape_fits(pattern: &Ty, actual: &Ty) -> bool {
    let mut solved = HashMap::new();
    unify(pattern, actual, &mut solved);
    // Unified with itself, a type names each of its parameters once.
    let mut params = HashMap::new();
    unify(pattern, pattern, &mut params);
    for id in params.into_keys() {
        solved.entry(id).or_insert(Ty::Error);
    }
    let shape = ty::substitute(pattern, &solved);
    shape.has_params() || assignable(&shape, actual)
}
