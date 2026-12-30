//! A library's events (spec §3.1, D-0282): `pub events<T> { … }` in the library, and `on
//! sdl::frame(game: &mut Game) -> Flow { … }` in the program that uses it.
//!
//! An event is a trait of one function, its handler the implementation of it for the program's
//! state, and what the library calls a function that asks the state for it. They are written here
//! as exactly that, before names are resolved, so every rule after this is the one traits have, and
//! nothing after it knows of events but by their names, `on frame`, which no code can write.
//! Which library's `on tick` runs the program is settled here too, since it follows from
//! whose events are handled: the program is given an `on tick` that calls it.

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
}

/// A library's events, in the order they are declared, and what else says how it is used.
#[derive(Default)]
struct Library {
    events: Vec<Declared>,
    /// Whether there is an `events` block, with something in it or not.
    block: Option<(FileId, Span)>,
    /// The module whose `on tick` it brings: its own or, for one built on another library, that
    /// one's.
    ticks: Option<ModuleId>,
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
    f: FnDecl,
}

/// An event as a type parameter's bound: its library's name where it is written, and its own.
type Asked = (Option<String>, String);

/// The modules a program's own events reach: each with the handlers it has.
type Handlers = BTreeMap<ModuleId, Vec<Handler>>;

/// Writes every event out as what it is, in place.
pub fn write_events(
    ws: &Workspace,
    files: &mut HashMap<ModuleId, Vec<ParsedFile>>,
    diags: &mut Diagnostics,
) {
    let is = |i: &Item| match &i.kind {
        ItemKind::Events(_) => true,
        ItemKind::Fn(f) => f.name.name == EVENT_TICK || named(f).is_some(),
        _ => false,
    };
    if !files.values().flatten().any(|pf| pf.ast.items.iter().any(is)) {
        return;
    }
    let mut libraries = libraries(ws, files, diags);
    let handlers = handlers(ws, files, &libraries, diags);
    let played = played(ws.root, &handlers);
    let mut added: HashMap<(ModuleId, FileId), Vec<Item>> = HashMap::new();
    said_twice(running(ws.root, &handlers, &played), diags);
    left_out(&libraries, running(ws.root, &handlers, &played), &mut added, diags);
    // The libraries first, since one built on another is given its `on tick`, and the program last.
    let plays = |m: ModuleId| m == ws.root || played.contains(&m);
    for m in in_order(ws, &handlers).into_iter().filter(|m| plays(*m)) {
        forward(files, &mut libraries, &handlers, m, &mut added, diags);
    }
    for (module, parsed) in files.iter_mut() {
        let own: Vec<Asked> = names_of(&libraries, *module, None).collect();
        let all = all_asked(&libraries, &handlers, *module, &own);
        // A library that handles another's events, used for its functions alone, handles none:
        // its handlers would be second ones, and its `on tick` has nobody's to call.
        let idle = !plays(*module) && handlers.contains_key(module);
        for pf in parsed {
            let more = added.remove(&(*module, pf.file)).unwrap_or_default();
            let asks = !all.is_empty() && pf.ast.items.iter().any(asks_for_events);
            if more.is_empty() && !asks && !pf.ast.items.iter().any(is) {
                continue;
            }
            let ast = Arc::make_mut(&mut pf.ast);
            let mut out = Vec::new();
            for item in std::mem::take(&mut ast.items).into_iter().chain(more) {
                lower(item, idle, &own, &all, &mut out);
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

/// `sdl::frame` of `on sdl::frame`.
fn named(f: &FnDecl) -> Option<(&str, &str)> {
    f.name.name.strip_prefix(EVENT)?.rsplit_once("::")
}

fn bad(file: FileId, at: Span, message: String, label: &str, help: String) -> Diagnostic {
    Diagnostic::error(codes::BAD_EVENT, message).at(file, at, label).with_help(help)
}

/// The type an event is lent to change, `Game` of `game: &mut Game`.
fn state_of(f: &FnDecl) -> Option<&Type> {
    match &f.params.first()?.ty.kind {
        TypeKind::Ref { mutable: true, inner } => Some(inner),
        _ => None,
    }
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
                    ItemKind::Fn(f) if f.name.name == EVENT_TICK => l.ticks = Some(m.id),
                    _ => {}
                }
                if let Some(n) = crate::top_name(item) {
                    l.names.insert(n.to_owned());
                }
            }
        }
        if l.block.is_some() || l.ticks.is_some() {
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
    for m in &e.items {
        let MemberKind::Fn(f) = &m.kind else { continue };
        if f.name.name.is_empty() {
            continue;
        }
        let lent = state_of(f).is_some_and(|t| type_str(t) == state);
        if !lent || !f.generics.is_empty() || f.self_param.is_some() {
            let help = format!(
                "write `{}(state: &mut {state}, …)`: what it is lent first is what the program's \
                 `on start` made (spec §3.1)",
                f.name.name
            );
            let message = format!("`{}` does not take the program's state first", f.name.name);
            diags.push(bad(file, f.name.span, message, "whose event is it?", help));
        }
        // Declared all the same, so what handles it is not told that it is none.
        l.events.push(Declared { file, f: f.clone(), state: state.clone() });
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
    diags: &mut Diagnostics,
) -> Handlers {
    let mut out = Handlers::new();
    let starts = declares_fn(files, ws.root, EVENT_START);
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
                if !names().any(|n| n == event) {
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
                // The module at the root is a library where it is checked by itself.
                let in_program = m.id == ws.root && (starts || f.generics.is_empty());
                let Some(state) = state_of(f) else {
                    let t = if in_program { "Game" } else { "T" };
                    refuse(
                        format!("`on {alias}::{event}` does not take the program's state first"),
                        "it is lent what `on start` made",
                        format!("write `on {alias}::{event}(state: &mut {t}, …)` (spec §3.1)"),
                    );
                    continue;
                };
                if !in_program && f.generics.is_empty() {
                    refuse(
                        format!("a library does not know the program is a `{}`", type_str(state)),
                        "for one type only",
                        format!(
                            "write `on {alias}::{event}<T>(state: &mut T, …)`: `T` is the state of \
                             the program that uses the library (spec §3.1)"
                        ),
                    );
                    continue;
                }
                if in_program && !f.generics.is_empty() {
                    refuse(
                        format!("`on {alias}::{event}` has no type parameters"),
                        "a program has one state",
                        "name the type `on start` gives back (spec §3.1)".to_owned(),
                    );
                    continue;
                }
                out.entry(m.id).or_default().push(Handler {
                    module: m.id,
                    file: pf.file,
                    alias: alias.to_owned(),
                    of,
                    event: event.to_owned(),
                    f: f.clone(),
                });
            }
        }
    }
    out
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
    added: &mut HashMap<(ModuleId, FileId), Vec<Item>>,
    diags: &mut Diagnostics,
) {
    // Each library's first handler, which what is missing is told at and written beside.
    let mut first: BTreeMap<ModuleId, &Handler> = BTreeMap::new();
    let mut handled = HashSet::new();
    for h in running {
        first.entry(h.of).or_insert(h);
        handled.insert((h.of, h.event.as_str()));
    }
    for (of, h) in first {
        let Some(l) = libraries.get(&of) else { continue };
        for e in &l.events {
            let name = e.f.name.name.as_str();
            if handled.contains(&(of, name)) {
                continue;
            }
            let Some(state) = state_of(&h.f) else { continue };
            if e.f.body.is_none() {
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
            added.entry((h.module, h.file)).or_default().push(handles(&handler, None, &[]));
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

/// Gives `m`, which has no `on tick`, one that calls the library's whose events it handles.
fn forward(
    files: &HashMap<ModuleId, Vec<ParsedFile>>,
    libraries: &mut HashMap<ModuleId, Library>,
    handlers: &Handlers,
    m: ModuleId,
    added: &mut HashMap<(ModuleId, FileId), Vec<Item>>,
    diags: &mut Diagnostics,
) {
    let has_tick = declares_fn(files, m, EVENT_TICK);
    let Some(hs) = handlers.get(&m).filter(|_| !has_tick) else { return };
    let mut first: Vec<&Handler> = Vec::new();
    for h in hs {
        if !first.iter().any(|f| f.of == h.of) {
            first.push(h);
        }
    }
    let in_program = hs[0].f.generics.is_empty();
    let state = |h: &Handler| state_of(&h.f).map(type_str).unwrap_or_default();
    // Each `on tick` once, by any library that brings it, and without one that another of them
    // is built on and calls.
    let mut bring: Vec<(&Handler, ModuleId)> = Vec::new();
    for h in first.iter().copied() {
        let Some(whose) = libraries.get(&h.of).and_then(|l| l.ticks) else { continue };
        if !bring.iter().any(|(_, w)| *w == whose) {
            bring.push((h, whose));
        }
    }
    let all: Vec<ModuleId> = bring.iter().map(|(_, w)| *w).collect();
    bring.retain(|(_, w)| !all.iter().any(|o| o != w && played(*o, handlers).contains(w)));
    match bring.as_slice() {
        [(h, whose)] => {
            if !in_program {
                libraries.entry(m).or_default().ticks = Some(*whose);
            }
            added.entry((m, h.file)).or_default().push(calls_the_tick_of(h));
        }
        [] if in_program => {
            let h = first[0];
            let help = format!(
                "`{0}` has no `on tick` of its own, so write the program's, `on tick(state: &mut \
                 {1}) -> Flow {{ … }}`, and call what makes `{0}` go on from it (spec §3.1)",
                h.alias,
                state(h)
            );
            let message = format!("nothing calls `on {}::{}`", h.alias, h.event);
            diags.push(bad(h.file, h.f.name.span, message, "it waits for a tick", help));
        }
        [] => {}
        [(h, _), (other, _), ..] => {
            let generics = if in_program { "" } else { "<T>" };
            let help = format!(
                "write the one there is, which calls each in the order you want:\n\n    \
                 on tick{generics}(state: &mut {}) -> Flow {{\n        if {}::tick(state) == .Stop \
                 {{\n            return .Stop\n        }}\n        return {}::tick(state)\n    }}\n\n\
                 Where both wait, for the screen or for a line, each waits for the other (spec §3.1)",
                state(h),
                h.alias,
                other.alias
            );
            let message = format!("`{}` and `{}` both bring an `on tick`", h.alias, other.alias);
            diags.push(
                bad(other.file, other.f.name.span, message, "and the other's", help)
                    .with_secondary(h.file, h.f.name.span, "one library's event"),
            );
        }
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

/// Each of the type parameters a program's state, with the events `asked`.
fn ask_for(generics: &mut Generics, asked: &[Asked]) {
    for p in &mut generics.params {
        let (span, name) = (p.name.span, p.name.name.clone());
        let bound =
            |(alias, e): &Asked| trait_path(span, alias.as_deref(), e, named_type(span, &name));
        p.bounds.extend(asked.iter().map(bound));
    }
}

/// The implementation that `h` is, with `body`, its function, or with what the event does by itself.
fn handles(h: &Handler, body: Option<Item>, own: &[Asked]) -> Item {
    let span = h.f.name.span;
    let state = state_of(&h.f).cloned().unwrap_or(Type { span, kind: TypeKind::Error });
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

/// `on tick(state: &mut Game) -> Flow { return sdl::tick(state) }`, beside `h`.
fn calls_the_tick_of(h: &Handler) -> Item {
    let span = h.f.name.span;
    let mut f = h.f.clone();
    f.name = Ident::new(span, EVENT_TICK.to_owned());
    f.params.truncate(1);
    f.ret = Some(named_type(span, "Flow"));
    (f.fallible, f.ret_ties, f.ret_in_span) = (false, Vec::new(), None);
    (f.kills, f.kills_span) = (Vec::new(), None);
    (f.sends, f.sends_span, f.lends, f.lends_span) = (Vec::new(), None, Vec::new(), None);
    let mut to: Vec<&str> = h.alias.split("::").collect();
    to.push("tick");
    only_calls(&mut f, path(span, &to));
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
fn spell_out(g: &mut Generics, asked: &[Asked]) {
    for p in &mut g.params {
        if !p.bounds.iter().any(is_events) {
            continue;
        }
        p.bounds.retain(|b| !is_events(b));
        let (span, name) = (p.name.span, p.name.name.clone());
        let bound =
            |(alias, e): &Asked| trait_path(span, alias.as_deref(), e, named_type(span, &name));
        p.bounds.extend(asked.iter().map(bound));
    }
}

/// What `item` is after this, in `out`.
fn lower(mut item: Item, idle: bool, own: &[Asked], all: &[Asked], out: &mut Vec<Item>) {
    match &mut item.kind {
        ItemKind::Events(_) => return declares(item, out),
        ItemKind::Fn(f) if named(f).is_some() => {
            let Some((alias, event)) = named(f) else { return };
            if idle || state_of(f).is_none() {
                return;
            }
            let h = Handler {
                module: ModuleId(0),
                file: FileId(0),
                alias: alias.to_owned(),
                of: ModuleId(0),
                event: event.to_owned(),
                f: f.clone(),
            };
            out.push(handles(&h, Some(item), own));
            return;
        }
        ItemKind::Fn(f) if f.name.name == EVENT_TICK && !f.generics.is_empty() => {
            if idle {
                return;
            }
            ask_for(&mut f.generics, all);
            may_change_all(f);
            if item.attrs.iter().all(|a| a.name.name != "main_thread") {
                item.attrs.extend(on_the_main_thread(f.name.span));
            }
            // What the program's own `on tick` calls it by, `sdl::tick(game)`.
            let mut by_name = f.clone();
            by_name.name.name = "tick".to_owned();
            only_calls(&mut by_name, path(f.name.span, &[EVENT_TICK]));
            out.push(Item {
                span: f.name.span,
                docs: item.docs.clone(),
                attrs: on_the_main_thread(f.name.span),
                vis: Vis::Public,
                kind: ItemKind::Fn(by_name),
            });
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

fn spell_out_members(ms: &mut [Member], all: &[Asked]) {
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
        let mut calls = f.clone();
        let asked = trait_path(span, None, &event, named_type(span, &state));
        calls.generics = e.generics.clone();
        calls.generics.params[0].bounds.push(asked);
        only_calls(&mut calls, path(span, &[&state, &format!("{EVENT}{event}")]));
        out.push(Item {
            span: m.span,
            docs: m.docs.clone(),
            attrs: on_the_main_thread(span),
            vis: Vis::Private,
            kind: ItemKind::Fn(calls),
        });
        f.name.name = format!("{EVENT}{event}");
        let name = f.name.clone();
        let mut attrs = m.attrs;
        if attrs.iter().all(|a| a.name.name != "main_thread") {
            attrs.extend(on_the_main_thread(span));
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
