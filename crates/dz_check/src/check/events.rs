//! What a program's events may look like (spec §3.1, D-0282): `on start` makes its state, and
//! `on tick` is given it again and again.

use super::*;
use dz_ast::{EVENT, EVENT_RUN, EVENT_START, EVENT_TICK, LIBRARY_RUN, LIBRARY_START, LIBRARY_TICK};

impl Body<'_, '_> {
    /// Holds `f`, a function of a module, to what the event it is may be; and says that a program
    /// no longer starts at `main`.
    pub(super) fn check_event(&mut self, f: &FnDecl, sig: &FnSig) {
        let root = self.cx.ws.root;
        if !matches!(self.hir.owner(), BodyOwner::Fn(_)) {
            return self.check_handler(f, sig);
        }
        let library = self.cx.ws.module(root).is_library();
        let at_root = self.cx.module == root;
        if f.name.name == "main" && at_root && self.start().is_none() {
            return self.main_is_removed(f);
        }
        let Some(event) = f.name.name.strip_prefix(EVENT) else { return };
        let bad = |b: &mut Self, message: String, label: &str, help: &str| {
            b.cx.error_help(codes::BAD_EVENT, f.name.span, message, label, help);
        };
        match f.name.name.as_str() {
            LIBRARY_START => return self.check_library_start(sig, &bad),
            LIBRARY_TICK => return self.check_library_tick(sig, &bad),
            LIBRARY_RUN => return self.check_library_run(sig, &bad),
            // The one a program is given for the library whose events it handles.
            EVENT_RUN if self.cx.text(f.name.span).is_some_and(|w| w.contains("::")) => return,
            EVENT_RUN => {
                let help = "write `on tick`, which is called again and again: `on run` is for a \
                            library whose events something else calls, one written in C (spec §3.1)";
                return bad(self, "a program has no `on run`".to_owned(), "a library's", help);
            }
            EVENT_START | EVENT_TICK => {}
            _ => {
                let help = "a program has `on start`, which makes its state, and `on tick`, which \
                            is given it again and again; or it is on a library's events, written \
                            with its name before them, `on win::frame` (spec §3.1)";
                return bad(self, format!("there is no event `{event}`"), "not an event", help);
            }
        }
        if !at_root {
            let help = if f.name.name == EVENT_TICK {
                "write `on tick<T>(state: &mut T) -> Flow`: a library runs the events it declares \
                 for a program whose state it does not know (spec §3.1)"
            } else {
                "write `on start<T>() !-> T`, which gives back what the library's event that makes \
                 the program's state gives; one with no events has no `on start` (spec §3.1)"
            };
            let message = format!("`on {event}` is the program's, and this module is not");
            return bad(self, message, "a module that others use", help);
        }
        if !sig.generics.is_empty() {
            let message = format!("`on {event}` has no type parameters");
            return bad(self, message, "there is no instance to run", "name the types it uses");
        }
        if f.name.name == EVENT_START {
            self.check_start(sig, library, &bad);
            self.warn_of_a_number(f, sig, library);
        } else {
            self.check_tick(f, sig, library, &bad);
        }
    }

    /// The program's `on start`, or the one it is given for the library whose events it handles. A
    /// library's own, of any state, starts nothing by itself.
    fn start(&self) -> Option<FnSig> {
        let start = self.cx.res.lookup(self.cx.ws.root, EVENT_START)?;
        match self.cx.table.get(start) {
            Some(ItemSig::Fn(sig)) if sig.generics.is_empty() => Some(sig.clone()),
            _ => None,
        }
    }

    /// What makes the program's state, as it is written: `on start`, or `on win::init`.
    fn maker(&self) -> String {
        let start = self.cx.res.lookup(self.cx.ws.root, EVENT_START);
        let written = start.map(|s| self.cx.res.symbol(s)).and_then(|s| {
            self.cx.map.try_get(s.file)?.text().get(s.span.range()).map(str::to_owned)
        });
        written.unwrap_or_else(|| EVENT_START.to_owned())
    }

