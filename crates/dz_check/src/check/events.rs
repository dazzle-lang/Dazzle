//! What a program's events may look like (spec §3.1, D-0282): `on start` makes its state, and
//! `on tick` is given it again and again.

use super::*;
use dz_ast::{EVENT, EVENT_START, EVENT_TICK};

impl Body<'_, '_> {
    /// Holds `f`, a function of a module, to what the event it is may be; and says that a program
    /// no longer starts at `main`.
    pub(super) fn check_event(&mut self, f: &FnDecl, sig: &FnSig) {
        if !matches!(self.hir.owner(), BodyOwner::Fn(_)) {
            return;
        }
        let root = self.cx.ws.root;
        let library = self.cx.ws.module(root).is_library();
        let at_root = self.cx.module == root;
        if f.name.name == "main" && at_root && self.cx.res.lookup(root, EVENT_START).is_none() {
            return self.main_is_removed(f);
        }
        let Some(event) = f.name.name.strip_prefix(EVENT) else { return };
        let bad = |b: &mut Self, message: String, label: &str, help: &str| {
            b.cx.error_help(codes::BAD_EVENT, f.name.span, message, label, help);
        };
        if f.name.name != EVENT_START && f.name.name != EVENT_TICK {
            let help = if event.contains("::") {
                "a library's events are not built yet: a program has `on start` and `on tick`, and \
                 calls the library's functions from them (spec §3.1)"
            } else {
                "a program has `on start`, which makes its state, and `on tick`, which is given it \
                 again and again (spec §3.1)"
            };
            return bad(self, format!("there is no event `{event}`"), "not an event", help);
        }
        if !at_root {
            let help = "a library is functions and types: the program that uses it starts, and \
                        calls them (spec §3.1)";
            let message = format!("`on {event}` is the program's, and this module is not");
            return bad(self, message, "a module that others use", help);
        }
        if !sig.generics.is_empty() {
            let message = format!("`on {event}` has no type parameters");
            return bad(self, message, "there is no instance to run", "name the types it uses");
        }
        if f.name.name == EVENT_START {
            self.check_start(sig, library, &bad);
        } else {
            self.check_tick(sig, library, &bad);
        }
    }

    fn check_start(
        &mut self,
        sig: &FnSig,
        library: bool,
        bad: &dyn Fn(&mut Self, String, &str, &str),
    ) {
        if !sig.params.is_empty() {
            bad(
                self,
                "`on start` takes no arguments".to_owned(),
                "nothing calls it with one",
                "the program's arguments are `Process::args()` (spec §14.4)",
            );
        } else if library && (sig.fallible || !matches!(sig.ret, Ty::Void | Ty::Error)) {
            bad(
                self,
                "a library's `on start` gives nothing and cannot fail".to_owned(),
                "C runs it once, and has nowhere to put a state or an error",
                "keep what it sets up in a `static`, and handle the failure in it, or export a \
                 function C can ask whether the library is ready (spec §15.5)",
            );
        } else if crate::ties::holds_view(&self.cx.table, &sig.ret, false) {
            let n = self.cx.name_of(&sig.ret);
            bad(
                self,
                format!("the program's state cannot be a `{n}`, which holds a reference"),
                "it is kept for as long as the program runs",
                "give back a type that owns what it holds (spec §3.1, §6.7)",
            );
        }
    }

    fn check_tick(
        &mut self,
        sig: &FnSig,
        library: bool,
        bad: &dyn Fn(&mut Self, String, &str, &str),
    ) {
        if library {
            return bad(
                self,
                "a library has no `on tick`".to_owned(),
                "nothing runs it again and again",
                "export a function that C calls when it wants to (spec §15.5)",
            );
        }
        let start = self.cx.res.lookup(self.cx.ws.root, EVENT_START);
        let Some(ItemSig::Fn(start)) = start.and_then(|s| self.cx.table.get(s)) else {
            return bad(
                self,
                "a program with `on tick` has an `on start`".to_owned(),
                "nothing makes the state it is given",
                "write `on start() -> Game { return Game{} }`, whose result is lent to `on tick` \
                 (spec §3.1)",
            );
        };
        let state = start.ret.clone();
        if state == Ty::Error {
            return;
        }
        let takes = match sig.params.as_slice() {
            [] => state == Ty::Void,
            [p] => {
                p.ty == Ty::Error
                    || matches!(&p.ty, Ty::Ref { mutable: true, inner } if **inner == state)
            }
            _ => false,
        };
        let flow = self.cx.res.lookup(self.cx.res.prelude, "Flow");
        let gives = !sig.fallible
            && (sig.ret == Ty::Error
                || matches!(&sig.ret, Ty::Named { sym, .. } if Some(*sym) == flow));
        if takes && gives {
            return;
        }
        let param = match &state {
            Ty::Void => String::new(),
            t => format!("state: &mut {}", self.cx.name_of(t)),
        };
        let help = format!(
            "write `on tick({param}) -> Flow`: it is lent what `on start` made, and gives back \
             `.Continue`, or `.Stop` to end the program (spec §3.1)"
        );
        if !takes {
            let message = "`on tick` takes the program's state, and nothing else".to_owned();
            bad(self, message, "not what `on start` makes", &help);
        } else if sig.fallible {
            let message = "`on tick` cannot fail".to_owned();
            let help =
                "handle the error in it: say what went wrong and go on with `.Continue`, or \
                        end the program with `.Stop` (spec §3.1, §9.4)";
            bad(self, message, "the program goes on after it", help);
        } else {
            let message = "`on tick` says whether the program goes on".to_owned();
            bad(self, message, "gives back something else", &help);
        }
    }

    /// `fn main()`, which was where a program started until r538.
    fn main_is_removed(&mut self, f: &FnDecl) {
        let span = Span { start: f.span.start, end: f.name.span.end };
        let written = self.cx.text(span).unwrap_or_default();
        let mut d = Diagnostic::error(
            codes::MAIN_REMOVED,
            "a program starts at `on start`, no longer at `fn main`",
        )
        .at(self.cx.file, f.name.span, "nothing runs this")
        .with_help(
            "write `on start() { … }`; where it gives back a value, that is the program's state, \
             which `on tick` is lent again and again (spec §3.1)",
        );
        // Another function may call it by its name, and an event is called by nobody.
        if written.split_whitespace().eq(["fn", "main"]) {
            let edit = dz_diag::Edit { file: self.cx.file, span, text: EVENT_START.to_owned() };
            d = d.with_fix("write `on start`", vec![edit]);
        }
        self.cx.diags.push(d);
    }
}
