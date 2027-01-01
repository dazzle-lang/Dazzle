//! `parallel for`: a loop whose passes run at the same time (spec §22.3).
//!
//! Each pass is given an element no other pass is given, which the iterator promises
//! (`ParallelIterate`). Everything else a pass uses from outside the loop is shared by every
//! pass at once, so it may only be read, and only if it is `Share`; nothing may leave the loop
//! from inside a pass. The checker holds the body to that here: what is written is seen where
//! the checker already asks whether a place may be written, what is read and what is lent on
//! as `&mut` by a walk over the nodes the body built, and the jumps where they resolve.

use std::collections::HashSet;

use dz_ast::{Expr, ExprKind};
use dz_diag::{codes, Diagnostic};
use dz_hir::{self as hir, ExprId, LocalId};
use dz_span::Span;

use super::for_loop::ForItem;
use super::{Body, Slot};
use crate::threads::Crossing;
use crate::ty::Ty;
use crate::TraitRef;

/// One step of a place below its local, for the loop's check that no pass reads the
/// container the passes write (see `Body::field_path`).
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum PathStep {
    /// A field, by its index in the declaration.
    Field(usize),
    /// An element of an array, a slice or a container indexed through `Index`: by a constant
    /// index when the program wrote one, `None` for any other, which may be any element.
    Element(Option<i128>),
}

impl PathStep {
    /// Whether two steps at one depth may reach the same memory.
    fn meets(self, other: PathStep) -> bool {
        match (self, other) {
            (PathStep::Field(a), PathStep::Field(b)) => a == b,
            (PathStep::Element(Some(a)), PathStep::Element(Some(b))) => a == b,
            (PathStep::Element(_), PathStep::Element(_)) => true,
            // A field and an element of one value do not both exist.
            _ => false,
        }
    }
}

/// One `parallel for` being checked: the first local and node its body made, so that
/// anything before them is the loop's outside.
#[derive(Clone, Copy, Debug)]
pub(super) struct ParallelLoop {
    pub(super) first_local: usize,
    pub(super) first_expr: usize,
    /// How many closures the loop is inside: in a closure made in a pass, locals are
    /// numbered again from the closure's own first, and every one is the pass's.
    pub(super) closures: usize,
}

impl Body<'_, '_> {
    /// Whether the loop's subject, as `for` iterates it, can be split between threads: a
    /// range, an array, a slice, or an iterator that implements `ParallelIterate`.
    pub(super) fn parallel_subject(&mut self, span: Span, subject: ExprId) {
        let ty = self.hir.ty(subject).clone();
        let ty = self.subst(&ty);
        if ty.is_wildcard() || matches!(self.hir.kind(subject), hir::ExprKind::Range { .. }) {
            return;
        }
        let splits = match ty.peeled_refs() {
            Ty::Range(_) | Ty::Array { .. } | Ty::Slice { .. } | Ty::ConstSlice(_) => true,
            t => self.cx.prelude_trait("ParallelIterate").is_some_and(|trait_sym| {
                let r = TraitRef { trait_sym, args: Vec::new(), span: Span::DUMMY };
                self.cx.table.implements(t, &r)
            }),
        };
        if !splits {
            let name = self.cx.name_of(&ty);
            self.cx.error_help(
                codes::PARALLEL_LOOP_SUBJECT,
                span,
                format!("`parallel for` cannot split `{name}` between threads"),
                format!("`{name}` is not `ParallelIterate`"),
                "a `parallel for` loops over a range, an array, a slice, or a container whose \
                 iterator implements `ParallelIterate`, as a `List`'s does (spec §22.3)",
            );
        }
    }

    /// Hold each binding to what may cross to the thread its pass runs on: an element lent
    /// as `&mut` or copied is `Send`, one lent as `&` is `Share` (spec §22.2). An element may
    /// hold handles whose values others share: a pass that writes through one is refused
    /// where it does, by `dz_flow` (DZ0430; spec §22.4, D-0165).
    pub(super) fn parallel_elements(&mut self, bindings: &[Option<LocalId>], span: Span) {
        for l in bindings.iter().flatten() {
            let ty = self.hir.local_ty(*l).clone();
            let (which, inner) = match &ty {
                Ty::Ref { mutable: false, inner } => (Crossing::Share, (**inner).clone()),
                Ty::Ref { mutable: true, inner } => (Crossing::Send, (**inner).clone()),
                t => (Crossing::Send, t.clone()),
            };
            self.pass_crossing(span, &inner, which, "each pass is given", "");
        }
    }

