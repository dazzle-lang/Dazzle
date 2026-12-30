//! The program's events in C (spec §3.1, D-0282): `on start` makes the state, `on tick` is lent it
//! again and again, and its drop ends the program. The same three functions are what `main` calls
//! here and what the runtime of a `dz dev` build calls, of the newest code (`hot.rs`). A program on the
//! events of a library with an `on run` has that in the place of `on tick`: `main` calls it once, and
//! it calls the other two, by `std`'s `Program` (`runtime/program.c`).

use crate::Gen;
use dz_ast::{EVENT_RUN, EVENT_START, EVENT_TICK};
use dz_check::ItemSig;
use dz_hir::ty::Ty;
use dz_resolve::SymbolId;
use std::fmt::Write as _;

/// What the program does with its state, as functions of a `void*` to it.
pub(crate) struct Events {
    /// Their text.
    pub text: String,
    pub state: Ty,
    /// The state's C type: a `char` nobody reads where there is none.
    pub c: String,
    pub tick: &'static str,
    pub run: &'static str,
    pub drop: &'static str,
}

impl Gen<'_> {
    /// The program's events, asked for before the functions are lowered, as they ask for more. None
    /// where there is no `on start`, which is said where the program is put together.
    pub(crate) fn events(&mut self) -> Option<Events> {
        let find = |g: &mut Self, name: &str| {
            let sym = g.res.lookup(g.ws.root, name)?;
            let ItemSig::Fn(sig) = g.table.get(sym)? else { return None };
            let sig = sig.clone();
            Some((g.fn_name(sym, &[])?, sig))
        };
        let (start, sig) = find(self, EVENT_START)?;
        let tick = find(self, EVENT_TICK);
        let run = find(self, EVENT_RUN);
        let state = sig.ret.clone();
        let none = state == Ty::Void;
        let c = if none { "char".to_owned() } else { self.c_ty(&state) };
        // Nothing frees a region here, so what it gives back is on the heap.
        let place = if self.named_takes_result(&start) {
            self.heap_placement_text()
        } else {
            String::new()
        };
        let mut text = String::from("\nstatic int dz_on_start(void* state) {\n");
        let keep = |from: &str| match none {
            true => "    (void)state;\n".to_owned(),
            false => format!("    memcpy(state, &{from}, sizeof({c}));\n"),
        };
        let failed = self.res.lookup(self.res.prelude, "main_failed");
        match failed.filter(|_| sig.fallible).and_then(|s: SymbolId| self.fn_name(s, &[])) {
            Some(failed) => {
                let ran = self.c_ty(&Ty::Fallible(state.clone().into()));
                let _ = write!(
                    text,
                    "    {ran} ran = {start}({place});\n    \
                     if (!ran.ok) {{ return {failed}(ran.error); }}\n{}",
                    keep("ran.value")
                );
            }
            None if none => {
                let _ = write!(text, "    {start}({place});\n{}", keep(""));
            }
            None => {
                let _ = write!(text, "    {c} made = {start}({place});\n{}", keep("made"));
            }
        }
        text.push_str("    return 0;\n}\n");
        let tick = match tick {
            Some((f, sig)) => {
                // `Flow::Continue`, the first of its two.
                let lent = if sig.params.is_empty() {
                    ("    (void)state;\n", String::new())
                } else {
                    ("", format!("({c}*)state"))
                };
                let _ = write!(
                    text,
                    "\nstatic bool dz_on_tick(void* state) {{\n{}    return {f}({}) == 0;\n}}\n",
                    lent.0, lent.1
                );
                "dz_on_tick"
            }
            None => "NULL",
        };
        let run = match run {
            Some((f, _)) => {
                let _ = write!(text, "\nstatic int dz_on_run(void) {{\n    return {f}();\n}}\n");
                "dz_on_run"
            }
            None => "NULL",
        };
        let drop = match self.drop_glue(&state) {
            Some(d) => {
                let _ = write!(
                    text,
                    "\nstatic void dz_on_drop(void* state) {{\n    {d}(({c}*)state);\n}}\n"
                );
                "dz_on_drop"
            }
            None => "NULL",
        };
        Some(Events { text, state, c, tick, run, drop })
    }

    /// The end of C's `main`, which runs the events, with what goes above it. An error of `on
    /// start` is given to `std`'s `main_failed`, which writes it and gives the exit code (T-1000).
    pub(crate) fn run_events(events: &Events) -> (String, String) {
        let Events { text, c, tick, drop, .. } = events;
        // Not in `main`'s frame: a state may be larger than a stack has room for.
        let above = format!("{text}\nstatic {c} dz_state;\n");
        if events.run != "NULL" {
            // It may come back at once, with the program going on: a browser calls it after `main`. So
            // what ends the program is told by who runs it, and not here.
            let run = format!(
                "    const dz_program_parts parts = {{dz_on_start, {drop}, &dz_state}};\n    \
                 dz_program_is(parts);\n    const int code = {}();\n    dz_end_first(code);\n    \
                 return code;\n",
                events.run
            );
            return (above, run);
        }
        let mut run = String::from("    const int code = dz_on_start(&dz_state);\n");
        let calls = [
            (*tick != "NULL").then(|| format!("        while ({tick}(&dz_state)) {{ }}\n")),
            (*drop != "NULL").then(|| format!("        {drop}(&dz_state);\n")),
        ];
        if calls.iter().any(Option::is_some) {
            let calls: String = calls.into_iter().flatten().collect();
            let _ = write!(run, "    if (code == 0) {{\n{calls}    }}\n");
        }
        run.push_str("    dz_end_first(code);\n    return code;\n");
        (above, run)
    }
}
