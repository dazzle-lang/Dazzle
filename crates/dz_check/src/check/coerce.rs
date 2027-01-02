//! A value given where a type is wanted: what converts by itself, and what is said when nothing does (spec §5.4).

use super::*;

impl Body<'_, '_> {
    /// A `&Derived` where a `&Base` is wanted, and a `^Derived` where a `^Base` is
    /// (spec §7.3, 18.32).
    ///
    /// Free, because the base's fields come first and the C++ output is real single
    /// inheritance — so the two are the same address. Behind a reference or a pointer
    /// only: a *by-value* `Derived` where a `Base` is wanted would have to drop the
    /// derived half, which is C++'s slicing and is an error here. Not through a slice
    /// either, where the element stride would be the derived type's.
    ///
    /// And a `&Derived` where a `(&Base)?` is wanted: the reference converts, and is there.
    pub(super) fn base_convertible(&self, expected: &Ty, actual: &Ty) -> bool {
        if let (Ty::Optional(want), Ty::Ref { .. }) = (expected, actual) {
            return matches!(**want, Ty::Ref { .. }) && self.base_convertible(want, actual);
        }
        let (want_mut, want, have_mut, have) = match (expected, actual) {
            (Ty::Ref { mutable: wm, inner: w }, Ty::Ref { mutable: hm, inner: h })
            | (
                Ty::Ptr { mutable: wm, inner: w },
                Ty::Ptr { mutable: hm, inner: h }
                | Ty::OwnPtr { mutable: hm, inner: h }
                | Ty::Ref { mutable: hm, inner: h },
            ) => (*wm, w, *hm, h),
            _ => return false,
        };
        // Writability follows the ordinary rule: a read-only view never gains the right
        // to write (spec §5.2).
        if want_mut && !have_mut {
            return false;
        }
        match (want.as_ref(), have.as_ref()) {
            // `&Square` where a `&Shape` is wanted: a fat pointer to it, when `Square`
            // implements `Shape` (spec §7.6, §18.6). A trait object is not converted to
            // another trait's, even a supertrait's. `Self` in a trait's default body is the
            // implementer: it converts to the trait's object, and no object converts to it.
            (Ty::Named { sym, args }, have)
                if self.cx.res.symbol(*sym).kind == SymbolKind::Trait
                    && (have.named() != Some(*sym) || have.is_own_self()) =>
            {
                let wanted = TraitRef { trait_sym: *sym, args: args.clone(), span: Span::DUMMY };
                !want.is_own_self()
                    && !have.is_wildcard()
                    && (have.is_own_self()
                        || !have
                            .named()
                            .is_some_and(|h| self.cx.res.symbol(h).kind == SymbolKind::Trait))
                    && self.cx.table.implements(have, &wanted)
            }
            (Ty::Named { sym: base, args: ba }, Ty::Named { sym: derived, args: da }) => {
                self.is_base_of(*base, ba, *derived, da)
            }
            _ => false,
        }
    }

    /// `c` made the `&Trait` that `want` is, where it is a `&` of a text or a slice, or of a `view`
    /// type parameter, which may be one: C holds such a reference as the view itself, so where
    /// the view is kept has to be known here. A cast says it, and `storage::object_of_a_copy`
    /// whether what is made an object is a copy (spec §7.6, T-1377). Any other `c` as it is.
    pub(super) fn object_of_a_view(&mut self, c: Checked, want: &Ty, span: Span) -> Checked {
        let want = match self.subst(want) {
            Ty::Optional(inner) => (*inner).clone(),
            t => t,
        };
        if !crate::storage::is_object(self.cx.res, &want) {
            return c;
        }
        let have = self.subst(&c.ty);
        let Ty::Ref { mutable: false, inner } = &have else { return c };
        if !crate::storage::may_be_text(&self.cx.table, inner)
            || !self.base_convertible(&want, &have)
        {
            return c;
        }
        self.expect(&want, &have, span);
        self.hir.expr(span, want, hir::ExprKind::Cast { operand: c.id, explicit: false })
    }

    /// Is `base<ba>` an ancestor of `derived<da>` — the struct, and at those arguments?
    /// `Button : Panel<i32>` is a `Panel<i32>` and not a `Panel<f32>` (spec §7.3, T-0035).
    pub(super) fn is_base_of(
        &self,
        base: SymbolId,
        ba: &[Ty],
        derived: SymbolId,
        da: &[Ty],
    ) -> bool {
        self.cx.table.inherits_from(derived, base)
            && self.cx.table.args_as(derived, da, base).as_slice() == ba
    }

    /// `Rc<Button>` where an `Rc<UiElement>` is wanted, and the same for `Weak` and `Box`:
    /// a handle to a derived struct is a handle to its base, as `&Button` is a `&UiElement`
    /// (spec §14.5, 18.64). The handles keep what they need to drop the value as the type it
    /// was made as, and codegen gives each handle instance a converting constructor.
    pub(super) fn handle_upcast(&self, expected: &Ty, actual: &Ty) -> bool {
        let (Ty::Named { sym: want, args: wa }, Ty::Named { sym: have, args: ha }) =
            (expected, actual)
        else {
            return false;
        };
        let symbol = self.cx.res.symbol(*want);
        if want != have
            || symbol.module != self.cx.res.prelude
            || !matches!(symbol.name.as_str(), "Rc" | "Weak" | "Box")
        {
            return false;
        }
        match (wa.as_slice(), ha.as_slice()) {
            // A C++ class's base may be anywhere in it, so a handle's pointer to one is not
            // a pointer to the other (T-0018): only a Dazzle struct's base converts.
            ([Ty::Named { sym: base, args: ba }], [Ty::Named { sym: derived, args: da }]) => {
                self.is_base_of(*base, ba, *derived, da)
                    && self.cx.table.with_bases(*derived).contains(base)
            }
            _ => false,
        }
    }