    /// A thread's own `all` is given to the one that merges it, so its type is `Send` (spec §22.2).
    pub(super) fn parallel_given(&mut self, own: LocalId, span: Span) {
        let ty = self.hir.local_ty(own).clone();
        if ty.is_wildcard() {
            return;
        }
        let Some(blocker) = self.cx.table.parallel_crossing_blocker(&ty, Crossing::Send) else {
            return;
        };
        let (name, held) = (self.cx.name_of(&ty), self.cx.describe_blocker(&blocker));
        self.cx.error_help(
            codes::PARALLEL_NOT_SEND,
            span,
            format!("`{name}` may not cross from the threads of `parallel for`"),
            format!("`{name}` is not `Send`"),
            format!(
                "each thread makes one of its own, and one thread merges them all, so its type is \
                 `Send`; `{name}` is not, since {held} (spec §22.2, §22.3)"
            ),
        );
    }

    /// Two elements of a container may be one `&mut`, or hold it: it copies as any reference
    /// does. So being two elements does not make them two places, and two passes given them may
    /// write one at once (spec §22.3, T-0801). What an iterator hands out itself, a query's
    /// `&mut Position`, its `part` promises is no other pass's; what is behind that is not.
    /// Says whether it reported one.
    pub(super) fn parallel_held(&mut self, item: &ForItem, span: Span) -> bool {
        let held: Vec<Ty> = match item {
            ForItem::Place { ty, .. } => vec![ty.clone()],
            ForItem::Value(Ty::Tuple(parts)) => parts
                .iter()
                .filter_map(|p| match p {
                    Ty::Ref { inner, .. } => Some((**inner).clone()),
                    _ => None,
                })
                .collect(),
            ForItem::Value(_) => return false,
        };
        for t in held {
            let table = &self.cx.table;
            // A view that is `Share` only reads what it views.
            if t.is_wildcard()
                || !table.stored_as_view(&t)
                || table.parallel_crossing_blocker(&t, Crossing::Share).is_none()
            {
                continue;
            }
            let name = self.cx.name_of(&t);
            self.cx.error_help(
                codes::PARALLEL_LOOP_WRITES,
                span,
                format!("two passes of `parallel for` may be given one place, through a `{name}`"),
                format!("each element is or holds a view that writes, a `{name}`"),
                "a container may hold one `&mut` twice, so its elements are not known to be \
                 apart; loop over the values themselves, or over their positions in the \
                 container that owns them (spec §22.3)",
            );
            return true;
        }
        false
    }

    /// `e` is about to be written: an error if it is a place outside the `parallel for`
    /// being checked, which every pass shares (spec §22.3).
    pub(super) fn parallel_write(&mut self, e: &Expr) {
        let Some(pl) = self.parallel_loops.last().copied() else { return };
        let Some(name) = self.outer_root(e, pl) else { return };
        self.outer_written(e.span, &name, "written");
    }

    /// A closure made in a pass of the `parallel for` being checked writes its capture of
    /// `name`, the local `local` or, with none, a field of `self`: an error if that is from
    /// outside the loop, which every pass's closure would write at once (spec §22.7, T-0470).
    pub(super) fn parallel_capture_written(
        &mut self,
        span: Span,
        local: Option<LocalId>,
        name: &str,
    ) {
        let Some(pl) = self.parallel_loops.last().copied() else { return };
        if local.is_some() && !self.outside(pl, local) {
            return;
        }
        self.outer_written(span, name, "written through a closure");
    }

    /// Whether `local` of the body being checked is from outside the loop `pl`: it is in the
    /// loop's own body, not a closure's made in a pass, and made before the loop.
    fn outside(&self, pl: ParallelLoop, local: Option<LocalId>) -> bool {
        self.closure_frames.len() == pl.closures
            && local.is_some_and(|l| l.index() < pl.first_local)
    }

    /// A pass uses `name`, a closure from outside the loop that writes what it captures, or,
    /// `unknown`, may, or, `holds`, a value holding one: every pass's call of it would write
    /// the same places at once.
    fn outer_closure(&mut self, span: Span, name: &str, unknown: bool, holds: bool) {
        let writes = if unknown { "may write" } else { "writes" };
        let what = if holds { "which holds a closure that" } else { "a closure that" };
        let d = Diagnostic::error(
            codes::PARALLEL_LOOP_WRITES,
            format!("a pass of `parallel for` uses `{name}`, {what} {writes} what it captures"),
        )
        .at(self.cx.file, span, "used by every pass at once")
        .with_help(
            "a closure captures by reference, so every pass calling it would write the same \
             places at the same time; make the closure inside the loop, from what the pass may \
             write, or call it before or after the loop (spec §22.7)",
        );
        self.cx.diags.push(d);
    }

