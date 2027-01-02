//! A library's events (spec §3.1, D-0282): `pub events<T> { … }` in the library, and `on
//! sdl::frame(game: &mut Game) -> Flow { … }` in the program that uses it.
//!
//! An event is a trait of one function, its handler the implementation of it for the program's
//! state, and what the library calls a function that asks the state for it. They are written here
//! as exactly that, before names are resolved, so every rule after this is the one traits have, and
//! nothing after it knows of events but by their names, `on frame`, which no code can write.
//! A program on a library's events has none of its own beside them, and is on one library's: it is
//! given the `on start` and the `on tick` that call that one's.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use dz_ast::dump::type_str;
use dz_ast::*;
use dz_diag::{codes, Diagnostic, Diagnostics};
use dz_project::{ModuleId, Workspace};
use dz_resolve::ParsedFile;
use dz_span::{FileId, Span};

/// An event a library declares.
struct Declared {
    file: FileId,
    f: FnDecl,
    /// The library's name for the program's state, `T`.
    state: String,
    /// Whether it makes the state, `init() !-> T`: every other one is lent it.
    makes: bool,
    /// Whether it is lent the state to read, `state: &T`: it may be called on many threads at once.
    shared: bool,
}

/// A library's events, in the order they are declared, and what else says how it is used.
#[derive(Default)]
struct Library {
    events: Vec<Declared>,
    /// Whether there is an `events` block, with something in it or not.
    block: Option<(FileId, Span)>,
    /// Whether it brings an `on tick`: its own or, for one built on another library, that one's.
    ticks: bool,
    /// The same of its `on start`, and whether that one may fail.
    starts: Option<bool>,
    /// The same of an `on run`, which one has in the place of an `on tick`.
    runs: bool,
    /// Whether an event it declares was refused.
    broken: bool,
    /// The names it declares, which a program writes with the library's before them.
    names: HashSet<String>,
}

/// `on sdl::frame(…)`, somewhere.
#[derive(Clone)]
struct Handler {
    module: ModuleId,
    file: FileId,
    /// `sdl`, as it is written there.
    alias: String,
    of: ModuleId,
    event: String,
    /// `Declared::makes`, of the event.
    makes: bool,
    f: FnDecl,
}

impl Handler {
    fn state(&self) -> Option<&Type> {
        state_in(&self.f, self.makes)
    }
}

/// Where a function is written, by its name.
type At = (FileId, Span);

/// The trait of a value that many threads may read at once (spec §22.2).
const SHARE: &str = "Share";

/// An event as a type parameter's bound: its library's name where it is written, and its own.
type Asked = (Option<String>, String);

/// What a library asks of the program's state.
struct Asks {
    /// That it is `Share`, since many threads read it at once.
    shares: bool,
    events: Vec<Asked>,
}

/// The modules a program's own events reach: each with the handlers it has.
type Handlers = BTreeMap<ModuleId, Vec<Handler>>;

/// The events that some module handles in a form that was refused, by it and by their library: said
/// already, so not also that nothing handles them.
type Broken = HashSet<(ModuleId, ModuleId, String)>;

/// Writes every event out as what it is, in place.
pub fn write_events(
    ws: &Workspace,
    files: &mut HashMap<ModuleId, Vec<ParsedFile>>,
    diags: &mut Diagnostics,
) {
    let is = |i: &Item| match &i.kind {
        ItemKind::Events(_) => true,
        ItemKind::Fn(f) => {
            named(f).is_some()
                || f.name.name == EVENT_RUN
                || !f.generics.is_empty() && [EVENT_START, EVENT_TICK].contains(&&*f.name.name)
        }
        _ => false,
    };
    if !files.values().flatten().any(|pf| pf.ast.items.iter().any(is)) {
        return;
    }
    let mut libraries = libraries(ws, files, diags);
    let program = is_program(ws, files);
    let (mut handlers, broken) = handlers(ws, files, &libraries, program, diags);
    let shares = shares(ws, &libraries, &handlers);
    let refused = one_way(ws, files, &libraries, &mut handlers, diags);
    runs_nobody(files, &libraries, &handlers, diags);
    let makers: HashSet<At> = (handlers.values().flatten().filter(|h| h.makes))
        .map(|h| (h.file, h.f.name.span))
        .collect();
    let played = played(ws.root, &handlers);
    let mut added: HashMap<(ModuleId, FileId), Vec<Item>> = HashMap::new();
    said_twice(running(ws.root, &handlers, &played), diags);
    left_out(&libraries, running(ws.root, &handlers, &played), &broken, &shares, &mut added, diags);
    // The libraries first, since one built on another is given its events, and the program last.
    let plays = |m: ModuleId| m == ws.root || played.contains(&m);
    for m in in_order(ws, &handlers).into_iter().filter(|m| plays(*m)) {
        forward(files, &mut libraries, &handlers, m, &mut added);
    }
    for (module, parsed) in files.iter_mut() {
        let own: Vec<Asked> = names_of(&libraries, *module, None).collect();
        let all = Asks {
            shares: shares.contains(module),
            events: all_asked(&libraries, &handlers, *module, &own),
        };
        let own = Asks { shares: all.shares, events: own };
        let mut taken = libraries.get(module).map(|l| l.names.clone()).unwrap_or_default();
        taken.extend(own.events.iter().map(|(_, event)| event.clone()));
        // A library that handles another's events, used for its functions alone, handles none:
        // its handlers would be second ones, and its `on tick` has nobody's to call.
        let idle = !plays(*module) && handlers.contains_key(module);
        let runs = program && *module == ws.root;
        for pf in parsed {
            let more = added.remove(&(*module, pf.file)).unwrap_or_default();
            let asks = !all.events.is_empty() && pf.ast.items.iter().any(asks_for_events);
            if more.is_empty() && !asks && !pf.ast.items.iter().any(is) {
                continue;
            }
            let ast = Arc::make_mut(&mut pf.ast);
            let mut out = Vec::new();
            for item in std::mem::take(&mut ast.items).into_iter().chain(more) {
                let at = match &item.kind {
                    ItemKind::Fn(f) => (pf.file, f.name.span),
                    _ => (pf.file, item.span),
                };
                if !refused.contains(&at) {
                    lower(item, (runs, idle), makers.contains(&at), &taken, &own, &all, &mut out);
                }
            }
            ast.items = out;
        }
    }
}