    /// A `Box` is one word, and its drop reaches a derived value's own drop and size through
    /// the vtable, so it converts only to a `Box` of a base with one: a `virtual` method,
    /// its own or a base's (spec §14.5, D-0104). As in C++, where a `unique_ptr<Base>`
    /// deleting a derived value through a base with no virtual destructor is undefined.
    fn refuse_box_upcast_not_virtual(&mut self, expected: &Ty, actual: &Ty, span: Span) {
        let Ty::Named { sym, args } = expected else { return };
        if self.cx.res.symbol(*sym).name != "Box" {
            return;
        }
        let [Ty::Named { sym: base, .. }] = args.as_slice() else { return };
        if self.cx.table.struct_sig(*base).is_some_and(|s| s.polymorphic) {
            return;
        }
        let e = self.cx.name_of(expected);
        let a = self.cx.name_of(actual);
        let b = self.cx.name_of(&args[0]);
        self.cx.error_help(
            codes::BOX_UPCAST_NOT_VIRTUAL,
            span,
            format!("a `{a}` cannot be used as a `{e}`: `{b}` has no `virtual` method"),
            format!("dropping this through a `{e}` would drop and free only a `{b}`"),
            format!(
                "a `Box` reaches what it holds through the vtable, so give `{b}` a `virtual` \
                 method, or keep the `{a}`; an `Rc<{b}>` converts without one (spec §14.5)"
            ),
        );
    }

    /// Whether C holds a `t?` as it holds a `t`, with null for `none` (spec §9.3), so that a
    /// function taking the one is called as a function taking the other is: a reference it
    /// holds as one pointer, a plain function, and C's text. `dz_c`'s `niche` says the same of
    /// more types. What this leaves out is refused, so it errs that way: a `&T` of a type
    /// parameter, which is a view of two words where `T` is a `&str`, and a `&Trait`.
    fn stored_as_its_optional(&self, t: &Ty) -> bool {
        match t {
            Ty::Fn { view: false, .. } | Ty::CStr | Ty::ConstCStr => true,
            Ty::Ref { inner, .. } => match &**inner {
                Ty::Named { sym, .. } => self.cx.res.symbol(*sym).kind != SymbolKind::Trait,
                Ty::Bool | Ty::Char | Ty::Int(_) | Ty::Float(_) | Ty::Array { .. } => true,
                _ => false,
            },
            _ => false,
        }
    }

    /// `actual`, a function's type, as one that takes no more than `expected` gives: a function
    /// whose parameter is a `(&T)?` stands where one whose parameter is a `&T` is wanted, since
    /// it is only ever given a `&T` (spec §8.1, D-0227). Only where the two are stored the same,
    /// since the call converts nothing. `actual` as it was, where that changes nothing.
    pub(super) fn given_less(&self, expected: &Ty, actual: Ty) -> Ty {
        let wanted = match expected {
            Ty::Optional(inner) => &**inner,
            t => t,
        };
        let Ty::Fn { params: want, .. } = wanted else { return actual };
        match actual {
            Ty::Fn { params, ret, kills, main_thread, is_unsafe, view }
                if params.len() == want.len() =>
            {
                let params = params.iter().zip(want.iter()).map(|(have, want)| match have {
                    Ty::Optional(inner)
                        if !matches!(want, Ty::Optional(_))
                            && self.stored_as_its_optional(inner) =>
                    {
                        (**inner).clone()
                    }
                    _ => have.clone(),
                });
                Ty::Fn { params: params.collect(), ret, kills, main_thread, is_unsafe, view }
            }
            t => t,
        }
    }

    /// Two function types that differ in whether a parameter may be `none`, where neither may
    /// stand for the other (spec §8.1, D-0227): what to write instead.
    fn optional_parameter_help(&self, expected: &Ty, actual: &Ty) -> Option<String> {
        let wanted = match expected {
            Ty::Optional(inner) => &**inner,
            t => t,
        };
        let (Ty::Fn { params: want, .. }, Ty::Fn { params: have, .. }) = (wanted, actual) else {
            return None;
        };
        if want.len() != have.len() {
            return None;
        }
        want.iter().zip(have.iter()).find_map(|(w, h)| match (w, h) {
            (Ty::Optional(w), h) if !matches!(h, Ty::Optional(_)) && assignable(w, h) => {
                let h = self.cx.name_of(h);
                Some(format!(
                    "whoever calls it may give it `none`, which a function taking a `{h}` cannot \
                     be given: make its parameter optional, or wrap it in a closure that says \
                     what `none` does (spec §8.1)"
                ))
            }
            (w, Ty::Optional(h)) if !matches!(w, Ty::Optional(_)) && assignable(h, w) => {
                let (w, h) = (self.cx.name_of(w), self.cx.name_of(&Ty::Optional(h.clone())));
                Some(format!(
                    "a `{w}` and a `{h}` are stored differently, and a call through a function \
                     value converts nothing: wrap it in a closure, which takes the `{w}` and \
                     calls it (spec §8.1)"
                ))
            }
            _ => None,
        })
    }

    /// A trait object needs its implementation's vtable, and only a non-generic
    /// implementation has one yet: `impl<T> Shape for Box<T>` would need one per instance.
    fn refuse_generic_impl_object(&mut self, expected: &Ty, actual: &Ty, span: Span) {
        let expected = match expected {
            Ty::Optional(want) => want,
            t => t,
        };
        let (Some(want), Some(have)) = (pointee(expected), pointee(actual)) else { return };
        let Ty::Named { sym, args } = want else { return };
        if self.cx.res.symbol(*sym).kind != SymbolKind::Trait {
            return;
        }
        let r = TraitRef { trait_sym: *sym, args: args.clone(), span: Span::DUMMY };
        let Some((idx, _)) = self.cx.table.impl_of(&r, have) else { return };
        if self.cx.table.impls()[idx].generics.is_empty() {
            return;
        }
        self.cx.error_help(
            codes::CODEGEN_UNSUPPORTED,
            span,
            "a trait object of a type whose implementation is generic is not supported yet",
            "implemented by a generic `impl`",
            "owed by M12 — pass a type with a non-generic `impl`, or use a generic parameter \
             bounded by the trait (spec §7.6)",
        );
    }

