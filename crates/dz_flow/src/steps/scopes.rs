//! What ends where a scope, a statement or a jump does (spec §6.5, §10.5).
//!
//! As the C has it (`dz_c`'s `lower/scopes.rs`): a scope ends its locals and runs its `defer`s,
//! one list, the last first; a statement ends the temporaries it made, the last first; and a jump
//! does both for each scope it leaves, the innermost first, what a statement of a scope has made
//! before that scope's locals. Each end is written here for whatever the scope holds, moved or
//! not: `settle.rs` sees every move, and takes out the ends of what is not there.

use dz_hir::ty::Ty;
use dz_hir::{BlockId as HirBlock, StmtId, StmtKind};

use super::lower::{Dest, Exit, Loop, Lower, Scope};
use super::{Ending, NameId, Op, Origin, Path, Terminator};

impl Lower<'_> {
    pub fn open(&mut self, lp: Option<Loop>) {
        self.scopes.push(Scope { exits: Vec::new(), temps: self.temps.len(), lp });
    }

    /// Ends the innermost scope.
    pub fn close(&mut self) {
        self.end_scope();
        self.scopes.pop();
    }

    /// Everything the innermost scope holds ends, and the scope is still there: another way
    /// out of it is lowered next.
    pub fn end_scope(&mut self) {
        let exits = self.scopes.last().map(|s| s.exits.clone()).unwrap_or_default();
        self.leave_exits(&exits);
    }

    /// The innermost scope ends `n`.
    pub fn holds(&mut self, n: NameId) {
        if let Some(s) = self.scopes.last_mut() {
            s.exits.push(Exit::End(n));
        }
    }

    pub fn end_name(&mut self, n: NameId, how: Ending) {
        self.op(Op::End { place: Path::of(n), how, maybe: false });
    }

    fn leave_exits(&mut self, exits: &[Exit]) {
        for exit in exits.iter().rev() {
            if self.block.is_none() {
                return;
            }
            match *exit {
                Exit::End(n) => self.end_name(n, Ending::Drop),
                Exit::Rest(n) => self.end_name(n, Ending::DropRest),
                Exit::Defer(s) => self.deferred(s),
            }
        }
    }

    /// The statement `s` a `defer` puts here, in a scope of its own.
    fn deferred(&mut self, s: StmtId) {
        // One that leaves its scope is refused (spec §10.5), and would run itself for ever.
        if self.deferring.contains(&s) {
            return;
        }
        self.deferring.push(s);
        let outer = self.at;
        self.branch(|l| {
            l.open(None);
            l.stmt(s);
            l.close();
        });
        self.at = outer;
        self.deferring.pop();
    }

    /// Before a jump out of the scopes from `depth` in, and of the statement's work since it had
    /// made `from` temporaries.
    pub fn leave(&mut self, depth: usize, from: usize) {
        if self.block.is_none() {
            return;
        }
        let mut end = self.temps.len();
        let from = from.min(end);
        for i in (depth..self.scopes.len()).rev() {
            let at = self.scopes[i].temps.clamp(from, end);
            self.end_temps(at, end);
            end = at;
            let exits = self.scopes[i].exits.clone();
            self.leave_exits(&exits);
        }
        self.end_temps(from, end);
    }

    fn end_temps(&mut self, from: usize, to: usize) {
        for i in (from..to).rev() {
            self.end_name(self.temps[i], Ending::Drop);
        }
    }

    /// Ends the temporaries made since there were `mark`.
    pub fn flush(&mut self, mark: usize) {
        let mark = mark.min(self.temps.len());
        self.end_temps(mark, self.temps.len());
        self.temps.truncate(mark);
    }

    /// Work done on one way through a statement, whose temporaries end with it.
    pub fn branch(&mut self, f: impl FnOnce(&mut Self)) {
        let mark = self.temps.len();
        f(self);
        self.flush(mark);
    }

    /// Hands the temporaries made since `mark` to the innermost scope: a loop's subject's, which
    /// live as long as the loop.
    pub fn keep_temps(&mut self, mark: usize) {
        let kept = self.temps.split_off(mark.min(self.temps.len()));
        if let Some(s) = self.scopes.last_mut() {
            s.exits.extend(kept.into_iter().map(Exit::End));
        }
    }

    /// A block in a scope of its own, its value going to `dest`.
    pub fn block_into(&mut self, id: HirBlock, dest: &Dest) {
        self.branch(|l| {
            l.open(None);
            l.stmts(id, dest);
            l.close();
        });
    }

    /// The statements of `id` in the scope there is; its last expression's value goes to `dest`.
    pub fn stmts(&mut self, id: HirBlock, dest: &Dest) {
        let marked = u32::from(self.body.unsafe_blocks.contains(&id));
        self.unsafe_depth += marked;
        self.stmts_in(id, dest);
        self.unsafe_depth -= marked;
    }

    fn stmts_in(&mut self, id: HirBlock, dest: &Dest) {
        let body = self.body;
        let list = &body.block(id).stmts;
        for (i, &s) in list.iter().enumerate() {
            if self.block.is_none() {
                return;
            }
            let tail = match body.stmt(s).kind {
                StmtKind::Expr(e) if i + 1 == list.len() => Some(e),
                _ => None,
            };
            let returns = matches!(dest, Dest::Return);
            let tail = tail.filter(|e| {
                let ty = self.ty(*e);
                // What a `void` body's last expression gives is nobody's: it ends there.
                let discarded = returns && matches!(self.ret, Ty::Void) && !matches!(ty, Ty::Void);
                !matches!(dest, Dest::None) && !matches!(ty, Ty::Never) && !discarded
            });
            let Some(e) = tail else {
                self.stmt(s);
                continue;
            };
            let mark = self.temps.len();
            self.at(body.stmt(s).span, Origin::Stmt(s), |l| {
                if returns {
                    // A statement of this block, so `&make()` in it ends here (T-1090); a block
                    // that is a value lends what its last expression makes to the one around.
                    l.of_a_statement(|l| l.value_into(e, dest));
                } else {
                    l.value_into(e, dest);
                }
                l.flush(mark);
            });
        }
        if matches!(dest, Dest::Return) && self.block.is_some() {
            if matches!(self.ret, Ty::Void) {
                self.finish_return();
            } else {
                // Every way to here returned, which the checker proved (spec §6.8).
                self.end(Terminator::Stop);
            }
        }
    }

    /// Does `f` as one statement of the innermost scope.
    pub fn of_a_statement(&mut self, f: impl FnOnce(&mut Self)) {
        let outer = std::mem::replace(&mut self.stmt_scope, self.scopes.len().saturating_sub(1));
        let in_cond = std::mem::take(&mut self.in_cond);
        f(self);
        self.in_cond = in_cond;
        self.stmt_scope = outer;
    }

    /// `break` or `continue`.
    pub fn jump(&mut self, label: Option<u32>, is_break: bool) {
        let at = self.scopes.iter().rposition(|s| match (&s.lp, label) {
            (Some(l), Some(id)) => l.id == Some(id),
            (Some(_), None) => true,
            (None, _) => false,
        });
        let Some(depth) = at else {
            // Refused already (`DZ0901`'s kind): nothing says where it goes.
            self.unknown("a `break` or `continue` with no loop");
            self.end(Terminator::Stop);
            return;
        };
        let (to, temps) = match &self.scopes[depth].lp {
            Some(l) => (if is_break { l.after } else { l.next }, l.temps),
            None => return,
        };
        self.leave(depth, temps);
        self.go(to);
    }
}
