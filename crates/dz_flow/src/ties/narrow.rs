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
use dz_hir::{Body, BodyOwner, ExprId, ExprKind, Hir};
use dz_resolve::Resolution;
use dz_span::{SourceMap, Span};

use super::body::{analyse_body_killing, body_signature, call_signature, Called, Which};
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
    body_kills_cached(&mut BodyKillsCache::default(), hir, table, res, map, file, range)
}

/// What [`body_kills`] has walked, kept for the next request (T-0330, row 4): an editor asks
/// for the lines it shows each time they scroll, and the walk is the same until the program
/// changes. It belongs to one analysis, and is dropped with it.
#[derive(Default)]
pub struct BodyKillsCache {
    known: HashMap<Called, Option<Kills>>,
}

/// [`body_kills`], starting from what `cache` already knows and leaving there what it found.
/// `cache` must have been filled from this same `hir`.
pub fn body_kills_cached(
    cache: &mut BodyKillsCache,
    hir: &Hir,
    table: &TypeTable,
    res: &Resolution,
    map: &SourceMap,
    file: dz_span::FileId,
    range: Span,
) -> Vec<BodyKills> {
    let mut narrower = Narrower::new(hir, table, res, map);
    // Every entry is settled: one in a cycle is stored only once the cycle is.
    narrower.known = std::mem::take(&mut cache.known);
    let out = body_kills_in(&mut narrower, hir, file, range);
    cache.known = narrower.known;
    out
}