    /// Would a by-value `actual` fit `expected` if slicing were allowed? Used only to tell
    /// someone who wrote one what to write instead.
    fn would_slice(&self, expected: &Ty, actual: &Ty) -> bool {
        match (expected, actual) {
            (Ty::Named { sym: base, args: ba }, Ty::Named { sym: derived, args: da }) => {
                self.is_base_of(*base, ba, *derived, da)
            }
            _ => false,
        }
    }

    /// A function whose result may be memory of a view struct's own, where the type's `in` names the
    /// struct whole, and so only what it views ([`crate::ties::lends_its_own`]).
    /// Gives whether it was.
    pub(super) fn refuse_lending_its_own(
        &mut self,
        expected: &Ty,
        actual: &Ty,
        span: Span,
    ) -> bool {
        let found = crate::ties::lends_inside(&self.cx.table, expected, actual);
        let Some((path, owner)) = found else { return false };
        let (own, path) =
            (self.cx.res.symbol(owner).name.clone(), dz_ast::dump::tie_path_str(path));
        self.cx.error_help(
            codes::FN_RESULT_TOO_WIDE,
            span,
            format!("this function's result may point into `{path}`, which is `{own}`'s own"),
            "its result ends with the view struct",
            format!(
                "a view struct stands for what it views, so a call through the function type keeps \
                 the result when the `{own}` is gone: name the field in the type, `in {path}` \
                 (spec §6.7)"
            ),
        );
        true
    }

    /// The type two arms or elements settle on, [`join`], with what each lends of a view struct's own
    /// said by it ([`crate::ties::lends_inside`]).
    pub(super) fn joined(&self, a: &Ty, b: &Ty) -> Option<Ty> {
        let t = join(a, b)?;
        let says = |t: &Ty| {
            [a, b].iter().all(|x| {
                assignable(t, x) && crate::ties::lends_inside(&self.cx.table, t, x).is_none()
            })
        };
        let lends = |x: &Ty| crate::ties::lends_inside(&self.cx.table, &t, x).is_some();
        if !lends(a) && !lends(b) {
            return Some(t);
        }
        [a, b].into_iter().find(|t| says(t)).cloned()
    }

