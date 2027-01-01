//! Which memory a value is built in: a region, the heap or an arena (spec §6.7, §16).

use super::*;

impl<'g, 'a> Lower<'g, 'a> {
    /// Declares the region of block `id` (spec §14.6, T-0117): a `ScopeArena`, first in its
    /// block and first among what its scope drops, so it is dropped last, after every value
    /// the block placed in it.
    pub(super) fn open_region(&mut self, id: BlockId) {
        let Some(sym) = self.g.res.lookup(self.g.res.prelude, "ScopeArena") else { return };
        let ty = Ty::Named { sym, args: Vec::new() };
        let c = self.g.c_ty(&ty);
        // Built on the heap: nothing places a value made at its defaults.
        let v = self.g.default_built(&ty, None);
        let name = region_name(id);
        self.push(Stmt::Decl { ty: c, name: name.clone(), init: Some(v) });
        // The region's site, a hash of where its block starts, by which
        // the region stack tells a region that recurs from a one-off. The
        // file is named by its module and its path inside the module's
        // folder, `/` between, so a program's sites are the same wherever
        // it is checked out and on every system (T-0490): which of them
        // share a slot of the stack's table must not depend on the folder.
        let span = self.body.block(id).span;
        let key = match self.g.map.try_get(self.body.file) {
            Some(f) => {
                let l = f.location(span.start as usize);
                let module = self.g.res.module_of_file(self.body.file).map(|m| self.g.ws.module(m));
                let path = match module {
                    Some(m) => {
                        let inside = f.path().strip_prefix(&m.root_dir).unwrap_or(f.path());
                        let parts: Vec<String> = inside
                            .components()
                            .map(|c| c.as_os_str().to_string_lossy().into_owned())
                            .collect();
                        format!("{}:{}", m.name, parts.join("/"))
                    }
                    None => f.path().display().to_string(),
                };
                format!("{path}:{}:{}", l.line, l.column)
            }
            None => format!("{}", span.start),
        };
        // What the profiler's report calls it, by the same number (T-0511).
        if self.g.profile.is_some() {
            let line = self
                .g
                .map
                .try_get(self.body.file)
                .map_or(0, |f| f.location(span.start as usize).line);
            let label =
                profile_name(self.g, &self.body.owner).unwrap_or_else(|| self.fn_c_name.clone());
            let region = format!("dz_pr_{}_{}", self.fn_c_name, self.profile_regions);
            self.profile_regions += 1;
            self.lifted.push_str(&format!(
                "static dz_prof_region {region} = {{{}, {}u, 0}};\n",
                self.profile_site(&label, line),
                crate::region_site(&key),
            ));
            self.push(Stmt::Expr(Expr::call(
                "dz_prof_region_open",
                vec![Expr::raw(region).addr()],
            )));
        }
        self.push(Stmt::Assign {
            place: Expr::raw(format!("{name}.m_site")),
            op: "=",
            value: Expr::raw(format!("{}u", crate::region_site(&key))),
        });
        if let Some(glue) = self.g.drop_glue(&ty) {
            self.scopes.last_mut().unwrap().drops.insert(0, (Expr::raw(name).addr(), glue));
        }
    }

    /// Declares the shared region of block `id` (T-0521): a `SharedArena`, dropped after every
    /// value the block placed in it, as a region is.
    pub(super) fn open_shared(&mut self, id: BlockId) {
        let Some(sym) = self.g.res.lookup(self.g.res.prelude, "SharedArena") else { return };
        let ty = Ty::Named { sym, args: Vec::new() };
        let c = self.g.c_ty(&ty);
        let v = self.g.default_value(&ty);
        let name = shared_name(id);
        self.push(Stmt::Decl { ty: c, name: name.clone(), init: Some(v) });
        if let Some(glue) = self.g.drop_glue(&ty) {
            self.scopes.last_mut().unwrap().drops.insert(0, (Expr::raw(name).addr(), glue));
        }
    }

    /// Declares the two regions the local `l` uses in turn (spec §14.6, T-0398): a `TurnArena`,
    /// dropped after the local, as a region is.
    pub(super) fn open_turn(&mut self, l: LocalId) {
        let Some(ty) = self.g.turn_arena() else { return };
        let c = self.g.c_ty(&ty);
        let v = self.g.default_value(&ty);
        let name = turn_name(l);
        self.push(Stmt::Decl { ty: c, name: name.clone(), init: Some(v) });
        if let Some(glue) = self.g.drop_glue(&ty) {
            self.scopes.last_mut().unwrap().drops.insert(0, (Expr::raw(name).addr(), glue));
        }
    }