    fn outer_written(&mut self, span: Span, name: &str, how: &str) {
        let already = self.cx.diags.iter().any(|d| {
            d.code == Some(codes::PARALLEL_LOOP_WRITES) && d.labels.iter().any(|l| l.span == span)
        });
        if already {
            return;
        }
        let d = Diagnostic::error(
            codes::PARALLEL_LOOP_WRITES,
            format!("a pass of `parallel for` writes `{name}`, which every pass shares"),
        )
        .at(self.cx.file, span, format!("{how} by every pass at once"))
        .with_help(
            "the passes run at the same time, so each writes only the element it is given; \
             change what the loop needs before or after it, or keep it in the element; to add \
             something up over the passes, or to make a list of it, loop `into` a variable, which \
             each thread then has one of (spec §22.3)",
        );
        self.cx.diags.push(d);
    }

    /// The name of the local `e` is a place in, when that local is from outside the loop
    /// `pl`: `w` for `w.positions[i].x`. A field of `self` named unqualified is `self`'s.
    fn outer_root(&self, e: &Expr, pl: ParallelLoop) -> Option<String> {
        match &e.kind {
            ExprKind::Path(p) if p.segments.len() == 1 => {
                let name = &p.segments[0].name.name;
                match self.local(name)?.slot {
                    Slot::Local(id) if self.outside(pl, Some(id)) => Some(name.clone()),
                    Slot::SelfField { .. } => Some(name.clone()),
                    _ => None,
                }
            }
            ExprKind::Field { base, .. } | ExprKind::Index { base, .. } => {
                self.outer_root(base, pl)
            }
            ExprKind::Deref(inner) => self.outer_root(inner, pl),
            _ => None,
        }
    }

    /// After the body: what it reads from outside the loop is `Share`, nothing it reaches
    /// from outside is lent on as `&mut`, by being passed or bound, and, where the passes
    /// write their elements, nothing reaches the container they are in, `written`, but through
    /// the element each pass is given (spec §22.3).
    pub(super) fn parallel_body(
        &mut self,
        pl: ParallelLoop,
        written: Option<(LocalId, Vec<PathStep>)>,
    ) {
        let end = self.hir.expr_count();
        let ids = || (pl.first_expr..end).map(|i| ExprId(i as u32));
        if let Some(container) = written {
            self.reads_written(pl, &container);
        }
        // The nodes only read through: a field's base, an index's, a method's receiver (whose
        // `&mut self` the checker saw as a write already), what `&` refers to.
        let mut read_through = HashSet::new();
        for e in ids() {
            match self.hir.kind(e) {
                hir::ExprKind::Field { base, .. }
                | hir::ExprKind::TupleIndex { base, .. }
                | hir::ExprKind::Index { base, .. }
                | hir::ExprKind::Len(base)
                | hir::ExprKind::Deref(base)
                | hir::ExprKind::Ref { place: base, .. } => {
                    read_through.insert(*base);
                }
                hir::ExprKind::Call {
                    callee: hir::Callee::Method { recv, .. } | hir::Callee::BaseMethod { recv, .. },
                    ..
                } => {
                    read_through.insert(*recv);
                }
                _ => {}
            }
        }
        let mut read = HashSet::new();
        for e in ids() {
            let Some(root) = self.hir_root(e) else { continue };
            if root.index() >= pl.first_local {
                continue;
            }
            let name = self.hir.local_name(root).to_owned();
            if matches!(self.hir.kind(e), hir::ExprKind::Local(_)) && read.insert(root) {
                let ty = self.hir.local_ty(root).clone();
                let inner = match &ty {
                    Ty::Ref { inner, .. } => (**inner).clone(),
                    Ty::Slice { elem, .. } => (**elem).clone(),
                    t => t.clone(),
                };
                let span = self.hir.span(e);
                self.pass_crossing(span, &inner, Crossing::Share, "every pass reads", &name);
                if self.cx.table.holds_view_fn(&inner) {
                    // Known only for a closure bound to the local itself.
                    let known = self.closure_locals.get(&(self.at, root)).copied();
                    if known != Some(false) {
                        let holds = !matches!(inner, Ty::Fn { .. });
                        self.outer_closure(span, &name, known.is_none(), holds);
                    }
                }
            }
            let lends = matches!(
                self.hir.ty(e),
                Ty::Ref { mutable: true, .. } | Ty::Slice { mutable: true, .. }
            );
            if lends
                && !read_through.contains(&e)
                && !matches!(self.hir.kind(e), hir::ExprKind::Ref { .. })
            {
                let span = self.hir.span(e);
                self.outer_written(span, &name, "lent as `&mut`");
            }
        }
    }