    pub(super) fn expect(&mut self, expected: &Ty, actual: &Ty, span: Span) {
        let expected = self.subst(expected);
        let given = self.subst(actual);
        let actual = self.given_less(&expected, given.clone());
        // One that takes less and still does not fit is said as it was written.
        let actual = if assignable(&expected, &actual) { actual } else { given };
        self.want_literal_type(span, &expected);
        // A generic type with an argument that failed was reported where it was made (invariant
        // 6). Only that: a `null` is a pointer to nothing known, which nobody was told of.
        let failed = |t: &Ty| matches!(t, Ty::Named { args, .. } if args.contains(&Ty::Error));
        if assignable(&expected, &actual) || failed(&expected) || failed(&actual) {
            self.refuse_lending_its_own(&expected, &actual, span);
            return;
        }
        // `null` has no type of its own to name, but for the pointer it was wanted as.
        if matches!(&actual, Ty::Ptr { inner, .. } if matches!(**inner, Ty::Error)) {
            let wanted = self.cx.name_of(&expected);
            self.cx.error_help(
                codes::TYPE_MISMATCH,
                span,
                format!("expected `{wanted}`, found `null`"),
                "`null` is a pointer to nothing",
                "only a pointer, `^T`, can be `null`: a value that may be absent is an optional, \
                 `T?`, and `none` when it is (spec §9.1)",
            );
            return;
        }
        if self.base_convertible(&expected, &actual) {
            self.refuse_generic_impl_object(&expected, &actual, span);
            return;
        }
        if self.handle_upcast(&expected, &actual) {
            self.refuse_box_upcast_not_virtual(&expected, &actual, span);
            return;
        }
        // A whole `Derived` where a `Base` is wanted: C++ would silently drop the derived
        // half, which is the one thing 18.32 rules out.
        if self.would_slice(&expected, &actual) {
            let e = self.cx.name_of(&expected);
            let a = self.cx.name_of(&actual);
            self.cx.error_help(
                codes::TYPE_MISMATCH,
                span,
                format!("expected `{e}`, found `{a}`"),
                format!("a whole `{a}`, which is bigger than a `{e}`"),
                format!(
                    "a `{a}` is a `{e}` only behind a reference or a pointer — write \
                     `&…` or `^…`. Copying one into a `{e}` would drop everything `{a}` \
                     adds, which Dazzle does not do silently (spec §7.3)"
                ),
            );
            return;
        }
        // Text for C ends in a zero byte, which a `&str` need not (spec §5.3, §15).
        if matches!(expected, Ty::CStr | Ty::RawCStr) && matches!(actual, Ty::Str | Ty::ConstStr) {
            let wanted = self.cx.name_of(&expected);
            self.cx.error_help(
                codes::TYPE_MISMATCH,
                span,
                format!("expected `{wanted}`, found `&str`"),
                "this text need not end in a zero byte",
                "C reads text up to a zero byte, which a `&str` may not have. Keep the text in a \
                 `String` and pass `s.as_cstr()`; a literal may be passed as it is (spec §5.3)",
            );
            return;
        }
        // Text that may die where text that cannot is wanted (spec §5.3).
        if expected == Ty::ConstStr && actual == Ty::Str {
            self.cx.error_help(
                codes::TYPE_MISMATCH,
                span,
                "expected `const &str`, found `&str`",
                "this text may point into memory that dies",
                "a `const &str` is text in static storage, a literal or a constant's, and nothing \
                 ever kills it; a `str` may view a `String`, so it cannot become one. Keep the \
                 text as a `String`, or make the field or result a `str` (spec §5.3)",
            );
            return;
        }
        // A `view fn` where a plain function is wanted (spec §7.8).
        if let (Ty::Fn { view: false, .. }, Ty::Fn { view: true, .. }) = (&expected, &actual) {
            self.cx.error_help(
                codes::TYPE_MISMATCH,
                span,
                format!(
                    "expected `{}`, found `{}`",
                    self.cx.name_of(&expected),
                    self.cx.name_of(&actual)
                ),
                "this may be a closure",
                "a `view fn` may hold a closure, which views the locals it captured, so it \
                 is no plain function: make the parameter, field or local a `view fn` too, \
                 or pass a named function (spec §7.8)",
            );
            return;
        }
        // A value of a function type that cannot fail, where one that may is wanted (spec
        // §8.1): the function, named here, would fit.
        if let (Ty::Fn { ret: want, .. }, Ty::Fn { ret: got, .. }) = (&expected, &actual) {
            if matches!(**want, Ty::Fallible(_)) && !matches!(**got, Ty::Fallible(_)) {
                self.cx.error_help(
                    codes::TYPE_MISMATCH,
                    span,
                    format!(
                        "expected `{}`, found `{}`",
                        self.cx.name_of(&expected),
                        self.cx.name_of(&actual)
                    ),
                    "a function value that cannot fail",
                    "a function that cannot fail fits a `!->` function type where the function \
                     itself is named, which gives it a stand-in returning its value as a \
                     success; a value already of a plain function type has none: name the \
                     function here, or make the local or parameter `!->` too (spec §8.1)",
                );
                return;
            }
        }
        // One unsafe to call, where the type says that calling is safe (spec §5.4, D-0235).
        let wanted_fn = match &expected {
            Ty::Optional(inner) => &**inner,
            t => t,
        };
        let given_fn = match (&expected, &actual) {
            (Ty::Optional(_), Ty::Optional(inner)) => &**inner,
            (_, t) => t,
        };
        if let (
            Ty::Fn { params, ret, kills, main_thread, is_unsafe: ty::Unsafe(false), .. },
            Ty::Fn { is_unsafe: ty::Unsafe(true), .. },
        ) = (wanted_fn, given_fn)
        {
            let vouched = Ty::Fn {
                params: params.clone(),
                ret: ret.clone(),
                kills: kills.clone(),
                main_thread: *main_thread,
                is_unsafe: ty::Unsafe(true),
                view: true,
            };
            if assignable(&vouched, given_fn) {
                let wanted = self.cx.name_of(wanted_fn);
                self.cx.error_help(
                    codes::TYPE_MISMATCH,
                    span,
                    format!(
                        "expected `{}`, found `{}`",
                        self.cx.name_of(&expected),
                        self.cx.name_of(&actual)
                    ),
                    "a function that is unsafe to call",
                    format!(
                        "a call through a `{wanted}` needs no `unsafe`, and one through this \
                         does: C gave the pointer, which may be of another type than C declares, \
                         or it is an `unsafe fn`. Write the type `unsafe fn(…)`; or, where you \
                         know what the function is, say so once, `f as ^void as {wanted}` in \
                         `unsafe`; or give a function of your own that calls it (spec §5.4, \
                         §15.2)"
                    ),
                );
                return;
            }
        }
        // One that would be handed a function pointer from C and says that calling it is safe:
        // a callback C passes a callback to.
        if let (Ty::Fn { params: want, .. }, Ty::Fn { params: got, .. }) = (wanted_fn, given_fn) {
            let asks = |t: &Ty| {
                let t = match t {
                    Ty::Optional(inner) => &**inner,
                    t => t,
                };
                matches!(t, Ty::Fn { is_unsafe: ty::Unsafe(true), .. })
            };
            let at = want.iter().zip(got).position(|(w, g)| asks(w) && !asks(g));
            if let Some(i) = at.filter(|_| want == got) {
                let theirs = self.cx.name_of(&want[i]);
                self.cx.error_help(
                    codes::TYPE_MISMATCH,
                    span,
                    format!(
                        "expected `{}`, found `{}`",
                        self.cx.name_of(&expected),
                        self.cx.name_of(&actual)
                    ),
                    "takes a function that is safe to call, and is handed one that is not",
                    format!(
                        "C hands this function a pointer of its own, whose call is vouched for: \
                         write the parameter `{theirs}`, and call it in `unsafe` (spec §15.2)"
                    ),
                );
                return;
            }
        }
        // A function that runs on the main thread only, where any thread may call it
        // (spec §22.5), a C callback's `(fn(…))?` among them (D-0151).
        let callback = match &expected {
            Ty::Optional(inner) if matches!(**inner, Ty::Fn { .. }) => Some((**inner).clone()),
            _ => None,
        };
        if let (
            Ty::Fn { params, ret, kills, main_thread: MainThread(false), .. },
            Ty::Fn { main_thread: MainThread(true), .. },
        ) = (callback.as_ref().unwrap_or(&expected), &actual)
        {
            let on_main = Ty::Fn {
                params: params.clone(),
                ret: ret.clone(),
                kills: kills.clone(),
                main_thread: MainThread(true),
                is_unsafe: ty::Unsafe(true),
                // Probes ask one thing each: whether a function or a closure fits is not it.
                view: true,
            };
            if assignable(&on_main, &actual) {
                let help = if callback.is_some() {
                    "a C callback may be called on any thread the library runs, so a function \
                     that touches a plain static or C that needs the main thread cannot be one; \
                     hand it a function that runs anywhere, or, if the library calls it back \
                     only on the thread that called the library, name the function that takes \
                     it, or the field or the global that holds it, in the recipe's `same_thread` \
                     (spec §15.1, §22.5)"
                } else {
                    "a function type without `#[main_thread]` may be called on any thread, so a \
                     function that touches a plain static or C that needs the main thread cannot \
                     be one; write the type `#[main_thread] fn(…)`, or store a function that runs \
                     anywhere (spec §22.5)"
                };
                self.cx.error_help(
                    codes::MAIN_THREAD_FN_VALUE,
                    span,
                    "this function runs on the main thread only, and the function type does not say so",
                    "a `#[main_thread]` function",
                    help,
                );
                return;
            }
        }
        // A function that would fit but for what it lends (spec §22.12). Asked first, since
        // the probe below stands for any clauses at all, and no such type allows a `lends`.
        if let (
            Ty::Fn { kills: wider, .. },
            Ty::Fn { params, ret, kills: narrow, main_thread, is_unsafe, .. },
        ) = (&expected, &actual)
        {
            let mut unlent = narrow.clone();
            if let FnKills::Known { lends, .. } = &mut unlent {
                *lends = Arc::from([]);
            }
            let rest = Ty::Fn {
                params: params.clone(),
                ret: ret.clone(),
                kills: unlent,
                main_thread: *main_thread,
                is_unsafe: *is_unsafe,
                view: false,
            };
            if !narrow.lends_within(wider) && assignable(&expected, &rest) {
                let listed = |k: &FnKills| match k {
                    FnKills::Known { lends, .. } if !lends.is_empty() => lends
                        .iter()
                        .map(|p| format!("`{}`", dz_ast::dump::tie_path_str(p)))
                        .collect::<Vec<_>>()
                        .join(", "),
                    _ => "nothing".to_owned(),
                };
                let (may, allowed) = (listed(narrow), listed(wider));
                self.cx.error_help(
                    codes::LENDING_FN_AS_VALUE,
                    span,
                    format!("this function lends {may}, and the function type allows {allowed}"),
                    "lends more than the type allows",
                    "a call through a function type puts what it gives on the heap, and keeps \
                     its arguments apart, by the type's `lends`: name the parameter there, \
                     `fn(w: &mut World) kills w lends w`, or store a function that lends no \
                     more (spec §22.12)",
                );
                return;
            }
        }
        // One given to C that may end views of a static (spec §6.7, §15.2): a call into C says
        // nothing of what the functions it was given do, so nobody holding such a view is told.
        if let (Ty::Fn { kills: FnKills::Unknown, .. }, Ty::Fn { kills, .. }) =
            (wanted_fn, given_fn)
        {
            let mut silent = given_fn.clone();
            if let Ty::Fn { kills: k, .. } = &mut silent {
                *k = FnKills::Unknown;
            }
            if !kills.kills_no_static() && assignable(wanted_fn, &silent) {
                let paths = match kills {
                    FnKills::Known { paths, .. } => &paths[..],
                    FnKills::Unknown => &[],
                };
                let may = paths
                    .iter()
                    .map(|p| format!("`{}`", dz_ast::dump::tie_path_str(p)))
                    .collect::<Vec<_>>()
                    .join(", ");
                self.cx.error_help(
                    codes::FN_KILLS_TOO_MUCH,
                    span,
                    format!("this function kills {may}, and C, which would call it, cannot say so"),
                    "ends views of a static from inside a call into C",
                    "C may run it in any later call, and a call into C says nothing of it, so a \
                     view of the static would not be known to have ended: have it set a flag, or \
                     add to an array of a fixed length, and do the rest after C returns; or keep \
                     what it changes in an `Rc` (spec §6.7, §15.2)",
                );
                return;
            }
        }
        // A clause that names no parameter is reported at the type, and covers not even
        // itself: "expected `X`, found `X`" (invariant 6, T-1373).
        if let (Ty::Fn { kills: a, .. }, Ty::Fn { kills: b, .. }) = (&expected, &actual) {
            if a.unresolved() || b.unresolved() {
                return;
            }
        }
        // A function that would fit but for its clauses (spec §6.7): what it kills, or
        // where its result points.
        if let (Ty::Fn { params, ret, kills: wider, .. }, Ty::Fn { kills: narrow, .. }) =
            (&expected, &actual)
        {
            let any = Ty::Fn {
                params: params.clone(),
                ret: ret.clone(),
                // Its own, which it is always within.
                kills: narrow.clone(),
                main_thread: MainThread(true),
                is_unsafe: ty::Unsafe(true),
                view: true,
            };
            let listed = |paths: &[dz_ast::TiePath]| {
                paths
                    .iter()
                    .map(|p| format!("`{}`", dz_ast::dump::tie_path_str(p)))
                    .collect::<Vec<_>>()
                    .join(", ")
            };
            // Where its owned result lives, and what it sends (D-0097, T-0202).
            if assignable(&any, &actual) && !narrow.homes_within(wider) {
                let homes = |k: &FnKills| match k {
                    FnKills::Known { homes, .. } if !homes.is_empty() => {
                        format!("in {}", listed(homes))
                    }
                    _ => "built where its caller keeps it".to_owned(),
                };
                let (may, allowed) = (homes(narrow), homes(wider));
                self.cx.error_help(
                    codes::FN_RESULT_TOO_WIDE,
                    span,
                    format!(
                        "this function's result is {may}, and the function type's is {allowed}"
                    ),
                    "its result lives where the type does not say",
                    "a call through a function type keeps the result where the type's `in` says, \
                     so a result left in an input's home needs the type to say so, `fn(xs: &mut \
                     List<String>) -> String in xs@home`, or store a function whose result is \
                     built for its caller (spec §6.7)",
                );
                return;
            }
            if assignable(&any, &actual) && !narrow.sends_within(wider) {
                let sends = |k: &FnKills| match k {
                    FnKills::Known { sends, .. } if !sends.is_empty() => sends
                        .iter()
                        .map(|s| {
                            format!(
                                "`{} to {}`",
                                dz_ast::dump::tie_path_str(&s.what),
                                dz_ast::dump::tie_path_str(&s.to)
                            )
                        })
                        .collect::<Vec<_>>()
                        .join(", "),
                    _ => "nothing".to_owned(),
                };
                let (may, allowed) = (sends(narrow), sends(wider));
                self.cx.error_help(
                    codes::FN_SENDS_TOO_MUCH,
                    span,
                    format!("this function sends {may}, and the function type allows {allowed}"),
                    "sends more than the type allows",
                    "a function type's `sends` is the most a function stored in it may hand from \
                     one input to another, and a call through it places its arguments by that: \
                     name it in the type, `fn(xs: &mut List<String>, s: String) kills xs@items \
                     sends s to xs`, or store a function that sends no more (spec §6.7)",
                );
                return;
            }
            if assignable(&any, &actual) && !narrow.results_within(wider, params) {
                let shown = |k: &FnKills| match k {
                    FnKills::Known { results, .. } if !results.is_empty() => {
                        let paths: Vec<String> =
                            results.iter().map(dz_ast::dump::tie_path_str).collect();
                        match paths.len() {
                            1 => format!("`{}`", paths[0]),
                            _ => format!("any of `{}`", paths.join("`, `")),
                        }
                    }
                    _ => "its one view input".to_owned(),
                };
                let (may, allowed) = (shown(narrow), shown(wider));
                self.cx.error_help(
                    codes::FN_RESULT_TOO_WIDE,
                    span,
                    format!(
                        "this function's result may point into {may}, and the function type's \
                         into {allowed}"
                    ),
                    "its result may point where the type does not allow",
                    "a function type's `in` is everything the result of a function stored in it \
                     may point into, and every call through it relies on that: widen the type, \
                     `fn(a: &T, b: &T) -> &T in (a, b)`, or store a function whose result points \
                     into no more (spec §6.7)",
                );
                return;
            }
            if assignable(&any, &actual) {
                let shown = |k: &FnKills| match k {
                    FnKills::Known { paths, .. } if paths.is_empty() => "nothing".to_owned(),
                    FnKills::Known { paths, .. } => paths
                        .iter()
                        .map(|p| format!("`{}`", dz_ast::dump::tie_path_str(p)))
                        .collect::<Vec<_>>()
                        .join(", "),
                    FnKills::Unknown => "whatever its `&mut` arguments reach".to_owned(),
                };
                let (may, allowed) = (shown(narrow), shown(wider));
                self.cx.error_help(
                    codes::FN_KILLS_TOO_MUCH,
                    span,
                    format!("this function kills {may}, and the function type allows {allowed}"),
                    "kills more than the type allows",
                    "a function type's `kills` clause is the most a function stored in it may \
                     kill, and every call through it relies on that: name the kill in the \
                     type, `fn(xs: &mut List<i32>) kills xs@items`, or store a function that \
                     kills no more (spec §6.7)",
                );
                return;
            }
        }
        let e = self.cx.name_of(&expected);
        let a = self.cx.name_of(&actual);
        // A fallible call that reached a value position was never consumed (spec §9.7).
        if let Ty::Fallible(_) = &actual {
            self.cx.error_help(
                codes::UNUSED_RESULT,
                span,
                "fallible call not consumed",
                "this may fail, and the failure would be discarded",
                "add an `or` clause here: `f() or return`, or `f() or <fallback>` \
                 (spec §9.7)",
            );
            return;
        }
        // `^T` → `&T` is the one conversion that can fail, so it is written out (§5.2).
        if let (
            Ty::Ref { inner: want, .. },
            Ty::Ptr { inner: got, .. } | Ty::OwnPtr { inner: got, .. },
        ) = (&expected, &actual)
        {
            if assignable(want, got) {
                self.cx.error_help(
                    codes::POINTER_NEEDS_CHECK,
                    span,
                    format!("expected `{e}`, found `{a}`"),
                    "a pointer may be null; a reference may not",
                    "check it once where it enters scope: `let x = p or return`, or \
                     `or unreachable` if it provably cannot be null (spec §5.2)",
                );
                return;
            }
        }
        // A lookup's result where its old `^T` is written, or the other way: `(&T)?` is the
        // reference or nothing, `^T` C's pointer (T-0323).
        let opt_ref_of = |o: &Ty, p: &Ty| match (o, p) {
            (Ty::Optional(r), Ty::Ptr { inner, .. }) => {
                matches!(&**r, Ty::Ref { inner: i, .. } if assignable(i, inner) || assignable(inner, i))
            }
            _ => false,
        };
        if opt_ref_of(&actual, &expected) || opt_ref_of(&expected, &actual) {
            let (written, wanted) = if opt_ref_of(&actual, &expected) {
                (e.clone(), a.clone())
            } else {
                (a.clone(), e.clone())
            };
            self.cx.error_help(
                codes::TYPE_MISMATCH,
                span,
                format!("expected `{e}`, found `{a}`"),
                format!("this is `{a}`"),
                format!(
                    "a lookup gives a reference or nothing, `{wanted}`, which is not C's pointer \
                     `{written}`: write `{wanted}` where `{written}` is written, and `none` where \
                     `null` is (spec §5.6, T-0323)"
                ),
            );
            return;
        }
        // The value itself where a reference to it is wanted: `look(self)` in a `&mut self`
        // method, for a `world: &mut World` (T-0308). A reference is never taken silently.
        if let Ty::Ref { mutable, .. } = &expected {
            let lent = Ty::Ref { mutable: *mutable, inner: Arc::new(actual.clone()) };
            if !matches!(actual, Ty::Ref { .. }) && assignable(&expected, &lent) {
                let amp = if *mutable { "&mut " } else { "&" };
                // Named in the help, and offered as an edit, only where it is a place: `&`
                // before `a + b` would bind to `a`.
                let place = self.cx.map.try_get(self.cx.file).and_then(|f| {
                    let text = f.text().get(span.start as usize..span.end as usize)?;
                    let named = |part: &str| {
                        part.chars().next().is_some_and(|c| c.is_alphabetic() || c == '_')
                            && part.chars().all(|c| c.is_alphanumeric() || c == '_')
                    };
                    text.split('.').all(named).then(|| text.to_owned())
                });
                let shown = place.as_deref().unwrap_or("…");
                let help = if place.as_deref() == Some("self") {
                    format!(
                        "in a method `self` is the value, whether the receiver is written \
                         `&self`, `&mut self` or `self`: pass a reference to it, `{amp}self` \
                         (spec §7.3)"
                    )
                } else if place.is_some() {
                    format!(
                        "a reference is written where it is made, never taken silently: \
                         `{amp}{shown}` (spec §5.2)"
                    )
                } else {
                    format!(
                        "a reference is written where it is made, never taken silently: \
                         write `{}` before this (spec §5.2)",
                        amp.trim_end()
                    )
                };
                let mut d =
                    Diagnostic::error(codes::TYPE_MISMATCH, format!("expected `{e}`, found `{a}`"))
                        .at(self.cx.file, span, format!("this is `{a}`"))
                        .with_help(help);
                // Offered, not applied by `dz fix`: where the value is a local being
                // returned, a reference to it is the wrong answer.
                if place.is_some() {
                    let at = Span { start: span.start, end: span.start };
                    let edit = dz_diag::Edit { file: self.cx.file, span: at, text: amp.to_owned() };
                    d = d.with_suggestion(format!("write `{amp}{shown}`"), vec![edit]);
                }
                self.cx.diags.push(d);
                return;
            }
        }
        // `&x`, an `&i32`, where an `&i32?` is wanted: the value would be made into one, and what a
        // reference refers to is not (T-1509).
        if let (Some(want), Some(have)) =
            (referred(&expected, false), referred(&actual, matches!(expected, Ty::Slice { .. })))
        {
            if want != have && assignable(want, have) {
                let (w, h) = (self.cx.name_of(want), self.cx.name_of(have));
                self.cx.error_help(
                    codes::TYPE_MISMATCH,
                    span,
                    format!("expected `{e}`, found `{a}`"),
                    format!("this is `{a}`"),
                    format!(
                        "what is referred to is a `{h}`, and is not made into a `{w}`: make one \
                         first, `let made: {w} = …`, and refer to that (spec §5.2)"
                    ),
                );
                return;
            }
        }
        // `SDL_PushEvent`'s `u32` given `sdl::SDL_EventType::SDL_QUIT` (T-0413).
        let d = Diagnostic::error(codes::TYPE_MISMATCH, format!("expected `{e}`, found `{a}`")).at(
            self.cx.file,
            span,
            format!("this is `{a}`"),
        );
        let (d, said) = self.with_c_enumerator_constant(d, (span, &actual, &expected));
        if said {
            self.cx.diags.push(d);
            return;
        }
        // `names.get("k")` on a `HashMap<String, V>`: Rust's `get(&str)` through `Borrow`
        // (T-0059). The text is looked up as it is, with no `String` built.
        let string = self.cx.prelude_decl("String", SymbolKind::Struct);
        let wants_string = matches!(&expected, Ty::Ref { inner, .. }
            if matches!(&**inner, Ty::Named { sym, .. } if Some(*sym) == string));
        if wants_string && matches!(actual, Ty::Str | Ty::ConstStr) {
            self.cx.diags.push(d.with_help(
                "a `&str` is not a `&String`: a `HashMap<String, V>` or a `HashSet<String>` is \
                 looked up by text with `get_str`, `get_mut_str`, `contains_str` and \
                 `remove_str`, and `String(text)` makes a `String` where one is wanted (spec \
                 §14.4)",
            ));
            return;
        }
        // `take(t)` wanting a `u64`, where `t` is `i32` only because `1..20` had nothing to
        // type it: the type belongs at the literal, not a cast at each use (T-0475).
        if expected.is_numeric() && actual.is_numeric() {
            if let Some(d) = self.literal_typed_mismatch(&expected, &actual, span) {
                self.cx.diags.push(d);
                return;
            }
        }
        // A numeric mismatch is almost always someone expecting an implicit widening.
        if expected.is_numeric() && actual.is_numeric() {
            self.cx.error_help(
                codes::TYPE_MISMATCH,
                span,
                format!("expected `{e}`, found `{a}`"),
                format!("this is `{a}`"),
                format!(
                    "Dazzle has no implicit numeric conversions, not even widening \
                     (spec §5.1) — write `... as {e}`"
                ),
            );
        } else if let Some(help) = self
            .implicit_as_help(&expected, &actual)
            .or_else(|| self.optional_parameter_help(&expected, &actual))
            .or_else(|| self.literal_made_into(&expected, &actual))
        {
            self.cx.error_help(
                codes::TYPE_MISMATCH,
                span,
                format!("expected `{e}`, found `{a}`"),
                format!("this is `{a}`"),
                help,
            );
        } else {
            self.cx.error(
                codes::TYPE_MISMATCH,
                span,
                format!("expected `{e}`, found `{a}`"),
                format!("this is `{a}`"),
            );
        }
    }