fn names_of<'l>(
    libraries: &'l HashMap<ModuleId, Library>,
    m: ModuleId,
    alias: Option<&'l str>,
) -> impl Iterator<Item = Asked> + 'l {
    let events = libraries.get(&m).map_or(&[][..], |l| l.events.as_slice());
    events.iter().map(move |e| (alias.map(str::to_owned), e.f.name.name.clone()))
}

/// What `m`'s `on tick` asks of the state it is lent: that it has the events `m` declares, and of
/// a library whose events `m` handles, the ones it leaves to the program.
fn all_asked(
    libraries: &HashMap<ModuleId, Library>,
    handlers: &Handlers,
    m: ModuleId,
    own: &[Asked],
) -> Vec<Asked> {
    let hs = handlers.get(&m).map_or(&[][..], Vec::as_slice);
    let mut out = own.to_vec();
    let mut seen = HashSet::new();
    for h in hs.iter().filter(|h| seen.insert(h.of)) {
        let its = names_of(libraries, h.of, Some(&h.alias));
        out.extend(its.filter(|(_, e)| !hs.iter().any(|o| o.of == h.of && o.event == *e)));
    }
    out
}

/// The libraries whose program's state is `Share`: one with an event that many threads may run at
/// once, and one built on such a one.
fn shares(
    ws: &Workspace,
    libraries: &HashMap<ModuleId, Library>,
    handlers: &Handlers,
) -> HashSet<ModuleId> {
    let has_one = |l: &Library| l.events.iter().any(|e| e.shared);
    let mut out: HashSet<_> =
        libraries.iter().filter(|(_, l)| has_one(l)).map(|(m, _)| *m).collect();
    for m in in_order(ws, handlers) {
        if handlers.get(&m).into_iter().flatten().any(|h| out.contains(&h.of)) {
            out.insert(m);
        }
    }
    out
}

/// `sdl::frame` of `on sdl::frame`.
fn named(f: &FnDecl) -> Option<(&str, &str)> {
    f.name.name.strip_prefix(EVENT)?.rsplit_once("::")
}

fn bad(file: FileId, at: Span, message: String, label: &str, help: String) -> Diagnostic {
    Diagnostic::error(codes::BAD_EVENT, message).at(file, at, label).with_help(help)
}

/// The type an event is lent, `Game` of `game: &mut Game` or of `game: &Game`.
fn state_of(f: &FnDecl) -> Option<&Type> {
    match &f.params.first()?.ty.kind {
        TypeKind::Ref { inner, .. } => Some(inner),
        _ => None,
    }
}

/// Whether what `f` is lent first is lent to be read.
fn is_lent_to_read(f: &FnDecl) -> bool {
    f.params.first().is_some_and(|p| matches!(p.ty.kind, TypeKind::Ref { mutable: false, .. }))
}

/// Whether one of a type parameter's bounds is `Share`.
fn asks_to_share(p: &GenericParam) -> bool {
    p.bounds.iter().any(|b| b.segments.last().is_some_and(|s| s.name.name == SHARE))
}

/// The program's state, as an event that makes it, or that is lent it, says it.
fn state_in(f: &FnDecl, makes: bool) -> Option<&Type> {
    match makes {
        true => f.ret.as_ref(),
        false => state_of(f),
    }
}

/// Whether the module at the root is a program: a library is there where it is checked by itself.
fn is_program(ws: &Workspace, files: &HashMap<ModuleId, Vec<ParsedFile>>) -> bool {
    files.get(&ws.root).into_iter().flatten().flat_map(|pf| &pf.ast.items).any(|i| {
        matches!(&i.kind, ItemKind::Fn(f)
            if f.generics.is_empty() && (f.name.name == EVENT_START || named(f).is_some()))
    })
}

fn declares_fn(files: &HashMap<ModuleId, Vec<ParsedFile>>, m: ModuleId, name: &str) -> bool {
    files.get(&m).into_iter().flatten().any(|pf| {
        pf.ast.items.iter().any(|i| matches!(&i.kind, ItemKind::Fn(f) if f.name.name == name))
    })
}

fn libraries(
    ws: &Workspace,
    files: &HashMap<ModuleId, Vec<ParsedFile>>,
    diags: &mut Diagnostics,
) -> HashMap<ModuleId, Library> {
    let mut out = HashMap::new();
    for m in ws.modules() {
        let Some(parsed) = files.get(&m.id) else { continue };
        let mut l = Library::default();
        for pf in parsed {
            for item in &pf.ast.items {
                match &item.kind {
                    ItemKind::Events(e) => events_of(&mut l, pf.file, item, e, diags),
                    ItemKind::Fn(f) if f.name.name == EVENT_TICK => l.ticks = true,
                    ItemKind::Fn(f) if f.name.name == EVENT_START && !f.generics.is_empty() => {
                        l.starts = Some(f.fallible);
                    }
                    ItemKind::Fn(f) if f.name.name == EVENT_RUN => l.runs = true,
                    _ => {}
                }
                if let Some(n) = crate::top_name(item) {
                    l.names.insert(n.to_owned());
                }
            }
        }
        if l.block.is_some() || l.ticks || l.runs {
            out.insert(m.id, l);
        }
    }
    out
}