    /// Each place the body reaches from outside the loop that overlaps `container`, the one
    /// whose elements the passes write: another pass may be writing what it reads. A place is
    /// a local and the fields and elements under it, so `self.scale` is apart from
    /// `self.speeds`, and `ls[1]` from `ls[0]`, but `ls[j]` is not from `ls[i]`; an array's
    /// length is never written and may be read.
    fn reads_written(&mut self, pl: ParallelLoop, container: &(LocalId, Vec<PathStep>)) {
        let end = self.hir.expr_count();
        // The nodes read only as part of a larger place, which is compared instead.
        let mut inside = HashSet::new();
        for i in pl.first_expr..end {
            let e = ExprId(i as u32);
            match self.hir.kind(e) {
                hir::ExprKind::Field { base, .. }
                | hir::ExprKind::TupleIndex { base, .. }
                | hir::ExprKind::Len(base)
                | hir::ExprKind::Index { base, .. } => {
                    inside.insert(*base);
                }
                _ => {}
            }
            if let Some(recv) = self.indexed_receiver(e) {
                inside.insert(recv);
            }
        }
        for i in pl.first_expr..end {
            let e = ExprId(i as u32);
            let place = matches!(
                self.hir.kind(e),
                hir::ExprKind::Local(_)
                    | hir::ExprKind::Field { .. }
                    | hir::ExprKind::TupleIndex { .. }
                    | hir::ExprKind::Index { .. }
            ) || self.indexed_receiver(e).is_some();
            if inside.contains(&e) || !place {
                continue;
            }
            let Some((root, path)) = self.field_path(e) else { continue };
            let overlaps =
                root == container.0 && path.iter().zip(&container.1).all(|(a, b)| a.meets(*b));
            if root.index() >= pl.first_local || !overlaps {
                continue;
            }
            let name = self.hir.local_name(root).to_owned();
            let span = self.hir.span(e);
            self.cx.error_help(
                codes::PARALLEL_LOOP_READS_WRITTEN,
                span,
                format!(
                    "a pass of `parallel for` reaches `{name}`, whose elements the passes write"
                ),
                "another pass may be writing what this reads",
                "each pass reaches the container it loops over only through the element it is \
                 given; read what the loop needs from it before the loop (spec §22.3)",
            );
        }
    }

    /// A place as a local and the fields and elements under it: `w.positions` as `w` and the
    /// field's index, `ls[0]` as `ls` and element 0, whether `ls` is an array or a `List`
    /// indexed through `Index` (T-0273). A slice stands for the whole it is in.
    pub(super) fn field_path(&self, e: ExprId) -> Option<(LocalId, Vec<PathStep>)> {
        // A slice of a `List`, `ls[i][0..n]`, is `cut` or `cut_mut` of it: the whole it is
        // in, as an array's slice is (T-0277).
        if let Some(recv) = self.sliced_receiver(e) {
            return self.field_path(recv);
        }
        if let Some(recv) = self.indexed_receiver(e) {
            let hir::ExprKind::Call { args, .. } = self.hir.kind(e) else { return None };
            let at = args.first().and_then(|a| self.constant_index(*a));
            let (root, mut path) = self.field_path(recv)?;
            path.push(PathStep::Element(at));
            return Some((root, path));
        }
        match self.hir.kind(e) {
            hir::ExprKind::Local(l) => Some((*l, Vec::new())),
            // A tuple's part is a field by position: `t.0` is apart from `t.1` and within
            // `t`, as `p.left` is (T-0276).
            hir::ExprKind::Field { base, index } | hir::ExprKind::TupleIndex { base, index } => {
                let index = *index;
                let (root, mut path) = self.field_path(*base)?;
                path.push(PathStep::Field(index));
                Some((root, path))
            }
            hir::ExprKind::Index { base, index } => {
                let at = self.constant_index(*index);
                let (root, mut path) = self.field_path(*base)?;
                path.push(PathStep::Element(at));
                Some((root, path))
            }
            hir::ExprKind::Ref { place: base, .. }
            | hir::ExprKind::Deref(base)
            | hir::ExprKind::SliceRange { base, .. } => self.field_path(*base),
            _ => None,
        }
    }