    /// Why a type that converts to `expected` did not convert here (spec §7.2): this is not
    /// an argument, its conversion is only ever written, or reaching `expected` would take
    /// two of them. What to write instead is the `as` (spec §10.6).
    fn implicit_as_help(&self, expected: &Ty, actual: &Ty) -> Option<String> {
        let tsym = self.cx.prelude_trait("ImplicitAs")?;
        let written = self.cx.prelude_trait("As")?;
        let source = match actual {
            Ty::Ref { inner, .. } => (**inner).clone(),
            t => t.clone(),
        };
        let to = |t: &Ty| TraitRef { trait_sym: tsym, args: vec![t.clone()], span: Span::DUMMY };
        let (e, a) = (self.cx.name_of(expected), self.cx.name_of(&source));
        if self.cx.table.implements(&source, &to(expected)) {
            return Some(format!(
                "`{a}` converts to `{e}` on its own only where it is passed as an argument, \
                 so that what the conversion borrows is not kept past the call (spec §7.2); \
                 here, write the conversion: `... as {e}` (spec §10.6)"
            ));
        }
        let only_written = TraitRef { trait_sym: written, ..to(expected) };
        if self.cx.table.implements(&source, &only_written) {
            return Some(format!(
                "`{a}` converts to `{e}` only where `as` says so: write `... as {e}` (spec §10.6)"
            ));
        }
        let via = self
            .cx
            .table
            .traits_of(&source)
            .into_iter()
            .filter(|r| r.trait_sym == tsym)
            .filter_map(|r| r.args.first().cloned())
            .find(|mid| self.cx.table.implements(mid, &to(expected)))?;
        let m = self.cx.name_of(&via);
        Some(format!(
            "`{a}` converts to `{m}` and `{m}` to `{e}`, but an argument is converted once at \
             most (spec §7.2); write the first conversion: `... as {m}`"
        ))
    }