    /// After a whole value is assigned to `target` and the one before it dropped, where `target`
    /// is a local with two regions used in turn: the old value's is emptied, and is the next's.
    pub(super) fn turn(&mut self, target: ExprId) {
        let ExprKind::Local(l) = self.body.expr(target).kind else { return };
        if !self.turns.iter().any(|(_, t)| *t == l) {
            return;
        }
        if let Some(f) = self.g.turn_method("turn") {
            let arena = Expr::raw(turn_name(l)).addr();
            self.push(Stmt::Expr(Expr::call(f, vec![arena])));
        }
    }

    /// Where a call placed anywhere but the heap has its placement, and where that is.
    pub(super) fn placed(&self, call: ExprId) -> Option<(usize, dz_flow::placement::Placed)> {
        self.placement.as_ref()?.placed(call)
    }

    /// What the call being lowered passes for its result placement.
    pub(super) fn result_arg(&mut self) -> Expr {
        match self.call_expr {
            Some(e) => self.call_placement(e),
            None => self.heap_placement(),
        }
    }

    /// The heap's placement, `Allocators::Global`, as a `^mut Allocator`.
    pub(super) fn heap_placement(&mut self) -> Expr {
        let ty = self.g.allocator_ptr();
        match self.g.res.lookup(self.g.res.prelude, "Allocators") {
            Some(sym) => self.assoc_const(sym, "Global", &ty),
            None => self.unsupported("`#placement` with no `Allocators`"),
        }
    }

    /// What `call`, to a function that takes a result placement, passes for it (spec §14.6,
    /// T-0117): the region of its block, this body's own result placement, or the heap.
    /// Placement in a container's home or an owner's arena is not built yet: the heap.
    pub(super) fn call_placement(&mut self, call: ExprId) -> Expr {
        use dz_flow::placement::Placed;
        let placed = self.placed(call).map(|(_, p)| p);
        match placed {
            Some(Placed::Region(block)) if self.regions.contains(&block) => {
                let Some(sym) = self.g.res.lookup(self.g.res.prelude, "ScopeArena") else {
                    return self.heap_placement();
                };
                let arena = Ty::Named { sym, args: Vec::new() };
                let r = Ty::Ref { mutable: true, inner: std::sync::Arc::new(arena) };
                let v = Expr::raw(region_name(block)).addr();
                let ty = self.g.allocator_ptr();
                self.coerce(v, &r, &ty)
            }
            Some(Placed::Shared(block)) if self.shared.contains(&block) => {
                let Some(sym) = self.g.res.lookup(self.g.res.prelude, "SharedArena") else {
                    return self.heap_placement();
                };
                let arena = Ty::Named { sym, args: Vec::new() };
                let r = Ty::Ref { mutable: true, inner: std::sync::Arc::new(arena) };
                let v = Expr::raw(shared_name(block)).addr();
                let ty = self.g.allocator_ptr();
                self.coerce(v, &r, &ty)
            }
            Some(Placed::Turn(l)) if self.turns.iter().any(|(_, t)| *t == l) => {
                let arena = self.g.res.lookup(self.g.res.prelude, "ScopeArena");
                let (Some(sym), Some(next)) = (arena, self.g.turn_method("next")) else {
                    return self.heap_placement();
                };
                let arena = Ty::Named { sym, args: Vec::new() };
                let r = Ty::Ref { mutable: true, inner: std::sync::Arc::new(arena) };
                let v = Expr::call(next, vec![Expr::raw(turn_name(l)).addr()]);
                let ty = self.g.allocator_ptr();
                self.coerce(v, &r, &ty)
            }
            Some(Placed::Result) if self.g.takes_result(&self.body.owner) => {
                Expr::raw(RESULT_PLACEMENT)
            }
            Some(Placed::Home(container, via)) => {
                self.home_placement(container, via).unwrap_or_else(|| self.heap_placement())
            }
            Some(Placed::Arena { owner, field }) => {
                self.arena_placement(owner, field).unwrap_or_else(|| self.heap_placement())
            }
            _ => self.heap_placement(),
        }
    }

