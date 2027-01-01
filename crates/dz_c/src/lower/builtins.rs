//! The functions the compiler writes itself.

use super::*;

impl<'g, 'a> Lower<'g, 'a> {
    pub(super) fn builtin(&mut self, name: &str, args: &[ExprId], span: dz_span::Span) -> Expr {
        // `construct(dst, v)`, `destroy(x)` and `move_out(x)` work on storage: their first
        // argument is a place (spec §14.3).
        if matches!(name, "construct" | "destroy" | "move_out") {
            let Some(&first) = args.first() else {
                return self.unsupported("a builtin with no argument");
            };
            let ty = self.ty(first).clone();
            let place = self.place(first);
            let place = if place.is_simple() || matches!(place, Expr::Index(..)) {
                place
            } else {
                self.pointer_temp(&ty, place).deref()
            };
            match name {
                "construct" => {
                    let v = match args.get(1) {
                        Some(&v) => {
                            let given = self.ty(v).clone();
                            let x = self.expr(v);
                            self.coerce(x, &given, &ty)
                        }
                        None => self.g.default_built(&ty, None),
                    };
                    // `std::replace`, and `take` through it, fill a place a reference named,
                    // which may be the base of a derived struct (T-0807). Every other
                    // `construct` makes a whole value in raw storage.
                    let replace = self.g.res.lookup(self.g.res.prelude, "replace");
                    let refills = matches!(self.body.owner, BodyOwner::Fn(f) if Some(f) == replace);
                    let store = if refills { self.g.base_store_fn(&ty) } else { None };
                    self.stored(store, &ty, place, v);
                    return Expr::raw("0");
                }
                "destroy" => {
                    if let Some(glue) = self.g.drop_glue(&ty) {
                        self.push(Stmt::Expr(Expr::call(glue, vec![place.addr()])));
                    }
                    return Expr::raw("0");
                }
                _ => {
                    // The value leaves the storage, which is left raw. An aggregate leaves
                    // through a function that returns it (`Gen::move_out_fn`).
                    let aggregate = matches!(
                        ty,
                        Ty::Named { .. } | Ty::Tuple(_) | Ty::Optional(_) | Ty::Array { .. }
                    );
                    let value = if aggregate {
                        Expr::call(self.g.move_out_fn(&ty), vec![place.addr()])
                    } else {
                        place
                    };
                    return self.temp_of(&ty, value);
                }
            }
        }
        // An error's message is written by a cold function of its own (T-0617).
        let outer = std::mem::replace(&mut self.in_error, name == "error");
        let vals = self.args_in_order(args);
        self.in_error = outer;
        match name {
            // A `SourceLocation` given after the message is where the panic says it
            // happened: `assert` passes its caller's (spec §9.8, §12.7).
            "panic" => {
                let mut vals = vals.into_iter();
                let msg = vals.next().unwrap_or(Expr::raw("dz_str_of(\"\", 0)"));
                let loc = match vals.next() {
                    Some(loc) => loc,
                    None => self.location(span).addr(),
                };
                Expr::call("dz_panic_str", vec![msg, loc])
            }
            "unreachable" => {
                let loc = self.location(span).addr();
                Expr::call("dz_panic_unreachable", vec![loc])
            }
            "memcpy" | "memmove" => {
                // The two places are raw pointers: a `&str` or `&[]T` given for one is the
                // view's own address, not the view (spec §5.2).
                let tys: Vec<Ty> = args.iter().map(|a| self.ty(*a).clone()).collect();
                let vals = vals
                    .into_iter()
                    .zip(tys)
                    .map(|(v, t)| match &t {
                        _ if lends_view(&t) => {
                            if is_lvalue(&v) {
                                v.addr()
                            } else {
                                self.temp_of(&t, v).addr()
                            }
                        }
                        _ => v,
                    })
                    .collect();
                // `memmove` through a function of the runtime's, for Windows' own (T-1466).
                Expr::call(if name == "memmove" { "dz_memmove" } else { "memcpy" }, vals)
            }
            // A view of C memory kept for good, its pointer checked (spec §5.3, D-0176).
            "static_slice" => {
                let (Some(&first), [p, n]) = (args.first(), vals.as_slice()) else {
                    return self.unsupported("`static_slice` without two arguments");
                };
                let (Ty::Ptr { inner: elem, .. } | Ty::OwnPtr { inner: elem, .. }) =
                    self.ty(first).clone()
                else {
                    return self.unsupported("`static_slice` of what is no pointer");
                };
                let at = self.location(span).addr();
                let checked = Expr::call("dz_static_ptr", vec![p.clone(), at]);
                let ptr = Expr::cast(format!("{}*", self.g.c_ty(&elem)), checked);
                Expr::Compound(self.g.c_ty(&Ty::ConstSlice(elem)), vec![ptr, n.clone()])
            }
            // The value is put in memory and passed through a barrier the optimiser cannot
            // see into (`DZ_BLACKBOX`), so what comes back is opaque and what went in has
            // escaped: a benchmark's work is neither folded nor deleted (spec §19 M15). Passed
            // through as it was, `tests/bench` timed an empty loop at 1 ns.
            "blackbox" => {
                let (Some(&first), Some(v)) = (args.first(), vals.into_iter().next()) else {
                    return self.unsupported("`blackbox` with no argument");
                };
                let t = self.ty(first).clone();
                let tmp = self.temp_of(&t, v);
                self.push(Stmt::Expr(Expr::call("DZ_BLACKBOX", vec![tmp.clone().addr()])));
                tmp
            }
            // The size and alignment of what a pointer points at, as it was made (`Box`,
            // D-0104): a trait object's are in its table; anything else is its own type.
            "dyn_sizeof" | "dyn_alignof" => {
                let Some(&first) = args.first() else {
                    return self.unsupported("a builtin with no argument");
                };
                let pt = self.ty(first).clone();
                let v = vals.into_iter().next().unwrap_or(Expr::raw("0"));
                let size = name == "dyn_sizeof";
                if let Some(t) = self.g.trait_object(&pt) {
                    let v = if v.is_simple() { v } else { self.temp_of(&pt, v) };
                    let table = self.g.handle_table(t, v);
                    return table.arrow(if size { "dz_size" } else { "dz_align" });
                }
                let target = pointee(&pt).clone();
                // A polymorphic struct's is the size of the type it was made as, which its
                // table holds (spec §7.3, D-0104).
                if let Ty::Named { sym, .. } = &target {
                    if self.g.is_poly(*sym) {
                        let v = if v.is_simple() { v } else { self.temp_of(&pt, v) };
                        let head =
                            Expr::Cast("const dz_ptable_head*".into(), Box::new(v.arrow("dz_vt")));
                        return head.arrow(if size { "dz_size" } else { "dz_align" });
                    }
                }
                let c = self.g.c_ty(&target);
                Expr::raw(if size { format!("sizeof({c})") } else { format!("_Alignof({c})") })
            }
            // What is there runs its `reload`, or nothing does: `std`'s containers ask it of their
            // elements (T-1582).
            "reload_value" => {
                let at = vals.into_iter().next().unwrap_or(Expr::raw("0"));
                let of = args.first().map(|a| pointee(self.ty(*a)).clone());
                let glue = of.and_then(|t| self.g.reload_glue(&t));
                self.push(Stmt::Expr(match glue {
                    Some(glue) => Expr::call(glue, vec![at]),
                    None => Expr::cast("void".to_owned(), at),
                }));
                Expr::raw("0")
            }
            // `error(…)`: the checker built its `Error`, whose message is placed as any
            // `String` is (spec §9.2, T-0617); failing with it is the `return`'s.
            "error" => vals.into_iter().next().unwrap_or(Expr::raw("0")),
            // `str::from_utf8(bytes)`: the bytes as text when they are UTF-8 (spec §5.3).
            "str_from_utf8" => {
                let Some(&first) = args.first() else {
                    return self.unsupported("`str_from_utf8` with no argument");
                };
                let given = self.ty(first).clone();
                let v = vals.into_iter().next().unwrap_or(Expr::raw("0"));
                // An array, or a reference to one, is viewed as the slice, as any argument is.
                let st =
                    Ty::Slice { mutable: false, elem: std::sync::Arc::new(Ty::Int(IntTy::U8)) };
                let v = self.coerce_arg(Some(first), v, &given, &st);
                let v = if v.is_simple() { v } else { self.temp_of(&st, v) };
                let opt = self.g.c_ty(&Ty::Optional(std::sync::Arc::new(Ty::Str)));
                let ptr = v.clone().field("ptr");
                let len = v.field("len");
                Expr::Compound(
                    opt,
                    vec![
                        Expr::call("dz_utf8_valid", vec![ptr.clone(), len.clone()]),
                        Expr::call("dz_str_bytes", vec![ptr, len]),
                    ],
                )
            }
            // `char::from_u32(n)`: `n` as a `char` when it is a Unicode scalar value, below
            // the surrogates or above them up to 0x10FFFF (spec §5.1, §10.6, T-0394).
            "char_from_u32" => {
                let v = vals.into_iter().next().unwrap_or(Expr::raw("0"));
                let v = if v.is_simple() { v } else { self.temp_of(&Ty::Int(IntTy::U32), v) };
                let n = v.text();
                let opt = self.g.c_ty(&Ty::Optional(std::sync::Arc::new(Ty::Char)));
                let scalar = format!("({n} < 0xD800u || ({n} >= 0xE000u && {n} <= 0x10FFFFu))");
                Expr::Compound(opt, vec![Expr::raw(scalar), Expr::cast(self.g.c_ty(&Ty::Char), v)])
            }
            // `std`'s reading of the type table (spec §13.5).
            "dz_type_row" => {
                let index = vals.into_iter().next().unwrap_or(Expr::raw("0"));
                self.g.type_row(index)
            }
            other => self.unsupported(format!("the builtin `{other}`")),
        }
    }

    /// The native a profiled build calls for `native`, one that may wait (T-0515): it does the
    /// same, and says how long it waited and for what, which is told here by whose lock it is.
    /// `std` is as it is in any other build, so the other's C has nothing of this in it.
    pub(super) fn timed_wait(&mut self, native: String) -> String {
        if self.g.profile.is_none() {
            return native;
        }
        let timed = match native.as_str() {
            "dz_native_signal_wait" => "profile_signal_wait",
            "dz_native_mutex_lock_waited" => "profile_lock_region",
            "dz_native_mutex_lock" => {
                let of = match &self.body.owner {
                    BodyOwner::Fn(s) | BodyOwner::Method { owner: s, .. } => {
                        self.g.res.symbol(*s).name.as_str()
                    }
                    _ => "",
                };
                match of {
                    "Once" => "profile_lock_once",
                    "channel_lock" => "profile_lock_channel",
                    _ => "profile_lock_mutex",
                }
            }
            _ => return native,
        };
        self.g.natives.insert(timed.to_owned());
        format!("dz_native_{timed}")
    }
}
