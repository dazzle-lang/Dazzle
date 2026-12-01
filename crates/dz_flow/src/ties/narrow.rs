//! The `kills` clause a help offers in place of one that says more than its body kills
//! (spec §6.7, D-0142).
//!
//! A clause is the most a function may kill, and `dz fix` writes `kills self` once a clause
//! would list four paths. So a caller can meet a reference that dies at a call whose body
//! leaves its memory alone. The cure is the narrower clause, and this finds it: what the
//! body kills, taking each function it calls to kill what *its* body does, all the way
//! down, since under a collapsed clause there are usually more. It is then tried on the
//! calling body, so a help never sends anyone to write clauses that change nothing.
//!
//! This reads other functions' bodies, which no finding does: it is only what a help says
//! and an editor offers. Where a body cannot be read as the one a call runs (a trait's
//! method, a `virtual` one, a C function, `std`'s), its clause stands as written.

use std::collections::HashMap;

use dz_ast::TiePath;
use dz_check::TypeTable;
use dz_diag::Edit;
use dz_hir::ty::Ty;
use dz_hir::{Body, BodyOwner, Callee, ExprKind, Hir};
use dz_resolve::Resolution;
use dz_span::{SourceMap, Span};

use super::body::{analyse_body_killing, body_signature, Called};
use super::report::tie_path;
use super::{canonical_place, minimal, ties, Place};

/// What one function's body kills, as the clause that would say exactly that.
struct Kills {
    /// The function, as a call names it.
    name: String,
    paths: Vec<TiePath>,
    /// `paths` as they are written, `self.log@lines`.
    shown: Vec<String>,
    /// `kills a, b`; `None` where the body kills nothing a caller can see.
    clause: Option<String>,
    /// The clause as written, where it says more than `clause`.
    written: Option<String>,
    /// Where `written` is.
    written_at: Option<Span>,
    /// `written` replaced by `clause`.
    edit: Option<Edit>,
    /// The functions it calls whose bodies were read too.
    calls: Vec<Called>,
}

/// What a function's body kills, where its `kills` clause says more: for the editor to
/// show beside the clause, so a reader of `kills self` can see what does die (T-0320).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BodyKills {
    /// The end of the clause as written.
    pub at: u32,
    /// The paths the body kills, `self.log@lines`, taking each function it calls at what
    /// its body kills; none where it kills nothing a caller can see.
    pub paths: Vec<String>,
}

/// [`BodyKills`] for every function written in `file` whose clause ends in `range`.
///
/// A clause wider than its body is no mistake (spec §6.7, D-0135): this is what a hint
/// shows, never a finding. It reads the bodies each function reaches, so it is asked for
/// the lines an editor is showing and not worked out with every check.
pub fn body_kills(
    hir: &Hir,
    table: &TypeTable,
    res: &Resolution,
    map: &SourceMap,
    file: dz_span::FileId,
    range: Span,
) -> Vec<BodyKills> {
    let mut narrower = Narrower::new(hir, table, res, map);
    let mut out = Vec::new();
    for (_, body) in hir.bodies().filter(|(_, b)| b.file == file) {
        let Some(who) = named(body, res) else { continue };
        let written = body_signature(body, table, res).and_then(|s| s.sig.kills_span);
        if !written.is_some_and(|at| range.start <= at.end && at.end <= range.end) {
            continue;
        }
        narrower.learn(&who);
        let Some(kills) = narrower.known.get(&who).and_then(Option::as_ref) else { continue };
        if let Some(at) = kills.written_at {
            out.push(BodyKills { at: at.end, paths: kills.shown.clone() });
        }
    }
    out.sort_by_key(|k| k.at);
    out
}

/// The name a call reaches `body` by, for a function or a method.
fn named(body: &Body, res: &Resolution) -> Option<Called> {
    match &body.owner {
        BodyOwner::Fn(sym) => Some(Called { home: *sym, name: res.symbol(*sym).name.clone() }),
        BodyOwner::Method { owner, name } => Some(Called { home: *owner, name: name.clone() }),
        _ => None,
    }
}