fn body_kills_in(
    narrower: &mut Narrower<'_>,
    hir: &Hir,
    file: dz_span::FileId,
    range: Span,
) -> Vec<BodyKills> {
    let (table, res) = (narrower.table, narrower.res);
    let mut out = Vec::new();
    for (_, body) in hir.bodies().filter(|(_, b)| b.file == file) {
        let Some(who) = named(body, table, res) else { continue };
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

/// The name a call reaches `body` by: a function, a method, a constructor, or a trait
/// implementation's method (T-0330, row 2). Spelt as [`call_signature`] spells the callee,
/// so the two meet.
fn named(body: &Body, table: &TypeTable, res: &Resolution) -> Option<Called> {
    let plain = |home, name: &str| Called { home, name: name.to_owned(), which: Which::Plain };
    match &body.owner {
        BodyOwner::Fn(sym) => Some(plain(*sym, &res.symbol(*sym).name)),
        BodyOwner::Method { owner, name } => Some(plain(*owner, name)),
        BodyOwner::Ctor { owner, index } => Some(Called {
            home: *owner,
            name: res.symbol(*owner).name.clone(),
            which: Which::Ctor(*index),
        }),
        BodyOwner::ImplMethod { imp, name } => {
            match table.impls()[*imp as usize].self_ty.peeled() {
                Ty::Named { sym, .. } => {
                    Some(Called { home: *sym, name: name.clone(), which: Which::Impl(*imp) })
                }
                _ => None,
            }
        }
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

/// How many times a cycle of calls is walked again before it is read at its clause. Each
/// walk can only add paths, and a clause has few, so it settles long before this.
const MAX_ROUNDS: usize = 8;

pub(super) struct Narrower<'a> {
    table: &'a TypeTable,
    res: &'a Resolution,
    map: &'a SourceMap,
    bodies: HashMap<Called, &'a Body>,
    known: HashMap<Called, Option<Kills>>,
    /// The order `known` was filled in, so what a walk learned can be forgotten when it
    /// rested on a guess about a function that calls itself.
    learned: Vec<Called>,
    walking: Vec<Called>,
    /// What a function being walked, and reached again from inside its own walk, is taken
    /// to kill meanwhile: `Some(paths)`, starting at none and growing until a walk finds no
    /// more, or `None` once it is read at its clause.
    guessed: HashMap<Called, Option<Vec<TiePath>>>,
    /// The functions reached again from inside their own walk.
    recursive: Vec<Called>,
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
            if let Some(who) = named(body, table, res) {
                bodies.insert(who, body);
            }
        }
        Narrower {
            table,
            res,
            map,
            bodies,
            known: HashMap::new(),
            learned: Vec::new(),
            walking: Vec::new(),
            guessed: HashMap::new(),
            recursive: Vec::new(),
            unsettled: false,
        }
    }

    /// The function the call at `span` in `body` names, where its body is the one that runs.
    pub(super) fn called_at(&self, body: &Body, span: Span) -> Option<Called> {
        (0..body.exprs.len()).find_map(|i| {
            let id = ExprId(i as u32);
            (body.expr(id).span == span).then(|| self.called(body, id)).flatten()
        })
    }

    /// The function the call `call` in `body` runs, where its body is the one that runs:
    /// as the ties check names it at that call, so what is assumed of it there is found.
    fn called(&self, body: &Body, call: ExprId) -> Option<Called> {
        let ExprKind::Call { callee, args } = &body.expr(call).kind else { return None };
        // A function value, a trait's function on a type not known here: the clause stands.
        let signature = call_signature(body, callee, args, call, self.table, self.res)?;
        let who = Called { home: signature.owner?, name: signature.name, which: signature.which };
        self.bodies.contains_key(&who).then_some(who)
    }

    /// The clauses that would keep the use across the call to `who` in `body`, if `who`
    /// says more than its body kills.
    ///
    /// Only the clauses the use needs are offered (T-0330, row 3): each function below `who`
    /// that would be narrowed is tried left at its clause, deepest first, and stays so where
    /// that leaves the calling body no worse, its callers then taking it at its clause. A
    /// clause that says more than its body kills but not the memory in question is no
    /// business of this use.
    pub(super) fn offer(&mut self, body: &Body, who: &Called) -> Option<NarrowerKills> {
        let (mut best, narrowed) = self.offer_all(body, who)?;
        let mut kept: Vec<Called> = Vec::new();
        for c in narrowed.iter().rev().filter(|c| *c != who) {
            let trial: Vec<Called> = kept.iter().chain([c]).cloned().collect();
            let mut without = self.keeping(&trial);
            if let Some((found, _)) = without.offer_all(body, who) {
                if found.still == best.still {
                    kept = trial;
                    best = found;
                }
            }
        }
        Some(best)
    }

    /// A walk afresh with the functions `kept` read at their clauses, as one whose body
    /// cannot be read is.
    fn keeping(&self, kept: &[Called]) -> Narrower<'a> {
        let bodies =
            self.bodies.iter().filter(|(c, _)| !kept.contains(c)).map(|(c, b)| (c.clone(), *b));
        Narrower {
            table: self.table,
            res: self.res,
            map: self.map,
            bodies: bodies.collect(),
            known: HashMap::new(),
            learned: Vec::new(),
            walking: Vec::new(),
            guessed: HashMap::new(),
            recursive: Vec::new(),
            unsettled: false,
        }
    }

    /// The offer with every function `who` reaches narrowed, and those functions, `who`
    /// first and then in the order the walk reached them.
    fn offer_all(&mut self, body: &Body, who: &Called) -> Option<(NarrowerKills, Vec<Called>)> {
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
        let narrowed: Vec<Called> =
            reach.iter().filter(|c| read(c).is_some_and(|k| k.edit.is_some())).cloned().collect();
        let edits: Vec<Edit> =
            narrowed.iter().filter_map(|c| read(c).and_then(|k| k.edit.clone())).collect();
        let others = edits.len().saturating_sub(1);
        Some((NarrowerKills { name, written, clause, others, edits, still }, narrowed))
    }

    /// Fill in `known` for `who` and everything it calls.
    ///
    /// A function that calls itself, straight or through others, is found at a fixed point
    /// (T-0330, row 1): where its walk reaches it again it is taken to kill nothing, then
    /// what that walk found, and so on until a walk finds no more. What is learned on the
    /// way rests on the guess, so it is forgotten each time the guess grows. Should that not
    /// settle, or the body not be read at all, the calls inside the cycle are read at its
    /// clause, which is never wrong.
    fn learn(&mut self, who: &Called) {
        if self.known.contains_key(who) {
            return;
        }
        if self.walking.contains(who) {
            if !self.recursive.contains(who) {
                self.recursive.push(who.clone());
            }
            return;
        }
        self.walking.push(who.clone());
        self.guessed.insert(who.clone(), Some(Vec::new()));
        let mark = self.learned.len();
        let mut found = None;
        for round in 0..=MAX_ROUNDS {
            self.recursive.retain(|c| c != who);
            found = self.read(who);
            if !self.recursive.contains(who) {
                break;
            }
            let now = found.as_ref().map(|k| k.paths.clone());
            let guess = self.guessed.get(who).cloned().flatten();
            let written = |ps: &Option<Vec<TiePath>>| {
                ps.as_ref().map(|ps| {
                    let mut s: Vec<String> = ps.iter().map(dz_ast::dump::tie_path_str).collect();
                    s.sort();
                    s
                })
            };
            // Read at its clause, the walk is settled whatever it found.
            if guess.is_none() || written(&now) == written(&guess) {
                break;
            }
            for c in self.learned.drain(mark..) {
                self.known.remove(&c);
            }
            let next = if round + 1 < MAX_ROUNDS { now } else { None };
            self.guessed.insert(who.clone(), next);
        }
        self.walking.pop();
        self.guessed.remove(who);
        self.known.insert(who.clone(), found);
        self.learned.push(who.clone());
    }

    /// What a call of `c` is taken to kill in a walk: what its body kills once known, the
    /// guess while it is being walked; `None` for its clause as written.
    fn assumed(&self, c: &Called) -> Option<Vec<TiePath>> {
        match self.known.get(c) {
            Some(k) => k.as_ref().map(|k| k.paths.clone()),
            None => self.guessed.get(c).cloned().flatten(),
        }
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
        for i in 0..callee.exprs.len() {
            if let Some(c) = self.called(callee, ExprId(i as u32)).filter(|c| !calls.contains(c)) {
                calls.push(c);
            }
        }
        for c in &calls {
            self.learn(c);
        }
        calls.retain(|c| self.assumed(c).is_some());
        let assumed: Vec<(Called, Vec<TiePath>)> =
            calls.iter().filter_map(|c| self.assumed(c).map(|ps| (c.clone(), ps))).collect();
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
        // A constructor's `self` is the value it builds, which no caller holds a view into.
        let built = match who.which {
            Which::Ctor(_) => callee.params.first().copied(),
            _ => None,
        };
        let exact: Vec<Place> = minimal(
            &found
                .actual
                .iter()
                .filter(|p| Some(p.local) != built && !ties(&scope, p, &root(p)).is_empty())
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