    /// The handler of a library's event, which is the implementation it was made
    /// (`dz_macro::write_events`): it is lent the state `on start` made, and no other.
    fn check_handler(&mut self, f: &FnDecl, sig: &FnSig) {
        let root = self.cx.ws.root;
        if !f.is_event() || self.cx.module != root || self.cx.ws.module(root).is_library() {
            return;
        }
        // Said of the program as a whole where there is none.
        let Some(start) = self.start() else { return };
        let state = start.ret.clone();
        let Some(Ty::Ref { inner, mutable }) = sig.params.first().map(|p| &p.ty) else { return };
        let form = if *mutable { "&mut " } else { "&" };
        if state == Ty::Error || **inner == Ty::Error || **inner == state {
            return;
        }
        let maker = self.maker();
        // What makes the state is lent whatever else its library gives it.
        if self.cx.text(f.name.span).is_some_and(|w| *w == *maker) {
            return;
        }
        let written = self.cx.text(f.name.span).unwrap_or_default().to_owned();
        let (message, help) = if state == Ty::Void {
            (
                format!("`{written}` is lent the program's state, and `{maker}` makes none"),
                "write `on start() -> Game { return Game{} }`: what it gives back is lent to each \
                 event (spec §3.1)"
                    .to_owned(),
            )
        } else {
            let n = self.cx.name_of(&state);
            (
                format!("`{written}` does not take the program's state"),
                format!("`{maker}` makes a `{n}`, so write `state: {form}{n}` (spec §3.1)"),
            )
        };
        self.cx.error_help(codes::BAD_EVENT, f.params[0].ty.span, message, "not it", help);
    }

    /// `on tick<T>(state: &mut T) -> Flow`, which a library brings for the program that handles
    /// its events.
    fn check_library_tick(&mut self, sig: &FnSig, bad: &dyn Fn(&mut Self, String, &str, &str)) {
        let flow = self.cx.res.lookup(self.cx.res.prelude, "Flow");
        let lent = match (sig.generics.as_slice(), sig.params.as_slice()) {
            ([t], [p]) => {
                p.ty == Ty::Error
                    || matches!(&p.ty, Ty::Ref { mutable: true, inner }
                        if matches!(&**inner, Ty::Param(q) if q.id == t.param.id))
            }
            _ => false,
        };
        let gives = !sig.fallible
            && (sig.ret == Ty::Error
                || matches!(&sig.ret, Ty::Named { sym, .. } if Some(*sym) == flow));
        if !lent || !gives {
            let message = "a library's `on tick` takes the program's state, and nothing else";
            let help = "write `on tick<T>(state: &mut T) -> Flow`: it is lent what the program's \
                        `on start` made, and gives back `.Continue`, or `.Stop` to end the program \
                        (spec §3.1)";
            bad(self, message.to_owned(), "not of the form it is called with", help);
        }
    }

    /// `on start<T>() !-> T`, which a library brings for the program that handles its events.
    fn check_library_start(&mut self, sig: &FnSig, bad: &dyn Fn(&mut Self, String, &str, &str)) {
        let gives = match sig.generics.as_slice() {
            [t] => sig.ret == Ty::Error || matches!(&sig.ret, Ty::Param(q) if q.id == t.param.id),
            _ => false,
        };
        if !gives || !sig.params.is_empty() {
            let message =
                "a library's `on start` takes nothing, and gives back the program's state";
            let help = "write `on start<T>() !-> T`: it calls the library's event that makes the \
                        state, and gives back what that does (spec §3.1)";
            bad(self, message.to_owned(), "not of the form it is called with", help);
        }
    }