/// Narrower clauses for one calling body, and what they would mend in it.
pub(super) struct NarrowerKills {
    pub(super) name: String,
    /// What the function says now, `kills self`.
    pub(super) written: String,
    /// What its body kills; `None` for nothing.
    pub(super) clause: Option<String>,
    /// How many functions it calls say more than they kill too, and are narrowed with it.
    pub(super) others: usize,
    pub(super) edits: Vec<Edit>,
    /// The uses in the calling body that are still after a kill with the clauses written:
    /// every other use it is offered for, it mends.
    pub(super) still: Vec<Span>,
}

pub(super) struct Narrower<'a> {
    table: &'a TypeTable,
    res: &'a Resolution,
    map: &'a SourceMap,
    bodies: HashMap<Called, &'a Body>,
    known: HashMap<Called, Option<Kills>>,
    walking: Vec<Called>,
    /// A body in reach kills what its own clause leaves out, an error of its own: nothing
    /// is offered until that is mended, since what it kills is not settled.
    unsettled: bool,
}

impl<'a> Narrower<'a> {
    pub(super) fn new(
        hir: &'a Hir,
        table: &'a TypeTable,
        res: &'a Resolution,
        map: &'a SourceMap,
    ) -> Narrower<'a> {
        let mut bodies = HashMap::new();
        for (_, body) in hir.bodies() {
            if let Some(who) = named(body, res) {
                bodies.insert(who, body);
            }
        }
        Narrower {
            table,
            res,
            map,
            bodies,
            known: HashMap::new(),
            walking: Vec::new(),
            unsettled: false,
        }
    }

    /// The function the call at `span` in `body` names, where its body is the one that runs.
    pub(super) fn called_at(&self, body: &Body, span: Span) -> Option<Called> {
        body.exprs.iter().find_map(|e| match &e.kind {
            ExprKind::Call { callee, .. } if e.span == span => self.called(callee),
            _ => None,
        })
    }

    fn called(&self, callee: &Callee) -> Option<Called> {
        let who = match callee {
            Callee::Fn { sym, .. } => {
                Called { home: *sym, name: self.res.symbol(*sym).name.clone() }
            }
            Callee::Method { owner, name, .. }
            | Callee::BaseMethod { owner, name, .. }
            | Callee::Assoc { owner, name, .. } => Called { home: *owner, name: name.clone() },
            // A trait's function, a constructor, a function value: the clause stands.
            _ => return None,
        };
        // A trait implementation's method is read by its type and name too, where a call
        // resolves to it: a type with both is left alone rather than told apart.
        let implemented = self.table.impls().iter().any(|imp| {
            matches!(imp.self_ty.peeled(), Ty::Named { sym, .. } if *sym == who.home)
                && imp.methods.contains_key(&who.name)
        });
        (!implemented && self.bodies.contains_key(&who)).then_some(who)
    }

    /// The clauses that would keep the use across the call to `who` in `body`, if `who`
    /// says more than its body kills.
    pub(super) fn offer(&mut self, body: &Body, who: &Called) -> Option<NarrowerKills> {
        self.learn(who);
        let root = self.known.get(who)?.as_ref()?;
        let written = root.written.clone()?;
        let (name, clause) = (root.name.clone(), root.clause.clone());
        // Everything `who` reaches whose body was read: each is taken at what it kills.
        let mut reach = vec![who.clone()];
        let mut i = 0;
        while i < reach.len() {
            let calls = self.known.get(&reach[i]).and_then(Option::as_ref).map(|k| &k.calls);
            for c in calls.into_iter().flatten() {
                if !reach.contains(c) {
                    reach.push(c.clone());
                }
            }
            i += 1;
        }
        if self.unsettled {
            return None;
        }
        let read = |c: &Called| self.known.get(c).and_then(Option::as_ref);
        let assumed: Vec<(Called, Vec<TiePath>)> =
            reach.iter().filter_map(|c| read(c).map(|k| (c.clone(), k.paths.clone()))).collect();
        let still = analyse_body_killing(body, self.table, self.res, &assumed)
            .invalid_uses
            .iter()
            .map(|u| u.span)
            .collect();
        let edits: Vec<Edit> =
            reach.iter().filter_map(|c| read(c).and_then(|k| k.edit.clone())).collect();
        Some(NarrowerKills { name, written, clause, others: edits.len() - 1, edits, still })
    }

    /// Fill in `known` for `who` and everything it calls.
    fn learn(&mut self, who: &Called) {
        // A function that calls itself, through others or not, is read at its clause.
        if self.known.contains_key(who) || self.walking.contains(who) {
            return;
        }
        self.walking.push(who.clone());
        let found = self.read(who);
        self.walking.pop();
        self.known.insert(who.clone(), found);
    }

    fn read(&mut self, who: &Called) -> Option<Kills> {
        let (table, res) = (self.table, self.res);
        let callee = *self.bodies.get(who)?;
        // `std`'s signatures are not the reader's to change.
        let file = self.map.try_get(callee.file)?;
        if file.path().starts_with("<std>") {
            return None;
        }
        let signature = body_signature(callee, table, res)?;
        let sig = &signature.sig;
        // One body for every call: not an `override`'s, which a call may not reach. A tie
        // keyed by a type is spelt with that type, which a path made here cannot carry.
        if sig.dispatch != dz_ast::Dispatch::Static || sig.kills_unknown || !sig.tie_keys.is_empty()
        {
            return None;
        }
        let mut calls: Vec<Called> = Vec::new();
        for e in &callee.exprs {
            if let ExprKind::Call { callee, .. } = &e.kind {
                if let Some(c) = self.called(callee).filter(|c| !calls.contains(c)) {
                    calls.push(c);
                }
            }
        }
        for c in &calls {
            self.learn(c);
        }
        let read = |c: &Called| self.known.get(c).and_then(Option::as_ref);
        calls.retain(|c| read(c).is_some());
        let assumed: Vec<(Called, Vec<TiePath>)> =
            calls.iter().filter_map(|c| read(c).map(|k| (c.clone(), k.paths.clone()))).collect();
        let found = analyse_body_killing(callee, table, res, &assumed);
        if !found.mismatches.is_empty() {
            self.unsettled = true;
            return None;
        }
        if !found.incomplete.is_empty() {
            return None;
        }
        let scope = signature.scope(table, res);
        let root = |p: &Place| super::local_ty(callee, table, p.local);
        let leaves = |ps: &[Place]| -> Vec<Place> {
            ps.iter().flat_map(|p| ties(&scope, p, &root(p))).collect()
        };
        let exact: Vec<Place> = minimal(
            &found
                .actual
                .iter()
                .filter(|p| !ties(&scope, p, &root(p)).is_empty())
                .map(|p| canonical_place(table, res, &root(p), p))
                .collect::<Vec<_>>(),
        );
        let mut paths: Vec<TiePath> = Vec::new();
        let mut shown: Vec<String> = Vec::new();
        for p in &exact {
            let path = tie_path(table, res, callee, p);
            // Through a field its callers cannot see, the type would have to declare a tie
            // first: the clause stands.
            dz_check::ties::resolve(&scope, &path).ok()?;
            let text = dz_ast::dump::tie_path_str(&path);
            if !shown.contains(&text) {
                shown.push(text);
                paths.push(path);
            }
        }
        let clause = (!shown.is_empty()).then(|| format!("kills {}", shown.join(", ")));
        let killed = leaves(&exact);
        let wider = leaves(&found.declared).iter().any(|d| !killed.iter().any(|k| k.contains(d)));
        let mut written = None;
        let mut written_at = None;
        let mut edit = None;
        if wider {
            // A function a macro wrote has its clause in the macro.
            let written_by_macro = callee.block(callee.root).span.start <= callee.span.end;
            let at = sig.kills_span.filter(|_| !written_by_macro)?;
            let text = file.text();
            written = Some(text.get(at.range())?.to_owned());
            written_at = Some(at);
            edit = Some(match &clause {
                Some(c) => Edit { file: callee.file, span: at, text: c.clone() },
                // The clause goes, and the space before it.
                None => {
                    let start = at.start as usize;
                    let start = if text[..start].ends_with(' ') { start - 1 } else { start };
                    Edit {
                        file: callee.file,
                        span: Span::new(start, at.end as usize),
                        text: String::new(),
                    }
                }
            });
        }
        Some(Kills {
            name: signature.name.clone(),
            paths,
            shown,
            clause,
            written,
            written_at,
            edit,
            calls,
        })
    }
}
