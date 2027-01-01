//! Bindings nothing reads (`DZ0406`), and the edit that says one is unread on purpose.
//!
//! The edit is a rename, `x` to `_x`, so it is made everywhere the name is written: where it is
//! declared, at each assignment, and in the clauses of its function's signature. `dz fix` applies
//! it unasked only where nothing else can name it or be hidden by it (T-0828).

use std::collections::{HashMap, HashSet};

use dz_ast::Vis;
use dz_check::TypeTable;
use dz_diag::{codes, Diagnostic, Diagnostics};
use dz_hir::{self as hir, Callee, Hir};
use dz_resolve::Resolution;
use dz_span::{FileId, SourceMap, Span};

use crate::ties::{clause_paths, declared};

/// Unread bindings, gathered over every body before any is reported.
///
/// A macro may copy one parameter declaration into several functions — `#machine`'s
/// parameters become every state's `update`'s. Each copy is a binding of its own, at the
/// same span, and the declaration is unused only if every copy is (spec §12.6, 18.79).
#[derive(Default)]
pub(crate) struct Unread {
    /// Whether some binding at this place is read.
    read: HashMap<(FileId, Span), bool>,
    /// The warning for each place, in the order first found.
    pending: Vec<((FileId, Span), Diagnostic)>,
}

impl Unread {
    pub(crate) fn report(self, diags: &mut Diagnostics) {
        let mut done = HashSet::new();
        for (key, d) in self.pending {
            if !self.read.get(&key).copied().unwrap_or(false) && done.insert(key) {
                diags.push(d);
            }
        }
    }
}

/// What the rest of the program may say of a name.
pub(crate) struct Names<'a> {
    hir: &'a Hir,
    table: &'a TypeTable,
    res: &'a Resolution,
    map: &'a SourceMap,
    /// Every argument passed by name: the function's name, where its call says it, and the
    /// parameter's. Found the first time a parameter asks.
    labels: std::cell::OnceCell<HashSet<(Option<String>, String)>>,
}

impl<'a> Names<'a> {
    pub(crate) fn of(
        hir: &'a Hir,
        table: &'a TypeTable,
        res: &'a Resolution,
        map: &'a SourceMap,
    ) -> Names<'a> {
        Names { hir, table, res, map, labels: Default::default() }
    }

    /// Whether some call passes an argument to a function called `function` by the name
    /// `param`. By name alone, so a method answers for those of its name on other types: a
    /// fix is then offered where it could have been made.
    fn passed_by_name(&self, function: &str, param: &str) -> bool {
        let labels = self.labels.get_or_init(|| {
            let mut found = HashSet::new();
            for (_, body) in self.hir.bodies_and_closures() {
                for l in &body.labels {
                    let callee = l.call.and_then(|c| match &body.expr(c).kind {
                        hir::ExprKind::Call { callee, .. } => match callee {
                            Callee::Fn { sym, .. } => Some(self.res.symbol(*sym).name.clone()),
                            Callee::Ctor { owner, .. } => {
                                Some(self.res.symbol(*owner).name.clone())
                            }
                            Callee::Method { name, .. }
                            | Callee::BaseMethod { name, .. }
                            | Callee::Assoc { name, .. }
                            | Callee::TraitFn { name, .. } => Some(written(name).to_owned()),
                            Callee::Value(_) => None,
                        },
                        _ => None,
                    });
                    found.insert((callee, l.name.clone()));
                }
            }
            found
        });
        [Some(written(function).to_owned()), None]
            .into_iter()
            .any(|f| labels.contains(&(f, param.to_owned())))
    }
}

/// A method's name as it is written: `count#1` is an overload's key.
fn written(name: &str) -> &str {
    name.split('#').next().unwrap_or(name)
}

/// Whether `text` has the name `name` in it.
fn has_name(text: &str, name: &str) -> bool {
    let part = |c: char| c == '_' || c.is_alphanumeric();
    text.match_indices(name).any(|(at, _)| {
        !text[..at].chars().next_back().is_some_and(part)
            && !text[at + name.len()..].chars().next().is_some_and(part)
    })
}

/// The places a function's own signature names its parameter `name`: the roots of its clauses'
/// paths (spec §6.7).
fn in_clauses(sig: &dz_check::FnSig, name: &str) -> Vec<Span> {
    clause_paths(sig)
        .filter(|p| p.module.is_empty() && p.root.name == name)
        .map(|p| p.root.span)
        .collect()
}

/// A warning for each binding of `body` nothing reads (`DZ0406`). The program is still correct,
/// so it is not an error; but an unread `let` is usually a leftover or a typo, and a parameter
/// nothing reads is a signature worth a second look.
pub(crate) fn unused(body: &hir::Body, names: &Names<'_>, unread: &mut Unread) {
    let extent = crate::cache::extent(body);
    let text = names.map.try_get(body.file).and_then(|f| f.text().get(extent.range()));
    unused_in(body, text.unwrap_or_default(), names, unread);
}