fn events_of(l: &mut Library, file: FileId, item: &Item, e: &EventsDecl, diags: &mut Diagnostics) {
    if let Some((first, at)) = l.block.replace((file, e.name.span)) {
        let help = "write them all in one: they share the program's state (spec §3.1)";
        let message = "a library declares its events in one block".to_owned();
        diags.push(
            bad(file, e.name.span, message, "a second one", help.to_owned()).with_secondary(
                first,
                at,
                "the first",
            ),
        );
        return;
    }
    if item.vis != Vis::Public {
        let help = "write `pub events`: the program that uses the library writes them (spec §3.1)";
        let message = "events nobody else sees are handled by nobody".to_owned();
        diags.push(bad(file, e.name.span, message, "not `pub`", help.to_owned()));
    }
    let [p] = e.generics.params.as_slice() else {
        let help = "write `pub events<T> { … }`: `T` is the state of the program that uses the \
                    library, and each event is lent it first (spec §3.1)";
        let message = "events have one type parameter, the program's state".to_owned();
        diags.push(bad(file, e.name.span, message, "of what program?", help.to_owned()));
        return;
    };
    let state = p.name.name.clone();
    let mut whole = true;
    for m in &e.items {
        let MemberKind::Fn(f) = &m.kind else { continue };
        if f.name.name.is_empty() {
            whole = false;
            continue;
        }
        let is_state = |t: &Type| type_str(t) == state;
        let lent = state_of(f).is_some_and(is_state);
        let makes = !lent && f.ret.as_ref().is_some_and(is_state);
        if !lent && !makes || !f.generics.is_empty() || f.self_param.is_some() {
            whole = false;
            let help = format!(
                "write `{}(state: &mut {state}, …)`: it is lent the program's state first, and only \
                 the one that makes it, `init() !-> {state}`, is not (spec §3.1)",
                f.name.name
            );
            let message = format!("`{}` does not take the program's state first", f.name.name);
            diags.push(bad(file, f.name.span, message, "whose event is it?", help));
        } else if makes && f.body.is_some() {
            let help =
                "write it with no body: only the program knows what its state is (spec §3.1)";
            let message =
                format!("`{}` makes the program's state, which no library can", f.name.name);
            diags.push(bad(file, f.name.span, message, "has a body", help.to_owned()));
        }
        let shared = lent && is_lent_to_read(f);
        if shared && !asks_to_share(p) {
            whole = false;
            let help = format!(
                "write `pub events<{state}: {SHARE}>`, so that a program whose state two threads may not \
                 read at once is refused; or lend it to be changed, `state: &mut {state}`, in an event \
                 that only the main thread runs (spec §3.1, §22.2)"
            );
            let message = format!(
                "`{}` is lent `&{state}`, which many threads may have at once, and `{state}` need not be \
                 `{SHARE}`",
                f.name.name
            );
            diags.push(bad(file, f.params[0].ty.span, message, "lent to be read", help));
        }
        let first = l.events.iter().find(|d| d.makes && makes);
        if let Some(first) = first {
            let help = "a program has one state, made once: give one of them the state to change, \
                        `state: &mut T` (spec §3.1)";
            let message = "two events make the program's state".to_owned();
            diags.push(
                bad(file, f.name.span, message, "makes a second", help.to_owned()).with_secondary(
                    first.file,
                    first.f.name.span,
                    "the first",
                ),
            );
        }
        // Declared all the same, so what handles it is not told that it is none.
        l.events.push(Declared { file, f: f.clone(), state: state.clone(), makes, shared });
    }
    l.broken |= !whole;
    if whole
        && item.vis != Vis::Private
        && !l.events.is_empty()
        && !l.events.iter().any(|d| d.makes)
    {
        let help = format!(
            "write one that does, `init() !-> {state}`, and call it from the library's `on \
             start<{state}>() !-> {state} {{ return init<{state}>() }}` (spec §3.1)"
        );
        let message = "none of these events makes the program's state".to_owned();
        diags.push(bad(file, e.name.span, message, "what is each lent?", help));
    }
}

/// The module `alias` names in `file` of `module`: a dependency, or an import's other name for one.
fn module_named(
    ws: &Workspace,
    module: ModuleId,
    pf: &ParsedFile,
    alias: &str,
) -> Option<ModuleId> {
    let written = pf.ast.imports.iter().find_map(|i| match &i.kind {
        ImportKind::Module { path, alias: Some(a) } if a.name == alias => {
            Some(path.segments.iter().map(|s| s.name.name.as_str()).collect::<Vec<_>>())
        }
        _ => None,
    });
    let path = written.unwrap_or_else(|| alias.split("::").collect());
    let mut at = module;
    for (n, name) in path.iter().enumerate() {
        let dep = ws.module(at).deps.iter().find(|d| d.alias == *name && !d.implicit)?;
        if n > 0 && !dep.public {
            return None;
        }
        at = dep.module;
    }
    Some(at)
}