    /// The allocator a container keeps, reached through its fields (D-0097): where a call
    /// placed in the container's home builds. A container that keeps none itself is read
    /// through its parts, the first that is neither the heap nor null, else the first: a part
    /// may be on the heap, which lives longer, while the container is in a region, as after
    /// `take` (T-0564), and any part's allocator lives as long as the container.
    ///
    /// With `via`, the container is what that field of the view struct `container` refers to (T-1435).
    pub(super) fn home_placement(&mut self, container: ExprId, via: Option<usize>) -> Option<Expr> {
        let mut ty = self.ty(container).clone();
        let mut field = None;
        if let Some(index) = via {
            let Ty::Named { sym, args } = ty.peeled_refs().clone() else { return None };
            let s = self.g.table.struct_sig(sym)?;
            field = Some((names::field(&s.fields.get(index)?.name), matches!(ty, Ty::Ref { .. })));
            ty = self.g.table.field_types(sym, &args, &s.fields).get(index)?.clone();
        }
        let paths = dz_flow::placement::home_paths(self.g.table, &ty, HOME_PARTS);
        let through = matches!(ty, Ty::Ref { .. } | Ty::Ptr { .. });
        let reach = |base: Expr, path: &[String], arrow: bool| {
            path.iter().enumerate().fold(base, |v, (i, f)| {
                let f = names::field(f);
                if i == 0 && arrow {
                    v.arrow(f)
                } else {
                    v.field(f)
                }
            })
        };
        let first = paths.first()?.clone();
        let v = match (self.expr(container), field) {
            (v, Some((f, true))) => v.arrow(f),
            (v, Some((f, false))) => v.field(f),
            (v, None) => v,
        };
        if paths.len() == 1 {
            return Some(reach(v, &first, through));
        }
        // The container once, by its address, since it may be a call's result.
        let base = if through {
            let c = self.g.c_ty(&ty);
            let name = self.fresh("p");
            self.push(Stmt::Decl { ty: c, name: name.clone(), init: Some(v) });
            Expr::raw(name)
        } else {
            self.pointer_temp(&ty, v)
        };
        let heap = self.heap_placement();
        let alloc = self.g.allocator_ptr();
        let heap = self.temp_of(&alloc, heap);
        // From the last part back: `a kept ? a : (b kept ? b : … : first)`.
        let mut chosen = reach(base.clone(), &first, true);
        for path in paths.iter().rev() {
            let part = reach(base.clone(), path, true);
            let data = part.clone().field("data");
            let set = Expr::Binary("!=", Box::new(data.clone()), Box::new(Expr::raw("NULL")));
            let off_heap = Expr::Binary("!=", Box::new(data), Box::new(heap.clone().field("data")));
            let kept = Expr::Binary("&&", Box::new(set), Box::new(off_heap));
            chosen = Expr::Cond(Box::new(kept), Box::new(part), Box::new(chosen));
        }
        Some(chosen)
    }

    /// The arena `owner` keeps for its field `field` (T-0120), made the first time from
    /// the allocator the field's container keeps, as a `^mut Allocator`.
    fn arena_placement(&mut self, owner: ExprId, field: usize) -> Option<Expr> {
        let oty = self.ty(owner).clone();
        let Ty::Named { sym, args } = oty.peeled_refs().clone() else { return None };
        let (_, f) = self.g.arena_fields(sym).into_iter().find(|(i, _)| *i == field)?;
        let s = self.g.table.struct_sig(sym)?;
        let fty = self.g.table.field_types(sym, &args, &s.fields).get(field)?.clone();
        let path = dz_flow::placement::home_path(self.g.table, &fty)?;
        let from = self.g.owner_arena_ptr()?;
        self.g.arena_fns()?;
        let o = self.expr(owner);
        let by_ptr = matches!(oty, Ty::Ref { .. } | Ty::Ptr { .. });
        let at = |o: Expr, name: String| if by_ptr { o.arrow(name) } else { o.field(name) };
        let slot = at(o.clone(), crate::arena_slot(&f)).addr();
        let mut parent = at(o, f);
        for p in path {
            parent = parent.field(names::field(&p));
        }
        let arena = Expr::call("dz_arena_get", vec![slot, parent]);
        let alloc = self.g.allocator_ptr();
        Some(self.coerce(arena, &from, &alloc))
    }

    /// After `self.f.clear()`, where `self` keeps an arena for `f` (T-0120): the reset of
    /// that arena, since nothing in it is alive any more.
    pub(super) fn arena_cleared(&mut self, recv: ExprId) -> Option<Expr> {
        let field = self.g.placements?.arenas().field_of_self(self.body, recv)?;
        let index = field.index;
        let ExprKind::Field { base, .. } = self.body.expr(recv).kind else { return None };
        let bty = self.ty(base).clone();
        let Ty::Named { sym, .. } = bty.peeled_refs() else { return None };
        let (_, f) = self.g.arena_fields(*sym).into_iter().find(|(i, _)| *i == index)?;
        self.g.arena_fns()?;
        let b = self.expr(base);
        let slot = if matches!(bty, Ty::Ref { .. } | Ty::Ptr { .. }) {
            b.arrow(crate::arena_slot(&f))
        } else {
            b.field(crate::arena_slot(&f))
        };
        Some(Expr::call("dz_arena_reset", vec![slot]))
    }
}