    /// `on run<T>() -> i32`, in which a library gives the program to what will call it.
    fn check_library_run(&mut self, sig: &FnSig, bad: &dyn Fn(&mut Self, String, &str, &str)) {
        if sig.generics.len() != 1
            || !sig.params.is_empty()
            || sig.fallible
            || !matches!(sig.ret, Ty::Int(IntTy::I32) | Ty::Error)
        {
            let help = "write `on run<T>() -> i32`: it hands functions that lend the program's \
                        state to its events to what calls them, and gives back the program's exit \
                        code (spec §3.1)";
            let message = "a library's `on run` takes nothing, and gives back an exit code";
            bad(self, message.to_owned(), "not of the form it is called with", help);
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

    /// `on start() -> i32` with no `on tick`: written as C's `main` is, for an exit code that it
    /// does not give (T-1593).
    fn warn_of_a_number(&mut self, f: &FnDecl, sig: &FnSig, library: bool) {
        let tick = self.cx.res.lookup(self.cx.ws.root, EVENT_TICK);
        if library || tick.is_some() || !matches!(sig.ret, Ty::Int(_) | Ty::Float(_)) {
            return;
        }
        let at = f.ret.as_ref().map_or(f.name.span, |t| t.span);
        let d = Diagnostic::warning(
            codes::NUMBER_IS_NOT_THE_EXIT_CODE,
            "what `on start` gives back is not the exit code",
        )
        .at(self.cx.file, at, "the program's state, which nothing uses")
        .with_help(
            "to end the program with a code, call `Process::exit(code)`; to end it with 0, give \
             nothing back (spec §3.1)",
        );
        self.cx.diags.push(d);
    }

    fn check_tick(
        &mut self,
        f: &FnDecl,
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
        // The program's own, or the one it is given for the library whose event it handles, which
        // stands where that handler is.
        let written = self.cx.text(f.name.span).unwrap_or_default().to_owned();
        let Some(start) = self.start() else {
            return bad(
                self,
                format!("a program with `{written}` has an `on start`"),
                "nothing makes the state it is given",
                "write `on start() -> Game { return Game{} }`: what it gives back is lent to every \
                 event (spec §3.1)",
            );
        };
        let state = start.ret.clone();
        if state == Ty::Error || written.contains("::") {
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

impl crate::Ctx<'_> {
    /// `on win::input(state: &mut Game, ev: &win::Event)`, the handler of `event` in this file,
    /// where `alias` is what it calls the library.
    fn handler_of(&self, event: SymbolId, alias: &str, sig: &FnSig) -> String {
        let e = self.res.symbol(event);
        let ty = |t: &Ty| {
            let (mut out, mut word) = (String::new(), String::new());
            for c in self.name_of(t).chars().chain([' ']) {
                if c.is_alphanumeric() || c == '_' {
                    word.push(c);
                    continue;
                }
                let theirs = self.res.lookup(e.module, &word);
                if theirs.is_some_and(|s| self.res.symbol(s).module != self.module) {
                    out.push_str(&format!("{alias}::"));
                }
                out.push_str(&word);
                word.clear();
                out.push(c);
            }
            out.trim_end().to_owned()
        };
        let params: Vec<_> =
            sig.params.iter().map(|p| format!("{}: {}", p.name, ty(&p.ty))).collect();
        let ret = match (&sig.ret, sig.fallible) {
            (Ty::Void, false) => String::new(),
            (Ty::Void, true) => " !->".to_owned(),
            (t, fails) => format!(" {} {}", if fails { "!->" } else { "->" }, ty(t)),
        };
        format!("{EVENT}{alias}::{}({}){ret}", e.name.trim_start_matches(EVENT), params.join(", "))
    }

    /// A handler that takes or gives something else than its event does.
    pub(crate) fn event_mismatch(&mut self, event: SymbolId, want: &FnSig, at: Span, why: &str) {
        let written = self.text(at).unwrap_or_default().to_owned();
        let alias = written.strip_prefix(EVENT).and_then(|w| w.rsplit_once("::"));
        let handler = self.handler_of(event, alias.map_or("", |(a, _)| a), want);
        let why = why.replace("the trait", "the library");
        let message = format!("`{written}` is not of the form its library calls");
        self.error_help(
            codes::BAD_EVENT,
            at,
            message,
            why,
            format!("write `{handler}` (spec §3.1)"),
        );
    }

    /// A function type says nothing of what the handlers of a program end, so what calls them is no
    /// value: whoever called it would not be told. In `unsafe` the code answers for that, as a
    /// library does that hands its events to C.
    pub(crate) fn no_event_value(&mut self, generics: &[ParamDef], span: Span, vouched: bool) {
        if vouched {
            return;
        }
        let mut bounds = generics.iter().flat_map(|g| &g.bounds);
        if bounds.any(|b| self.res.symbol(b.trait_sym).name.starts_with(EVENT)) {
            self.error_help(
                codes::BAD_EVENT,
                span,
                "what calls the program's handlers cannot be a value",
                "it is called, and not kept",
                "call it from a function of your own, and use that one as the value; or write it in \
                 `unsafe`, where nothing you hold is ended by a handler (spec §3.1)",
            );
        }
    }

    /// Whether `span` is where a handler is named, `on serve::request`: what the macro made of it is
    /// said there.
    fn is_a_handler_s_name(&self, span: Span) -> bool {
        self.text(span).is_some_and(|w| w.starts_with(EVENT) && w.contains("::"))
    }

    /// The program's state is not `Share`, and an event of its library is lent `&state`, which many
    /// threads may have at once (spec §3.1): said once, at the field that is to blame. Whether this is
    /// that.
    pub(crate) fn state_not_shared(
        &mut self,
        state: &Ty,
        which: crate::threads::Crossing,
        span: Span,
        named: Option<SymbolId>,
    ) -> bool {
        let of_an_event = named.is_some_and(|s| self.res.symbol(s).name.starts_with(EVENT))
            || self.is_a_handler_s_name(span);
        if which != crate::threads::Crossing::Share || !of_an_event || matches!(state, Ty::Param(_))
        {
            return false;
        }
        let Some(blocker) = self.table.crossing_blocker(state, which) else { return false };
        let found = self.field_to_blame(state, &blocker.path);
        let n = self.name_of(state);
        let what = self.describe_blocker(&crate::threads::Blocker {
            path: found.iter().map(|(_, _, name)| name.clone()).collect(),
            derived: None,
            in_value: false,
            ..blocker
        });
        let (file, at, label) = match &found {
            Some((file, at, _)) => (*file, *at, what),
            None => (self.file, span, what),
        };
        let message = format!(
            "`{n}` is lent to events that many threads may run at once, and it is not `Share`"
        );
        let said = self
            .diags
            .iter()
            .any(|d| d.code == Some(codes::UNSATISFIED_BOUND) && d.message == message);
        if said {
            return true;
        }
        let mut d = Diagnostic::error(codes::UNSATISFIED_BOUND, message)
            .at(file, at, label)
            .with_help(
            "keep what the program changes in a `Mutex` or an atomic, which every thread may use, \
                 and what only reads share as it is (spec §22.2, §22.10)",
        );
        if found.is_some() {
            let label = format!("lends it to one that takes `&{n}`");
            d = d.with_secondary(self.file, span, label);
        }
        self.diags.push(d);
        true
    }

    /// The last field of `path`, from `state` down, that is in a struct of the program's own.
    fn field_to_blame(
        &self,
        state: &Ty,
        path: &[String],
    ) -> Option<(dz_span::FileId, Span, String)> {
        let (mut at, mut found) = (state.clone(), None);
        // The field `name` of a `t`, or of what it is a container of.
        fn field(table: &crate::TypeTable, t: &Ty, name: &str) -> Option<(SymbolId, Span, Ty)> {
            let Ty::Named { sym, args } = t.peeled() else { return None };
            let of = table.with_bases(*sym).into_iter().find_map(|o| {
                let s = table.struct_sig(o)?;
                let i = s.fields.iter().position(|f| f.name == *name)?;
                let types = table.field_types(o, &table.args_as(*sym, args, o), &s.fields);
                Some((o, s.fields[i].span, types.get(i)?.clone()))
            });
            of.or_else(|| args.iter().find_map(|a| field(table, a, name)))
        }
        for name in path {
            let of = field(&self.table, &at, name);
            let Some((owner, span, ty)) = of else { break };
            let symbol = self.res.symbol(owner);
            if symbol.module == self.ws.root {
                found = Some((symbol.file, span, name.clone()));
            }
            at = match ty {
                Ty::OwnPtr { inner, .. } => (*inner).clone(),
                t => t,
            };
        }
        found
    }

    /// `win::tick(state)`, or an event of the library's own, lent something no handler is for.
    pub(crate) fn no_handlers(&mut self, def: &ParamDef, chosen: &Ty, span: Span) {
        // The `on tick` a program is given for a library is written where a handler is. Every event
        // it needs was looked for by name, so what is wrong is in one of the handlers, and said there.
        if self.is_a_handler_s_name(span) {
            return;
        }
        let events = def.bounds.iter().map(|b| b.trait_sym);
        let of = |s: SymbolId| self.res.symbol(s).name.starts_with(EVENT);
        let sig = |s: SymbolId| self.table.struct_sig(s)?.methods.values().next().cloned();
        let mut events: Vec<_> =
            events.filter(|s| of(*s)).filter_map(|s| Some((s, sig(s)?))).collect();
        // One that must be handled is the one to show.
        events.sort_by_key(|(_, sig)| sig.has_body);
        let Some((event, mut sig)) = events.into_iter().next() else { return };
        let library = self.res.symbol(event).module;
        let t = self.name_of(chosen);
        if library == self.module && matches!(chosen, Ty::Param(_)) {
            let message =
                format!("`{t}` may not be the state of a program that handles the events");
            let help = format!("say that it is: `<{t}: events>` (spec §3.1)");
            return self.error_help(codes::BAD_EVENT, span, message, "lends it to one", help);
        }
        let name = self.ws.module(library).name.clone();
        let deps = &self.ws.module(self.module).deps;
        let alias = deps.iter().find(|d| d.module == library).map_or(name, |d| d.alias.clone());
        if let Some(p) = sig.params.first_mut() {
            let mutable = !matches!(p.ty, Ty::Ref { mutable: false, .. });
            p.ty = Ty::Ref { mutable, inner: chosen.clone().into() };
        }
        let handler = self.handler_of(event, &alias, &sig);
        let message = format!("no event of `{alias}` is handled for a `{t}`");
        let help = format!("write `{handler} {{ … }}`, and the others you want (spec §3.1)");
        self.error_help(codes::BAD_EVENT, span, message, "calls its handlers", help);
    }
}