fn handlers(
    ws: &Workspace,
    files: &HashMap<ModuleId, Vec<ParsedFile>>,
    libraries: &HashMap<ModuleId, Library>,
    program: bool,
    diags: &mut Diagnostics,
) -> (Handlers, Broken) {
    let (mut out, mut broken) = (Handlers::new(), Broken::new());
    for m in ws.modules() {
        for pf in files.get(&m.id).into_iter().flatten() {
            for item in &pf.ast.items {
                let ItemKind::Fn(f) = &item.kind else { continue };
                let Some((alias, event)) = named(f) else { continue };
                let mut refuse = |message: String, label: &str, help: String| {
                    diags.push(bad(pf.file, f.name.span, message, label, help));
                };
                let Some(of) = module_named(ws, m.id, pf, alias) else {
                    refuse(
                        format!("there is no library `{alias}` here"),
                        "whose event is this?",
                        "name it as `[dependencies]` in `dazzle.toml` does (spec §3.1, §3.2)"
                            .to_owned(),
                    );
                    continue;
                };
                let events = libraries.get(&of).map_or(&[][..], |l| l.events.as_slice());
                let names = || events.iter().map(|e| e.f.name.name.as_str());
                let meant = dz_diag::closest(event, names()).unwrap_or(event.to_owned());
                let mut broken = || broken.insert((m.id, of, meant.clone()));
                if !names().any(|n| n == event) {
                    broken();
                    let help = match dz_diag::closest(event, names()) {
                        Some(n) => format!("did you mean `on {alias}::{n}`?"),
                        None if events.is_empty() => format!(
                            "`{alias}` declares no events: call its functions from `on start` and \
                             `on tick` (spec §3.1)"
                        ),
                        None => {
                            let all: Vec<_> =
                                names().map(|n| format!("`on {alias}::{n}`")).collect();
                            format!("it has {}", all.join(", "))
                        }
                    };
                    refuse(format!("`{alias}` has no event `{event}`"), "not one of its", help);
                    continue;
                }
                let of_it = |is: fn(&Declared) -> bool| {
                    events.iter().any(|e| e.f.name.name == event && is(e))
                };
                let (makes, shared) = (of_it(|e| e.makes), of_it(|e| e.shared));
                let in_program = m.id == ws.root && program;
                let form = if shared { "&" } else { "&mut " };
                let in_its_form = makes || is_lent_to_read(f) == shared;
                let Some(state) = state_in(f, makes).filter(|_| in_its_form) else {
                    broken();
                    let t = match state_of(f).filter(|_| !makes) {
                        Some(t) => type_str(t),
                        None => if in_program { "Game" } else { "T" }.to_owned(),
                    };
                    if shared && state_of(f).is_some() {
                        refuse(
                            format!(
                                "`on {alias}::{event}` is lent the program's state to read, not to change"
                            ),
                            "many threads may run it at once",
                            format!(
                                "write `on {alias}::{event}(state: &{t}, …)`, and keep what it changes in \
                                 a `Mutex` or an atomic (spec §3.1, §22.10)"
                            ),
                        );
                        continue;
                    }
                    if makes {
                        refuse(
                            format!("`on {alias}::{event}` gives back the program's state"),
                            "gives nothing",
                            format!("write `on {alias}::{event}(…) -> {t}` (spec §3.1)"),
                        );
                        continue;
                    }
                    let maker = events.iter().find(|e| e.makes).map_or("", |e| &e.f.name.name);
                    refuse(
                        format!("`on {alias}::{event}` does not take the program's state first"),
                        &format!("it is lent what `on {alias}::{maker}` made"),
                        format!("write `on {alias}::{event}(state: {form}{t}, …)` (spec §3.1)"),
                    );
                    continue;
                };
                if !in_program && f.generics.is_empty() {
                    broken();
                    refuse(
                        format!("a library does not know the program is a `{}`", type_str(state)),
                        "for one type only",
                        format!(
                            "write `on {alias}::{event}<T>(…)`, and `T` for its state: that is the \
                             state of the program that uses the library (spec §3.1)"
                        ),
                    );
                    continue;
                }
                if in_program && !f.generics.is_empty() {
                    broken();
                    refuse(
                        format!("`on {alias}::{event}` has no type parameters"),
                        "a program has one state",
                        "name the type of the program's state (spec §3.1)".to_owned(),
                    );
                    continue;
                }
                out.entry(m.id).or_default().push(Handler {
                    module: m.id,
                    file: pf.file,
                    alias: alias.to_owned(),
                    of,
                    event: event.to_owned(),
                    makes,
                    f: f.clone(),
                });
            }
        }
    }
    (out, broken)
}

/// A program is on its own events or on a library's, never on both, and on one library's; and a
/// library is built on one. What is written of another is taken out, by where it is.
fn one_way(
    ws: &Workspace,
    files: &HashMap<ModuleId, Vec<ParsedFile>>,
    libraries: &HashMap<ModuleId, Library>,
    handlers: &mut Handlers,
    diags: &mut Diagnostics,
) -> HashSet<At> {
    let mut refused = HashSet::new();
    for hs in handlers.values_mut() {
        let first = hs[0].clone();
        if let Some(other) = hs.iter().find(|h| h.of != first.of) {
            let (a, b) = (&first.alias, &other.alias);
            let message = format!("events of two libraries, `{a}` and `{b}`");
            let help =
                "handle one's, and call the other's functions from them; or handle neither's, and \
                 call both from `on start` and `on tick`, in the order you want (spec §3.1)"
                    .to_string();
            let label = format!("an event of `{b}`'s");
            diags.push(bad(other.file, other.f.name.span, message, &label, help).with_secondary(
                first.file,
                first.f.name.span,
                format!("and one of `{a}`'s"),
            ));
            refused.extend(hs.iter().filter(|h| h.of != first.of).map(|h| (h.file, h.f.name.span)));
            hs.retain(|h| h.of == first.of);
        }
    }
    let Some(first) = handlers.get(&ws.root).map(|hs| hs[0].clone()) else { return refused };
    if !first.f.generics.is_empty() {
        return refused;
    }
    let mut own: Vec<(FileId, &FnDecl)> = Vec::new();
    for pf in files.get(&ws.root).into_iter().flatten() {
        for item in &pf.ast.items {
            if let ItemKind::Fn(f) = &item.kind {
                if [EVENT_START, EVENT_TICK].contains(&&*f.name.name) {
                    own.push((pf.file, f));
                }
            }
        }
    }
    own.sort_by_key(|(_, f)| f.name.name != EVENT_START);
    let Some((file, f)) = own.first() else { return refused };
    let alias = &first.alias;
    let events = libraries.get(&first.of).map_or(&[][..], |l| l.events.as_slice());
    let theirs = match f.name.name == EVENT_START {
        true => events.iter().find(|e| e.makes),
        false => events.iter().find(|e| !e.makes && e.f.body.is_none()),
    };
    let theirs = theirs.map_or(&first.event, |e| &e.f.name.name);
    let message = format!("`{}` in a program that is on the events of `{alias}`", f.name.name);
    let help = format!(
        "write what it does in `on {alias}::{theirs}`, or handle none of `{alias}`'s events, and call \
         its functions from `on start` and `on tick` (spec §3.1)"
    );
    diags.push(bad(*file, f.name.span, message, "the program's own", help).with_secondary(
        first.file,
        first.f.name.span,
        "the library's",
    ));
    // It goes on as one on its own events, where it has what makes its state.
    if f.name.name == EVENT_START {
        let hs = handlers.remove(&ws.root).unwrap_or_default();
        refused.extend(hs.iter().map(|h| (h.file, h.f.name.span)));
    } else {
        refused.extend(own.iter().map(|(file, f)| (*file, f.name.span)));
    }
    refused
}