    /// `sdl::SDL_EventType::SDL_QUIT` written at `span` where an integer is wanted or
    /// compared: the untyped constant the header's unscoped enumerator also is,
    /// `sdl::SDL_QUIT`, which an integer takes as it is (spec §15.2, T-0413). `None` unless
    /// `ty` is an imported enum, `other` an integer, the text a path to one of its variants,
    /// and the header has that constant beside the enum.
    fn c_enumerator_constant(&self, span: Span, ty: &Ty, other: &Ty) -> Option<String> {
        let (Ty::Named { sym, .. }, Ty::Int(_)) = (ty, other) else { return None };
        let res = self.cx.res;
        let enum_sym = res.symbol(*sym);
        if enum_sym.kind != SymbolKind::Enum || res.cpp_path(*sym).is_none() {
            return None;
        }
        let file = self.cx.map.try_get(self.cx.file)?;
        let text = file.text().get(span.start as usize..span.end as usize)?;
        let segments: Vec<&str> = text.split("::").collect();
        let named = |s: &&str| {
            s.chars().next().is_some_and(|c| c.is_alphabetic() || c == '_')
                && s.chars().all(|c| c.is_alphanumeric() || c == '_')
        };
        let [head @ .., _, variant] = segments.as_slice() else { return None };
        if !segments.iter().all(named) || enum_sym.member(variant).is_none() {
            return None;
        }
        let constant = res.lookup(enum_sym.module, variant)?;
        if res.symbol(constant).kind != SymbolKind::Const {
            return None;
        }
        Some(head.iter().chain([variant]).copied().collect::<Vec<_>>().join("::"))
    }

