//! What a file holds, by position: each query asks what is at one place, and colouring a file
//! or finding references asks it of every name there. Reading the whole file for each made
//! that take 4.7 s on 7,600 lines (T-0860).

use std::collections::HashMap;
use std::rc::Rc;

use dz_check::TypeTable;
use dz_hir::{ArgLabel, Arm, Body, BodyOwner, ExprId, ExprKind, Hir, LocalId, StmtKind};
use dz_resolve::{Resolution, SymbolId};
use dz_span::{FileId, Span};

use super::{Decl, DeclKind};

/// Spans, each with what is there, found by a position inside them.
pub(super) struct Around<T> {
    /// By where each starts, with its place in the order they were given in.
    items: Vec<(Span, u32, T)>,
    /// The furthest end of the items of the range whose middle this is: with it, `items` is a
    /// balanced tree.
    reach: Vec<u32>,
}

impl<T: Copy> Around<T> {
    fn new(items: impl Iterator<Item = (Span, T)>) -> Around<T> {
        let mut items: Vec<_> =
            items.enumerate().map(|(i, (span, t))| (span, i as u32, t)).collect();
        items.sort_by_key(|(s, i, _)| (s.start, *i));
        let mut reach = vec![0; items.len()];
        fn fill<T>(items: &[(Span, u32, T)], reach: &mut [u32]) -> u32 {
            if items.is_empty() {
                return 0;
            }
            let mid = items.len() / 2;
            let (left, right) = reach.split_at_mut(mid);
            let far = fill(&items[..mid], left).max(fill(&items[mid + 1..], &mut right[1..]));
            right[0] = far.max(items[mid].0.end);
            right[0]
        }
        fill(&items, &mut reach);
        Around { items, reach }
    }

    pub(super) fn items(&self) -> impl Iterator<Item = T> + '_ {
        self.items.iter().map(|(_, _, t)| *t)
    }

    /// Every item whose span holds `offset`, its end included, in the order they were given.
    pub(super) fn at(&self, offset: u32) -> Vec<(Span, T)> {
        let mut found = Vec::new();
        let mut left = vec![(0, self.items.len())];
        while let Some((lo, hi)) = left.pop() {
            if lo == hi {
                continue;
            }
            let mid = lo + (hi - lo) / 2;
            if self.reach[mid] < offset {
                continue;
            }
            left.push((lo, mid));
            let (span, order, t) = self.items[mid];
            if span.start <= offset {
                left.push((mid + 1, hi));
                if offset <= span.end {
                    found.push((order, span, t));
                }
            }
        }
        found.sort_by_key(|(order, ..)| *order);
        found.into_iter().map(|(_, span, t)| (span, t)).collect()
    }
}

/// A file's outline, by position.
pub(super) struct DeclIndex {
    pub(super) tree: Rc<Vec<Decl>>,
    /// Every declaration in source order, an outer one first, as the way down to it.
    paths: Vec<Vec<u32>>,
    named: HashMap<Span, Vec<u32>>,
    around: Around<u32>,
}

impl DeclIndex {
    pub(super) fn new(tree: Rc<Vec<Decl>>) -> DeclIndex {
        fn walk(
            decls: &[Decl],
            path: &mut Vec<u32>,
            out: &mut Vec<(Vec<u32>, Span)>,
            named: &mut HashMap<Span, Vec<u32>>,
        ) {
            for (i, d) in decls.iter().enumerate() {
                path.push(i as u32);
                named.entry(d.name_span).or_default().push(out.len() as u32);
                out.push((path.clone(), d.span));
                walk(&d.children, path, out, named);
                path.pop();
            }
        }
        let (mut all, mut named) = (Vec::new(), HashMap::new());
        walk(&tree, &mut Vec::new(), &mut all, &mut named);
        let around = Around::new(all.iter().enumerate().map(|(i, (_, span))| (*span, i as u32)));
        DeclIndex { tree, paths: all.into_iter().map(|(p, _)| p).collect(), named, around }
    }

    fn get(&self, path: &[u32]) -> Option<&Decl> {
        let (first, rest) = path.split_first()?;
        let mut d = self.tree.get(*first as usize)?;
        for i in rest {
            d = d.children.get(*i as usize)?;
        }
        Some(d)
    }

    /// The first declaration `wanted` takes of those named at `span`, with the one it is in.
    pub(super) fn named(
        &self,
        span: Span,
        wanted: impl Fn(&Decl) -> bool,
    ) -> Option<(&Decl, Option<&Decl>)> {
        self.named.get(&span)?.iter().find_map(|i| {
            let path = &self.paths[*i as usize];
            let d = self.get(path).filter(|d| wanted(d))?;
            Some((d, self.get(&path[..path.len() - 1])))
        })
    }

    /// The declarations around `span`, in source order.
    pub(super) fn around(&self, span: Span) -> impl Iterator<Item = &Decl> {
        let at = self.around.at(span.start).into_iter();
        at.filter(move |(s, _)| span.end <= s.end)
            .filter_map(|(_, i)| self.get(&self.paths[i as usize]))
    }
}