/// A library with events, and without what a program that handles them needs from it.
fn runs_nobody(
    files: &HashMap<ModuleId, Vec<ParsedFile>>,
    libraries: &HashMap<ModuleId, Library>,
    handlers: &Handlers,
    diags: &mut Diagnostics,
) {
    let mut all: Vec<_> = libraries.iter().filter(|(m, _)| !handlers.contains_key(m)).collect();
    all.sort_by_key(|(m, _)| **m);
    for (m, l) in all {
        let Some((file, at)) = l.block.filter(|_| !l.broken) else { continue };
        let Some(maker) = l.events.iter().find(|e| e.makes) else { continue };
        let t = &maker.state;
        let arrow = if maker.f.fallible { "!->" } else { "->" };
        let (what, written) = if !declares_fn(files, *m, EVENT_START) {
            let call = format!("{{ return {}<{t}>() }}", maker.f.name.name);
            ("on start", format!("on start<{t}>() {arrow} {t} {call}"))
        } else if !l.ticks && !l.runs {
            ("on tick", format!("on tick<{t}>(state: &mut {t}) -> Flow {{ … }}"))
        } else {
            continue;
        };
        let message = format!("a library with events and no `{what}`");
        let help = format!("write `{written}`: a program on these events runs on it (spec §3.1)");
        diags.push(bad(file, at, message, "nothing calls them", help));
    }
}

/// The libraries whose events `root` handles, and those these are built on in turn. A library
/// that handles another's events may be used for its functions alone: then it handles none.
fn played(root: ModuleId, handlers: &Handlers) -> BTreeSet<ModuleId> {
    let mut out = BTreeSet::new();
    let mut from = vec![root];
    while let Some(m) = from.pop() {
        for h in handlers.get(&m).into_iter().flatten() {
            if out.insert(h.of) {
                from.push(h.of);
            }
        }
    }
    out
}

/// The handlers that run.
fn running<'h>(
    root: ModuleId,
    handlers: &'h Handlers,
    played: &'h BTreeSet<ModuleId>,
) -> impl Iterator<Item = &'h Handler> {
    handlers.values().flatten().filter(move |h| h.module == root || played.contains(&h.module))
}

fn said_twice<'h>(running: impl Iterator<Item = &'h Handler>, diags: &mut Diagnostics) {
    let mut first: HashMap<(ModuleId, &str), &Handler> = HashMap::new();
    for h in running {
        let Some(f) = first.insert((h.of, h.event.as_str()), h) else { continue };
        first.insert((h.of, h.event.as_str()), f);
        let help = "an event has one handler, so the order things happen in is the order they \
                    are written in: call the second from the first (spec §3.1)";
        let message = format!("`on {}::{}` is handled twice", h.alias, h.event);
        diags.push(
            bad(h.file, h.f.name.span, message, "a second handler", help.to_owned())
                .with_secondary(f.file, f.f.name.span, "the first"),
        );
    }
}

/// An event nobody handles, of a library some of whose events are handled: one with a body of its
/// own is given that one, and any other is missing.
fn left_out<'h>(
    libraries: &HashMap<ModuleId, Library>,
    running: impl Iterator<Item = &'h Handler>,
    broken: &Broken,
    shares: &HashSet<ModuleId>,
    added: &mut HashMap<(ModuleId, FileId), Vec<Item>>,
    diags: &mut Diagnostics,
) {
    // Each library's first handler, which what is missing is told at and written beside.
    let mut first: BTreeMap<ModuleId, &Handler> = BTreeMap::new();
    let mut handled = HashSet::new();
    for h in running {
        let shown = first.entry(h.of).or_insert(h);
        // What makes the state says what it is.
        if h.makes && !shown.makes {
            *shown = h;
        }
        handled.insert((h.of, h.event.as_str()));
    }
    for (of, h) in first {
        let Some(l) = libraries.get(&of) else { continue };
        for e in &l.events {
            let name = e.f.name.name.as_str();
            if handled.contains(&(of, name)) {
                continue;
            }
            let Some(state) = h.state() else { continue };
            if e.f.body.is_none() {
                if broken.contains(&(h.module, of, name.to_owned())) {
                    continue;
                }
                let written = as_a_program_writes(l, e, h, state);
                let message = format!("nothing handles `on {}::{name}`", h.alias);
                let help = format!("write `{written} {{ … }}` (spec §3.1)");
                diags.push(
                    bad(h.file, h.f.name.span, message, "another event of the same library", help)
                        .with_secondary(e.file, e.f.name.span, "called here with nobody to answer"),
                );
                continue;
            }
            let handler = Handler { event: name.to_owned(), ..h.clone() };
            let nothing = Asks { shares: shares.contains(&h.module), events: Vec::new() };
            added.entry((h.module, h.file)).or_default().push(handles(&handler, None, &nothing));
        }
    }
}