    /// [`Self::c_enumerator_constant`] said on `d` as a help and the edit that writes it;
    /// `d` as it was when there is none.
    pub(super) fn with_c_enumerator_constant(
        &self,
        d: Diagnostic,
        at: (Span, &Ty, &Ty),
    ) -> (Diagnostic, bool) {
        let (span, ty, other) = at;
        let Some(constant) = self.c_enumerator_constant(span, ty, other) else { return (d, false) };
        let wanted = self.cx.name_of(other);
        let edit = dz_diag::Edit { file: self.cx.file, span, text: constant.clone() };
        let d = d
            .with_help(format!(
                "a C enum's enumerator is also an untyped integer constant, `{constant}`, which \
                 is a `{wanted}` as it is (spec §15.2); or cast it"
            ))
            .with_fix(format!("write `{constant}`"), vec![edit]);
        (d, true)
    }

    /// Check `e`, then apply the one rule that needs both a type and a place.
    ///
    /// Coercing a fixed array to a `[]mut T` hands out write access to the array's
    /// elements, so the array itself has to be writable — a question `assignable` cannot
    /// answer, because it sees types and not places (spec §5.3, §18.22). Every context
    /// that supplies an expected type goes through here, so the rule is stated once.
    ///
    /// The other coercion that needs a node is reading a `&T` where a `T` is wanted: it
    /// copies the referent (spec §5.2, §18.35). Made explicit as a `Deref` so flow sees the
    /// read — and reports `DZ0402` when `T` is move-only — and codegen sees the copy.
    /// Whether `expected` is a `const &str` or a `(const &str)?`, where text that never dies
    /// keeps its type (spec §5.3, T-0611).
    pub(super) fn wants_const_str(&self, expected: Option<&Ty>) -> bool {
        match expected.map(|t| self.subst(t)) {
            Some(Ty::ConstStr) => true,
            Some(Ty::Optional(inner)) => *inner == Ty::ConstStr,
            _ => false,
        }
    }

