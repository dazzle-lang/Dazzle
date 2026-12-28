//! A layer's function bodies, checked on several threads (T-1506).
//!
//! By the last pass every signature is known, and checking a body changes nothing another body reads: it
//! makes its own tree, its diagnostics and the `T?`s written in it, as [`crate::reuse`] says. So that pass
//! only puts each function's body in a list, with what was in scope there, and checks everything else; then
//! the list is shared out, and what each made is put where the body was come to. What is said, and the order
//! of the bodies, are what checking them one after another gives.
//!
//! One thing is between bodies: a constant's value that needs itself is said once, wherever it is first
//! used (T-1283). Where a program has one, its bodies are checked in order on one thread.

use std::sync::Arc;

use dz_ast::FnDecl;
use dz_diag::Diagnostic;
use dz_hir::{Body, BodyOwner};
use dz_span::share::on_each_with;
use dz_span::{FileId, Span};

use crate::*;

/// A function's body to check, and what was in scope where the pass came to it.
pub(crate) struct Waiting<'a> {
    pub privileged: Option<SymbolId>,
    pub owner: BodyOwner,
    pub f: &'a FnDecl,
    pub sig: FnSig,
    pub self_full: Option<Ty>,
    pub module: ModuleId,
    pub file: FileId,
    pub item_type: Option<SymbolId>,
    pub param_scopes: Vec<HashMap<String, Ty>>,
    pub self_tys: Vec<Option<Ty>>,
    /// How many bodies, diagnostics and `T?`s there were: what it makes goes there.
    at: (usize, usize, usize),
    /// Where the editor keeps what it makes.
    key: Option<(reuse::Key, Span)>,
}

/// What checking a body made.
struct Made {
    bodies: Vec<Arc<Body>>,
    diags: Vec<Diagnostic>,
    optionals: Vec<(FileId, Span, Ty)>,
}

impl<'a> Ctx<'a> {
    /// Check one function's body once the pass is over, or, for the editor, put back what checking the
    /// same text under the same interface made before ([`crate::reuse`], T-0023). Every function body
    /// goes through here.
    pub(crate) fn body_waits(
        &mut self,
        privileged: Option<SymbolId>,
        owner: BodyOwner,
        f: &'a FnDecl,
        sig: &FnSig,
        self_full: Option<Ty>,
    ) {
        let file = self.file;
        let key = self.reuse.as_ref().and_then(|_| reuse::key(self.map, file, &owner, f));
        if let Some((key, extent)) = &key {
            if let Some((body, diags, optionals)) =
                self.reuse.as_mut().and_then(|r| r.reuse(key, file, *extent))
            {
                self.hir.push(body);
                self.diags.extend(diags);
                self.written_optionals.extend(optionals);
                return;
            }
        }
        self.waiting.push(Waiting {
            privileged,
            owner,
            f,
            sig: sig.clone(),
            self_full,
            module: self.module,
            file,
            item_type: self.item_type,
            param_scopes: self.param_scopes.clone(),
            self_tys: self.self_tys.clone(),
            at: (self.hir.len(), self.diags.len(), self.written_optionals.len()),
            key,
        });
    }

    /// Check the bodies that wait, and put what each made in its place.
    pub(crate) fn check_waiting(&mut self) {
        let waiting = std::mem::take(&mut self.waiting);
        // About what an expression takes.
        let size = |w: &Waiting| (w.f.span.end - w.f.span.start) as usize / 8;
        let mut made = Vec::new();
        if self.circles.is_empty() {
            let cx = &*self;
            let all = on_each_with(
                &waiting,
                size,
                || cx.fork(),
                |own, w| {
                    let made = own.check_one(w);
                    own.circles.is_empty().then_some(made)
                },
            );
            made = all.into_iter().map_while(|m| m).collect();
        }
        // Some value needs itself.
        if made.len() < waiting.len() {
            made = waiting.iter().map(|w| self.check_one(w)).collect();
        }
        let (mut bodies, mut diags, mut optionals) = (Vec::new(), Vec::new(), Vec::new());
        for (w, made) in waiting.into_iter().zip(made) {
            if let (Some((key, extent)), Some(r)) = (w.key, self.reuse.as_mut()) {
                if let Some(body) = made.bodies.last() {
                    r.keep(key, w.file, extent, body, &made.diags, &made.optionals);
                }
            }
            bodies.push((w.at.0, made.bodies));
            diags.push((w.at.1, made.diags));
            optionals.push((w.at.2, made.optionals));
        }
        self.hir.insert_groups(bodies);
        self.diags.insert_groups(diags);
        for (at, group) in optionals.into_iter().rev().filter(|(_, g)| !g.is_empty()) {
            self.written_optionals.splice(at..at, group);
        }
    }

    /// Check a body where it was come to, and take out what that made.
    fn check_one(&mut self, w: &Waiting<'a>) -> Made {
        (self.module, self.file, self.item_type) = (w.module, w.file, w.item_type);
        self.param_scopes.clone_from(&w.param_scopes);
        self.self_tys.clone_from(&w.self_tys);
        let from = (self.hir.len(), self.diags.len(), self.written_optionals.len());
        check::function_body(self, w);
        Made {
            bodies: self.hir.split_off(from.0),
            diags: self.diags.split_off(from.1),
            optionals: self.written_optionals.split_off(from.2),
        }
    }

    /// A context for another thread to check bodies in, which reads the same types. What it finds a
    /// constant to be it finds for itself.
    fn fork(&self) -> Ctx<'a> {
        Ctx {
            ws: self.ws,
            res: self.res,
            map: self.map,
            diags: self.diags.clone(),
            table: self.table.clone(),
            hir: Hir::default(),
            module: self.module,
            file: self.file,
            param_scopes: Vec::new(),
            self_tys: Vec::new(),
            named_generics: Vec::new(),
            bounds_known: self.bounds_known,
            next_param: self.next_param,
            const_decls: self.const_decls.clone(),
            folded: self.folded.clone(),
            folding: Vec::new(),
            circles: Vec::new(),
            const_types: self.const_types.clone(),
            item_type: None,
            // Only an `impl` as a whole asks for these.
            impl_params: HashMap::new(),
            impl_at: HashMap::new(),
            written_optionals: Vec::new(),
            reuse: None,
            waiting: Vec::new(),
        }
    }
}