/// `on sdl::frame(state: &mut Game, ev: &sdl::Event) -> Flow`, as the program would write it.
fn as_a_program_writes(l: &Library, e: &Declared, h: &Handler, state: &Type) -> String {
    let state = type_str(state);
    let ty = |t: &Type| {
        let text = type_str(t);
        let (mut out, mut word) = (String::new(), String::new());
        for c in text.chars().chain([' ']) {
            if c.is_alphanumeric() || c == '_' {
                word.push(c);
                continue;
            }
            if word == e.state {
                out.push_str(&state);
            } else {
                if l.names.contains(&word) && !out.ends_with("::") {
                    out.push_str(&format!("{}::", h.alias));
                }
                out.push_str(&word);
            }
            word.clear();
            out.push(c);
        }
        out.trim_end().to_owned()
    };
    let params: Vec<_> =
        e.f.params.iter().map(|p| format!("{}: {}", p.name.name, ty(&p.ty))).collect();
    let arrow = if e.f.fallible { " !->" } else { " ->" };
    let ret = match &e.f.ret {
        Some(t) => format!("{arrow} {}", ty(t)),
        None if e.f.fallible => arrow.to_owned(),
        None => String::new(),
    };
    format!("on {}::{}({}){ret}", h.alias, e.f.name.name, params.join(", "))
}

/// The modules that handle events, each after the ones whose events it handles.
fn in_order(ws: &Workspace, handlers: &Handlers) -> Vec<ModuleId> {
    fn visit(
        m: ModuleId,
        handlers: &Handlers,
        seen: &mut HashSet<ModuleId>,
        out: &mut Vec<ModuleId>,
    ) {
        if !seen.insert(m) {
            return;
        }
        for h in handlers.get(&m).into_iter().flatten() {
            visit(h.of, handlers, seen, out);
        }
        out.push(m);
    }
    let (mut seen, mut out) = (HashSet::new(), Vec::new());
    for m in handlers.keys().copied().chain([ws.root]) {
        visit(m, handlers, &mut seen, &mut out);
    }
    out
}

/// Gives `m`, which handles a library's events, the `on start` and `on tick` that call that
/// library's, where it has none of its own.
fn forward(
    files: &HashMap<ModuleId, Vec<ParsedFile>>,
    libraries: &mut HashMap<ModuleId, Library>,
    handlers: &Handlers,
    m: ModuleId,
    added: &mut HashMap<(ModuleId, FileId), Vec<Item>>,
) {
    let Some(hs) = handlers.get(&m) else { return };
    let h = hs.iter().find(|h| h.makes).unwrap_or(&hs[0]);
    let Some(base) = libraries.get(&h.of) else { return };
    let (ticks, starts, runs) = (base.ticks, base.starts, base.runs);
    let mut give = |f: Item| added.entry((m, h.file)).or_default().push(f);
    let own = libraries.entry(m).or_default();
    if !own.ticks && !own.runs {
        (own.ticks, own.runs) = (ticks, runs);
        if ticks {
            give(calls_the(h, EVENT_TICK, false));
        }
        if runs {
            give(calls_the(h, EVENT_RUN, false));
        }
    }
    if let Some(fallible) = starts.filter(|_| !declares_fn(files, m, EVENT_START)) {
        own.starts = Some(fallible);
        give(calls_the(h, EVENT_START, fallible));
    }
}

// --- writing them out -----------------------------------------------------

fn one(span: Span, name: &str) -> PathSegment {
    PathSegment { span, name: Ident::new(span, name.to_owned()), generics: Vec::new() }
}

fn path(span: Span, names: &[&str]) -> Path {
    Path { span, segments: names.iter().map(|n| one(span, n)).collect() }
}

/// `on frame<T>`, the trait an event is.
fn trait_path(span: Span, alias: Option<&str>, event: &str, state: Type) -> Path {
    let mut segments: Vec<_> =
        alias.into_iter().flat_map(|a| a.split("::")).map(|a| one(span, a)).collect();
    let mut last = one(span, &format!("{EVENT}{event}"));
    last.generics.push(state);
    segments.push(last);
    Path { span, segments }
}

fn named_type(span: Span, name: &str) -> Type {
    Type { span, kind: TypeKind::Path(path(span, &[name])) }
}

/// `f` as one that may change all it is lent, which is what an event is for: its caller keeps
/// no reference into any of it, and nobody has to write so.
fn may_change_all(f: &mut FnDecl) {
    for p in &f.params {
        let lent = matches!(p.ty.kind, TypeKind::Ref { mutable: true, .. });
        if !lent || f.kills.iter().any(|k| k.steps.is_empty() && k.root.name == p.name.name) {
            continue;
        }
        let (span, root) = (p.name.span, p.name.clone());
        f.kills.push(TiePath { span, module: Vec::new(), root, steps: Vec::new() });
    }
}

fn on_the_main_thread(span: Span) -> Vec<Attr> {
    vec![Attr { span, name: Ident::new(span, "main_thread"), args: Vec::new() }]
}