/// Whether a declaration is one its name stands for. An `impl` has no name of its own, its
/// `name_span` being the trait it implements.
pub(super) fn has_a_name(d: &Decl) -> bool {
    d.kind != DeclKind::Impl
}

/// The bodies of a file, by position.
pub(super) struct BodyIndex<'a> {
    pub(super) exprs: Around<(&'a Body, ExprId)>,
    /// Each local, where it is bound.
    pub(super) locals: Around<(&'a Body, LocalId)>,
    pub(super) labels: HashMap<Span, (&'a Body, &'a ArgLabel)>,
    /// What comes before each `case`'s block, with the subject of its `switch`.
    pub(super) cases: Around<(&'a Body, ExprId, &'a Arm)>,
    /// What comes before each function's block: its signature and its clauses.
    pub(super) heads: Around<&'a Body>,
    /// The structs with a `ties` clause.
    pub(super) tied: Vec<SymbolId>,
    /// Each `#for`, by its block, with the condition that says what it goes over (spec §13.6).
    pub(super) field_loops: Around<(&'a Body, ExprId)>,
}

impl<'a> BodyIndex<'a> {
    pub(super) fn new(
        file: FileId,
        hir: Option<&'a Hir>,
        table: Option<&TypeTable>,
        res: &Resolution,
    ) -> BodyIndex<'a> {
        let bodies: Vec<&'a Body> = hir
            .into_iter()
            .flat_map(|h| h.bodies_and_closures())
            .map(|(_, b)| b)
            .filter(|b| b.file == file)
            .collect();
        let all = || bodies.iter().copied();
        let numbered = |b: &'a Body| b.exprs.iter().enumerate().map(|(i, e)| (ExprId(i as u32), e));
        let exprs = all().flat_map(|b| {
            numbered(b)
                .filter(|(_, e)| !e.span.is_empty() && !matches!(e.kind, ExprKind::Error))
                .map(move |(i, e)| (e.span, (b, i)))
        });
        let locals = all().flat_map(|b| {
            b.locals.iter().enumerate().map(move |(i, l)| (l.span, (b, LocalId(i as u32))))
        });
        let mut labels = HashMap::new();
        for b in all() {
            for l in &b.labels {
                labels.entry(l.span).or_insert((b, l));
            }
        }
        let cases = all().flat_map(|b| {
            numbered(b).flat_map(move |(_, e)| {
                let (subject, arms) = match &e.kind {
                    ExprKind::Switch { subject, arms, .. } => (*subject, arms.as_slice()),
                    _ => (ExprId(0), &[][..]),
                };
                arms.iter().map(move |a| {
                    let head = Span { start: a.span.start, end: b.block(a.body).span.start };
                    (head, (b, subject, a))
                })
            })
        });
        let heads = all().filter(|b| !matches!(b.owner, BodyOwner::Closure { .. })).map(|b| {
            let block = b.block(b.root).span.start;
            // A function with no block of its own has no place where its clauses end.
            let end = if b.span.start < block { block } else { b.span.end };
            (Span { start: b.span.start, end }, b)
        });
        let tied = res.symbols.iter().enumerate().filter(|(_, s)| s.file == file);
        let tied = tied.map(|(i, _)| SymbolId(i as u32)).filter(|s| {
            let sig = table.and_then(|t| t.struct_sig(*s));
            sig.is_some_and(|s| s.ties.iter().chain(&s.keyed_tie).next().is_some())
        });
        let field_loops = all().flat_map(|b| {
            b.stmts.iter().filter_map(move |s| {
                let StmtKind::While { cond, body, .. } = &s.kind else { return None };
                let ExprKind::Fields { .. } = b.expr(*cond).kind else { return None };
                Some((b.block(*body).span, (b, *cond)))
            })
        });
        BodyIndex {
            field_loops: Around::new(field_loops),
            exprs: Around::new(exprs),
            locals: Around::new(locals),
            labels,
            cases: Around::new(cases),
            heads: Around::new(heads),
            tied: tied.collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_span_around_a_position_is_found_in_order() {
        let mut seed = 7u32;
        let mut next = |n: u32| {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            (seed >> 16) % n
        };
        for size in [0, 1, 2, 7, 100] {
            let spans: Vec<Span> = (0..size)
                .map(|_| {
                    let start = next(60);
                    Span { start, end: start + next(20) }
                })
                .collect();
            let index = Around::new(spans.iter().copied().zip(0u32..));
            for at in 0..90 {
                let slow: Vec<(Span, u32)> = spans
                    .iter()
                    .copied()
                    .zip(0u32..)
                    .filter(|(s, _)| s.start <= at && at <= s.end)
                    .collect();
                assert_eq!(index.at(at), slow, "{size} spans, at {at}");
            }
        }
    }
}