    /// The argument `a`, checked as `c`, converted where its type implements
    /// `ImplicitAs<want>` and is not already a `want`. A temporary lives until the call it
    /// is an argument of returns.
    ///
    /// Never to a parameter's own type parameter: the conversion is chosen by the
    /// type wanted, and a generic call's arguments are what decide that type (§8.1).
    pub(super) fn implicit_as(&mut self, c: &Checked, want: &Ty, a: &Expr) -> Option<hir::ExprId> {
        let want = self.subst(want);
        let got = self.subst(&c.ty);
        if want.is_wildcard() || got.is_wildcard() || want.has_params() {
            return None;
        }
        if assignable(&want, &got) || self.base_convertible(&want, &got) {
            return None;
        }
        // A C `const char*` parameter, `^cstr`, takes a borrowed `&cstr`, so a `String` or a
        // `Path` converts to that for it (spec §7.2, §15.2).
        let want = if want == Ty::RawCStr { Ty::CStr } else { want };
        self.converted(c, &want, "ImplicitAs", a, a.span)
    }

    /// `As<want>::convert` called on `c`, the value of `place`, when its type, or what a
    /// reference to it refers to, implements `by`: `As` where the conversion is written, and
    /// `ImplicitAs`, which requires `As` and has no method of its own, where it is not. The
    /// value is the receiver, so it is borrowed as any `&self` method borrows it.
    pub(super) fn converted(
        &mut self,
        c: &Checked,
        want: &Ty,
        by: &str,
        place: &Expr,
        span: Span,
    ) -> Option<hir::ExprId> {
        let (want, got) = (self.subst(want), self.subst(&c.ty));
        let source = match &got {
            Ty::Ref { inner, .. } => (**inner).clone(),
            t => t.clone(),
        };
        let trait_sym = self.cx.prelude_trait(by)?;
        let r = TraitRef { trait_sym, args: vec![want.clone()], span: Span::DUMMY };
        if !self.cx.table.implements(&source, &r) {
            return None;
        }
        self.refuse_unaddressable_receiver(place);
        let callee = hir::Callee::Method {
            recv: c.id,
            owner: self.cx.prelude_trait("As")?,
            name: "convert".to_owned(),
            method_args: Vec::new(),
        };
        Some(self.hir.expr(span, want, hir::ExprKind::Call { callee, args: Vec::new() }).id)
    }
}

/// `^str` or `^[]T`: text or a slice that may be absent, whose empty case is `null`. It is
/// held as an optional (spec §5.3, §5.6).
pub(super) fn view_pointer(t: &Ty) -> bool {
    matches!(t, Ty::Optional(i) if matches!(**i, Ty::Str | Ty::Slice { .. }))
}

/// What a reference, a pointer or a slice of this type is to: an element for a slice, and for a
/// reference to an array wanted as one.
fn referred(t: &Ty, as_slice: bool) -> Option<&Ty> {
    match t {
        Ty::Slice { elem, .. } => Some(elem),
        Ty::Ref { inner, .. } | Ty::Ptr { inner, .. } | Ty::OwnPtr { inner, .. } => {
            match &**inner {
                Ty::Array { elem, .. } if as_slice => Some(elem),
                t => Some(t),
            }
        }
        _ => None,
    }
}