/// `f`'s body made `return callee(its parameters)`, handing on a failure.
fn only_calls(f: &mut FnDecl, callee: Path) {
    let span = f.name.span;
    let expr = |kind| Expr { span, kind };
    let args = f
        .params
        .iter()
        .map(|p| expr(ExprKind::Path(path(span, &[p.name.name.as_str()]))))
        .collect();
    let mut e = expr(ExprKind::Call { callee: Box::new(expr(ExprKind::Path(callee))), args });
    if f.fallible {
        let clause = OrClause::Value(expr(ExprKind::Return(None)));
        e = expr(ExprKind::Or { expr: Box::new(e), clause: Box::new(clause) });
    }
    if f.ret.is_some() {
        e = expr(ExprKind::Return(Some(Box::new(e))));
    }
    let stmt = Stmt { span, docs: Vec::new(), kind: StmtKind::Expr(e) };
    f.body = Some(Block { span, stmts: vec![stmt] });
}

/// Each of the type parameters a program's state, which is what `asked` says.
fn ask_for(generics: &mut Generics, asked: &Asks) {
    for p in &mut generics.params {
        ask_of(p, asked);
    }
}

fn ask_of(p: &mut GenericParam, asked: &Asks) {
    let (span, name) = (p.name.span, p.name.name.clone());
    if asked.shares && !asks_to_share(p) {
        p.bounds.push(path(span, &[SHARE]));
    }
    let bound = |(alias, e): &Asked| trait_path(span, alias.as_deref(), e, named_type(span, &name));
    p.bounds.extend(asked.events.iter().map(bound));
}

/// The implementation that `h` is, with `body`, its function, or with what the event does by itself.
fn handles(h: &Handler, body: Option<Item>, own: &Asks) -> Item {
    let span = h.f.name.span;
    let state = h.state().cloned().unwrap_or(Type { span, kind: TypeKind::Error });
    let mut generics = h.f.generics.clone();
    ask_for(&mut generics, own);
    let (mut docs, mut attrs, mut items, mut whole) = (Vec::new(), Vec::new(), Vec::new(), span);
    if let Some(item) = body {
        whole = item.span;
        (docs, attrs) = (item.docs, item.attrs);
        if let ItemKind::Fn(mut f) = item.kind {
            f.name.name = format!("{EVENT}{}", h.event);
            f.generics.params.clear();
            may_change_all(&mut f);
            items.push(Member {
                span: whole,
                docs: std::mem::take(&mut docs),
                attrs: std::mem::take(&mut attrs),
                vis: Vis::Private,
                kind: MemberKind::Fn(f),
                file: None,
            });
        }
    }
    let trait_path = trait_path(span, Some(&h.alias), &h.event, state.clone());
    let kind = ItemKind::Impl(ImplDecl {
        span: whole,
        generics,
        trait_path: Some(trait_path),
        inherent: false,
        self_ty: state,
        items,
    });
    Item { span: whole, docs, attrs, vis: Vis::Private, kind }
}

/// `on tick(state: &mut Game) -> Flow { return sdl::tick(state) }`, or that of another of the three
/// events that run a program, beside `h`.
fn calls_the(h: &Handler, event: &str, fallible: bool) -> Item {
    let span = h.f.name.span;
    let state = h.state().cloned().unwrap_or(Type { span, kind: TypeKind::Error });
    let mut f = h.f.clone();
    f.name = Ident::new(span, event.to_owned());
    (f.params, f.ret, f.fallible) = (Vec::new(), None, fallible);
    (f.ret_ties, f.ret_in_span) = (Vec::new(), None);
    (f.kills, f.kills_span) = (Vec::new(), None);
    (f.sends, f.sends_span, f.lends, f.lends_span) = (Vec::new(), None, Vec::new(), None);
    let mut to = path(span, &h.alias.split("::").collect::<Vec<_>>());
    let mut last = one(
        span,
        match event {
            EVENT_START => LIBRARY_START,
            EVENT_TICK => LIBRARY_TICK,
            _ => LIBRARY_RUN,
        },
    );
    match event {
        EVENT_TICK => {
            let inner = Box::new(state);
            f.params.push(Param {
                span,
                name: Ident::new(span, "state".to_owned()),
                is_mut: false,
                ty: Type { span, kind: TypeKind::Ref { mutable: true, inner } },
                default: None,
                variadic: false,
                tie: None,
                into: None,
            });
            f.ret = Some(named_type(span, "Flow"));
        }
        EVENT_START => {
            last.generics.push(state.clone());
            f.ret = Some(state);
        }
        _ => {
            last.generics.push(state);
            f.ret = Some(named_type(span, "i32"));
        }
    }
    to.segments.push(last);
    only_calls(&mut f, to);
    Item { span, docs: Vec::new(), attrs: Vec::new(), vis: Vis::Private, kind: ItemKind::Fn(f) }
}

/// Whether some function of `item` names `events` as what a type parameter must have.
fn asks_for_events(item: &Item) -> bool {
    let asks = |g: &Generics| g.params.iter().any(|p| p.bounds.iter().any(is_events));
    let members = |ms: &[Member]| {
        ms.iter().any(|m| matches!(&m.kind, MemberKind::Fn(f) if asks(&f.generics)))
    };
    match &item.kind {
        ItemKind::Fn(f) => asks(&f.generics),
        ItemKind::Struct(s) => asks(&s.generics) || members(&s.members),
        ItemKind::Impl(i) => asks(&i.generics) || members(&i.items),
        _ => false,
    }
}

fn is_events(p: &Path) -> bool {
    matches!(p.segments.as_slice(), [s] if s.name.name == "events" && s.generics.is_empty())
}