    /// The container `e` indexes, when `e` is a call of `std`'s `Index` or `IndexMut`, which
    /// `ls[0]` on a `List` is (spec §11.2).
    fn indexed_receiver(&self, e: ExprId) -> Option<ExprId> {
        let hir::ExprKind::Call { callee: hir::Callee::Method { recv, owner, .. }, .. } =
            self.hir.kind(e)
        else {
            return None;
        };
        let index = |name| self.cx.table.prelude_trait_named(name) == Some(*owner);
        (index("Index") || index("IndexMut")).then_some(*recv)
    }

    /// The container `e` slices, when it is a call of `std`'s `Slice` or `SliceMut`, which
    /// `xs[a..b]` on a `List` is (spec §5.3).
    fn sliced_receiver(&self, e: ExprId) -> Option<ExprId> {
        let hir::ExprKind::Call { callee: hir::Callee::Method { recv, owner, .. }, .. } =
            self.hir.kind(e)
        else {
            return None;
        };
        let slice = |name| self.cx.table.prelude_trait_named(name) == Some(*owner);
        (slice("Slice") || slice("SliceMut")).then_some(*recv)
    }

    /// The index `e` is, when it is an integer the program wrote.
    fn constant_index(&self, e: ExprId) -> Option<i128> {
        match self.hir.kind(e) {
            hir::ExprKind::Int(n) => Some(*n),
            _ => None,
        }
    }

    /// The local a node is a place in, through fields, indexing and dereferences.
    fn hir_root(&self, e: ExprId) -> Option<LocalId> {
        match self.hir.kind(e) {
            hir::ExprKind::Local(l) => Some(*l),
            hir::ExprKind::Field { base, .. }
            | hir::ExprKind::TupleIndex { base, .. }
            | hir::ExprKind::Index { base, .. }
            | hir::ExprKind::SliceRange { base, .. }
            | hir::ExprKind::Deref(base) => self.hir_root(*base),
            _ => None,
        }
    }

    /// Report `ty`, which every pass reads (`Share`) or each is given (`Send`), unless it may
    /// cross so. `what` names the local read, if it is one.
    fn pass_crossing(&mut self, span: Span, ty: &Ty, which: Crossing, how: &str, what: &str) {
        if ty.is_wildcard() {
            return;
        }
        let Some(blocker) = self.cx.table.parallel_crossing_blocker(ty, which) else { return };
        let name = self.cx.name_of(ty);
        let trait_name = match which {
            Crossing::Share => "Share",
            Crossing::Send => "Send",
        };
        let held = self.cx.describe_blocker(&blocker);
        let own_it = self.cx.own_it_help(&blocker, which).unwrap_or_default();
        let help = if which == Crossing::Share {
            format!(
                "the passes run at the same time on several threads, and each reads what the \
                 loop uses from outside it, so its type is `Share`; `{name}` is not, since \
                 {held} (spec §22.2, §22.3)"
            )
        } else {
            format!(
                "each pass runs on a thread of its own and is given its element, so the \
                 element's type is `Send`; `{name}` is not, since {held} (spec §22.2, \
                 §22.3){own_it}"
            )
        };
        let message = if what.is_empty() {
            format!("`{name}` may not cross to the threads of `parallel for`")
        } else {
            format!("`{what}`, which {how}, may not cross to the threads of `parallel for`")
        };
        let d = Diagnostic::error(codes::PARALLEL_NOT_SEND, message)
            .at(self.cx.file, span, format!("`{name}` is not `{trait_name}`"))
            .with_help(help);
        self.cx.diags.push(d);
    }

    /// A `return`, or a `break` or `continue` that leaves the pass it is in: no pass can stop
    /// the others (spec §22.3). `target` is the index of the loop a jump reaches, `None` for a
    /// `return`.
    pub(super) fn leaves_pass(&mut self, span: Span, word: &str, target: Option<usize>) -> bool {
        let first_left = match target {
            None => 0,
            Some(d) if word == "continue" => d + 1,
            Some(d) => d,
        };
        if !self.loops.iter().skip(first_left).any(|f| f.parallel) {
            return false;
        }
        self.cx.error_help(
            codes::PARALLEL_LOOP_LEAVES,
            span,
            format!("`{word}` would leave a pass of `parallel for`"),
            "the other passes are running at the same time",
            "no pass can stop the others, so a pass ends only by reaching the end of the body \
             or by `continue`; work out what should stop the loop before it, or loop with `for` \
             (spec §22.3)",
        );
        true
    }
}