/// Whether a value of `ty` is kept only for what its drop does, as a `FileLock` is: it has an `impl Drop`,
/// and no method or field to reach it by, so there is nothing its binding could be read for.
fn held_for_its_end(ty: &hir::ty::Ty, table: &TypeTable) -> bool {
    let Some(sym) = ty.named().filter(|s| table.drop_impl(*s).is_some()) else { return false };
    table
        .struct_sig(sym)
        .is_some_and(|s| s.method_keys.is_empty() && s.fields.iter().all(|f| f.vis != Vis::Public))
}

/// [`unused`], where `text` is the whole function `body` is, or is a closure of.
fn unused_in(body: &hir::Body, text: &str, names: &Names<'_>, unread: &mut Unread) {
    for c in &body.closures {
        unused_in(c, text, names, unread);
    }
    // A closure's captures are made by using them, so each is used.
    let captures = &body.params[..body.captures];
    for (i, (l, u)) in body.locals.iter().zip(hir::local_uses(body)).enumerate() {
        if captures.iter().any(|c| c.index() == i) {
            continue;
        }
        // `self` is part of a method's shape; a leading `_` says "unused on purpose"; a
        // local whose span is not its own name — an implicit `it` — was written by no one;
        // and one a macro's hygiene renamed is the macro author's (spec §12.6).
        let written = l.span.len() as usize == l.name.len();
        let key = (body.file, l.span);
        if u.read {
            unread.read.insert(key, true);
            continue;
        }
        if l.name == "self" || l.name.starts_with('_') || !written || l.name.contains('·') {
            continue;
        }
        unread.read.entry(key).or_insert(false);
        if !u.assigned && held_for_its_end(&l.ty, names.table) {
            continue;
        }
        let what = if l.kind == hir::LocalKind::Param { "parameter" } else { "variable" };
        let d = if u.assigned {
            Diagnostic::warning(
                codes::UNUSED_VARIABLE,
                format!("`{}` is assigned but never read", l.name),
            )
            .at(body.file, l.span, "every value given to it is thrown away")
        } else {
            Diagnostic::warning(
                codes::UNUSED_VARIABLE,
                format!("{what} `{}` is never used", l.name),
            )
            .at(body.file, l.span, "nothing reads this")
        };
        // The span is the name exactly as written (`written` above), so a `_` in front of it
        // renames it: a leading `_` is what says "unused on purpose". A variable that is
        // assigned is named again at each assignment, and each is renamed with it, or the
        // fix would leave them naming nothing (T-0108).
        let mut places = vec![l.span];
        places.extend(
            body.exprs
                .iter()
                .filter(|e| matches!(e.kind, hir::ExprKind::Local(x) if x.index() == i))
                .map(|e| e.span),
        );
        // Another `_x` here would be hidden by this one, or be the same name twice.
        let mut certain = !has_name(text, &format!("_{}", l.name));
        // One the function is given by what it overrides or implements cannot be removed.
        let mut given = matches!(body.owner, hir::BodyOwner::ImplMethod { .. });
        if l.kind == hir::LocalKind::Param && !matches!(body.owner, hir::BodyOwner::Closure { .. })
        {
            // A parameter's name is part of its function: its clauses say it, and a call may.
            if let Some((sig, function)) = declared(body, names.table, names.res) {
                places.extend(in_clauses(&sig, &l.name));
                given |= sig.dispatch == dz_ast::Dispatch::Override;
                certain &= sig.vis != Vis::Public && !names.passed_by_name(&function, &l.name);
            }
        }
        places.sort_by_key(|s| s.start);
        places.dedup();
        given &= l.kind == hir::LocalKind::Param;
        let d = d.with_help(match given {
            true => format!(
                "if that is deliberate, name it `_{}`: it stays, since what this function \
                 implements has it",
                l.name
            ),
            false => {
                format!("if that is deliberate, name it `_{}`; otherwise remove it", l.name)
            }
        });
        // Written by a macro, or otherwise not the name as it is in the file: no edit here can
        // be right, so the rename is left to the help.
        let d = if places.iter().any(|s| s.len() as usize != l.name.len()) {
            d
        } else {
            let edits = places
                .into_iter()
                .map(|s| dz_diag::Edit {
                    file: body.file,
                    span: Span { start: s.start, end: s.start },
                    text: "_".to_owned(),
                })
                .collect();
            let title = format!("rename it `_{}`", l.name);
            match certain {
                true => d.with_fix(title, edits),
                false => d.with_suggestion(title, edits),
            }
        };
        unread.pending.push((key, d));
    }
}