/// `<T: events>`, where this library declares them: `T` is a program's state, which has them all.
fn spell_out(g: &mut Generics, asked: &Asks) {
    for p in &mut g.params {
        if !p.bounds.iter().any(is_events) {
            continue;
        }
        p.bounds.retain(|b| !is_events(b));
        ask_of(p, asked);
    }
}

/// What `item` is after this, in `out`.
fn lower(
    mut item: Item,
    (program, idle): (bool, bool),
    makes: bool,
    taken: &HashSet<String>,
    own: &Asks,
    all: &Asks,
    out: &mut Vec<Item>,
) {
    match &mut item.kind {
        ItemKind::Events(_) => return declares(item, out),
        ItemKind::Fn(f) if named(f).is_some() => {
            let Some((alias, event)) = named(f) else { return };
            if idle || state_in(f, makes).is_none() {
                return;
            }
            let h = Handler {
                module: ModuleId(0),
                file: FileId(0),
                alias: alias.to_owned(),
                of: ModuleId(0),
                event: event.to_owned(),
                makes,
                f: f.clone(),
            };
            out.push(handles(&h, Some(item), own));
            return;
        }
        ItemKind::Fn(f)
            if !f.generics.is_empty() && [EVENT_START, EVENT_TICK].contains(&&*f.name.name) =>
        {
            if idle {
                return;
            }
            // One in a program is a mistake, and is told so as what it is written as.
            if program {
                return out.push(item);
            }
            item.vis = Vis::Public;
            let by_name = f.name.name.trim_start_matches(EVENT).to_owned();
            f.name.name = match f.name.name == EVENT_START {
                true => LIBRARY_START.to_owned(),
                false => LIBRARY_TICK.to_owned(),
            };
            ask_for(&mut f.generics, all);
            may_change_all(f);
            if item.attrs.iter().all(|a| a.name.name != "main_thread") {
                item.attrs.extend(on_the_main_thread(f.name.span));
            }
            // What a library built on this one, with an `on tick` of its own, calls it by:
            // `sdl::tick(state)`. A function or an event by that name is what the name is of.
            if !taken.contains(&by_name) {
                let mut to = path(f.name.span, &[&f.name.name]);
                if f.name.name == LIBRARY_START {
                    let state = f.generics.params.first().map(|p| p.name.name.clone());
                    to.segments[0].generics.extend(state.map(|t| named_type(f.name.span, &t)));
                }
                let mut f = f.clone();
                f.name.name = by_name;
                only_calls(&mut f, to);
                out.push(Item {
                    span: f.name.span,
                    docs: item.docs.clone(),
                    attrs: on_the_main_thread(f.name.span),
                    vis: Vis::Public,
                    kind: ItemKind::Fn(f),
                });
            }
        }
        ItemKind::Fn(f) if f.name.name == EVENT_RUN => {
            if idle {
                return;
            }
            if program {
                return out.push(item);
            }
            f.name.name = LIBRARY_RUN.to_owned();
            ask_for(&mut f.generics, all);
            item.vis = Vis::Public;
            if item.attrs.iter().all(|a| a.name.name != "main_thread") {
                item.attrs.extend(on_the_main_thread(f.name.span));
            }
        }
        ItemKind::Fn(f) => spell_out(&mut f.generics, all),
        ItemKind::Struct(s) => {
            spell_out(&mut s.generics, all);
            spell_out_members(&mut s.members, all);
        }
        ItemKind::Impl(i) => {
            spell_out(&mut i.generics, all);
            spell_out_members(&mut i.items, all);
        }
        _ => {}
    }
    out.push(item);
}

fn spell_out_members(ms: &mut [Member], all: &Asks) {
    for m in ms {
        if let MemberKind::Fn(f) = &mut m.kind {
            spell_out(&mut f.generics, all);
        }
    }
}

/// `pub events<T> { … }`: for each event, its trait and the function the library calls.
fn declares(item: Item, out: &mut Vec<Item>) {
    let ItemKind::Events(e) = item.kind else { return };
    let [p] = e.generics.params.as_slice() else { return };
    let state = p.name.name.clone();
    for m in e.items {
        let MemberKind::Fn(mut f) = m.kind else { continue };
        let (span, event) = (f.name.span, f.name.name.clone());
        may_change_all(&mut f);
        // One that is lent the state to read may be called on any thread.
        let mark = match is_lent_to_read(&f) {
            true => m.attrs.iter().filter(|a| a.name.name == "main_thread").cloned().collect(),
            false => on_the_main_thread(span),
        };
        let mut calls = f.clone();
        let asked = trait_path(span, None, &event, named_type(span, &state));
        calls.generics = e.generics.clone();
        calls.generics.params[0].bounds.push(asked);
        only_calls(&mut calls, path(span, &[&state, &format!("{EVENT}{event}")]));
        out.push(Item {
            span: m.span,
            docs: m.docs.clone(),
            attrs: mark.clone(),
            vis: Vis::Private,
            kind: ItemKind::Fn(calls),
        });
        f.name.name = format!("{EVENT}{event}");
        let name = f.name.clone();
        let mut attrs = m.attrs;
        if attrs.iter().all(|a| a.name.name != "main_thread") {
            attrs.extend(mark);
        }
        let own = Member {
            span: m.span,
            docs: m.docs,
            attrs,
            vis: m.vis,
            kind: MemberKind::Fn(f),
            file: None,
        };
        let (generics, supertraits, items) = (e.generics.clone(), Vec::new(), vec![own]);
        out.push(Item {
            span: m.span,
            docs: Vec::new(),
            attrs: Vec::new(),
            vis: Vis::Public,
            kind: ItemKind::Trait(TraitDecl { span: m.span, name, generics, supertraits, items }),
        });
    }
}
