//! `dz api` (T-0061): the declarations a project can call, as signatures with their docs.
//!
//! `dz doc` is the prose; this is the code: `std`, the project's dependencies (an imported C
//! header as Dazzle sees it) and the project itself. Collected by
//! `dz_lsp::ide::api_modules`; this file is how a name is asked for and printed.

use std::process::ExitCode;

use dz_lsp::ide::{api_modules, ApiItem, ApiModule};
use serde_json::{json, Value};

use crate::project::Loaded;
use crate::words;

const USAGE: &str = "usage:
    dz api                       the modules, and how many declarations each has
    dz api <module>              each of its declarations, one to a line: `std`, `io`
    dz api <name>                one declaration whole: `File`, `File::open`, `rl::DrawText`
    dz api search <words>        the declarations whose name or comment says them

    --path <dir>                 the project to look from (default: here; without one, `std`)
    --format=json                the same, as JSON";

/// The most a search or an ambiguous name prints; more is a wall nobody reads.
const MOST: usize = 30;

pub fn api(args: &[String]) -> ExitCode {
    let mut words: Vec<&str> = Vec::new();
    let mut path = ".";
    let mut as_json = false;
    let mut rest = args.iter();
    while let Some(a) = rest.next() {
        match a.as_str() {
            "--format=json" => as_json = true,
            "--path" => match rest.next() {
                Some(p) => path = p,
                None => return usage("`--path` needs a folder"),
            },
            "--help" | "-h" => {
                println!("{USAGE}");
                return ExitCode::SUCCESS;
            }
            other if other.starts_with("--") => return usage(&format!("unknown option `{other}`")),
            other => words.push(other),
        }
    }
    let loaded = match Loaded::here_or_std(path) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("error: {e}");
            return ExitCode::FAILURE;
        }
    };
    loaded.note_errors();
    let mut modules = api_modules(&loaded.analysis);
    // The stand-in for no project is no module anyone asked about.
    modules.retain(|m| !(m.own && loaded.root.is_none()));
    let printer = Printer { loaded: &loaded, as_json };
    match words.as_slice() {
        [] => printer.index(&modules),
        ["search", rest @ ..] if !rest.is_empty() => printer.search(&modules, rest),
        [name] => printer.named(&modules, name),
        _ => usage("ask for one name, or `search` and words"),
    }
}

fn usage(what: &str) -> ExitCode {
    eprintln!("error: {what}\n\n{USAGE}");
    ExitCode::FAILURE
}

/// A declaration and the path that names it.
struct Found<'a> {
    path: String,
    item: &'a ApiItem,
}

/// Every declaration and every member, by its path.
fn all<'a>(modules: &'a [ApiModule]) -> Vec<Found<'a>> {
    let mut out = Vec::new();
    for m in modules {
        for item in &m.items {
            let path = format!("{}::{}", m.key, item.name);
            out.push(Found { path: path.clone(), item });
            for c in &item.members {
                out.push(Found { path: format!("{path}::{}", c.name), item: c });
            }
        }
    }
    out
}

/// Whether `path` is the one asked for: all of it, or its last segments. `File::open` and
/// `std::File::open` both name `std::File::open`, and `Inner::Thing` a C++ `ns::Inner::Thing`.
fn names(path: &str, asked: &str) -> bool {
    path == asked || path.strip_suffix(asked).is_some_and(|head| head.ends_with("::"))
}

/// What `m` holds in the module or namespace `asked` inside it: `io` or `std::io`.
fn inside<'a>(m: &'a ApiModule, asked: &'a str) -> impl Iterator<Item = &'a ApiItem> {
    let within = asked.strip_prefix(&format!("{}::", m.key)).unwrap_or(asked).to_owned();
    m.items.iter().filter(move |i| i.name.rsplit_once("::").is_some_and(|(of, _)| of == within))
}

/// The first sentence of a doc comment.
fn gist(docs: &str) -> String {
    let first: Vec<&str> = docs
        .lines()
        .map(str::trim)
        .take_while(|l| !l.is_empty() && !l.starts_with("```"))
        .collect();
    let joined = first.join(" ");
    // A C header's comment is often Doxygen, whose `@brief` says nothing here.
    let joined = joined.trim_start_matches("@brief ").trim_start_matches("\\brief ");
    match joined.find(". ") {
        Some(at) => joined[..=at].to_owned(),
        None => joined.to_owned(),
    }
}

/// What the header has and the import left out, with why, after what it brought: a name
/// that is not listed is otherwise a mystery (T-0015).
fn left_out(list: &[(String, String)]) {
    if list.is_empty() {
        return;
    }
    println!("\nleft out of the import:");
    for (name, why) in list {
        println!("    {name}  // {why}");
    }
}

/// A header on one line: an imported struct's spans several, its fields kept when they fit.
fn one_line(header: &str) -> String {
    let Some((first, _)) = header.split_once('\n') else { return header.to_owned() };
    let joined: Vec<&str> = header.lines().map(str::trim).collect();
    let joined = joined.join(" ");
    if joined.len() <= 100 {
        joined.replace(", }", " }")
    } else {
        format!("{first} … }}")
    }
}

struct Printer<'a> {
    loaded: &'a Loaded,
    as_json: bool,
}

impl Printer<'_> {
    fn index(&self, modules: &[ApiModule]) -> ExitCode {
        if self.as_json {
            let list: Vec<Value> = modules
                .iter()
                .map(|m| json!({"module": m.key, "own": m.own, "declarations": m.items.len()}))
                .collect();
            println!("{}", json!(list));
            return ExitCode::SUCCESS;
        }
        for m in modules {
            let what = if m.own {
                "this project"
            } else if m.foreign {
                "a C or C++ header"
            } else {
                "a dependency"
            };
            println!("{:<16} {:>4} declarations, {what}", m.key, m.items.len());
        }
        println!("\n{USAGE}");
        ExitCode::SUCCESS
    }

    fn named(&self, modules: &[ApiModule], asked: &str) -> ExitCode {
        if let Some(m) = modules.iter().find(|m| m.key == asked) {
            return self.module(m);
        }
        let all = all(modules);
        // A declaration of that name rather than the members that happen to share it.
        let mut found: Vec<&Found> = all.iter().filter(|f| f.path == asked).collect();
        if found.is_empty() {
            found = all.iter().filter(|f| names(&f.path, asked)).collect();
        }
        if found.iter().any(|f| !f.item.members.is_empty()) {
            // `List` is the type, not `List`'s constructors.
            let types: Vec<&Found> =
                found.iter().copied().filter(|f| !f.item.members.is_empty()).collect();
            found = types;
        }
        match found.as_slice() {
            // A module inside another, `io` of `std`, and a header's C++ namespace.
            [] if modules.iter().any(|m| inside(m, asked).next().is_some()) => {
                for m in modules.iter().filter(|m| inside(m, asked).next().is_some()) {
                    self.list(m, inside(m, asked).collect());
                }
                ExitCode::SUCCESS
            }
            [] => {
                eprintln!("error: nothing is called `{asked}`; try `dz api search {asked}`");
                ExitCode::FAILURE
            }
            _ if self.as_json => {
                let list: Vec<Value> = found.iter().map(|f| self.json(f, true)).collect();
                println!("{}", json!(list));
                ExitCode::SUCCESS
            }
            [one] => {
                self.whole(one);
                ExitCode::SUCCESS
            }
            several => {
                // Overloads and one name in several types: each with its own signature.
                for f in several.iter().take(MOST) {
                    self.brief(f);
                }
                if several.len() > MOST {
                    println!("… and {} more", several.len() - MOST);
                }
                ExitCode::SUCCESS
            }
        }
    }

    fn module(&self, m: &ApiModule) -> ExitCode {
        self.list(m, m.items.iter().collect());
        if !self.as_json {
            left_out(&m.left_out);
        }
        ExitCode::SUCCESS
    }

    /// Declarations of `m`, one to a line.
    fn list(&self, m: &ApiModule, items: Vec<&ApiItem>) {
        if self.as_json {
            let list: Vec<Value> = items
                .iter()
                .map(|item| {
                    let path = format!("{}::{}", m.key, item.name);
                    self.json(&Found { path, item }, false)
                })
                .collect();
            println!("{}", json!(list));
            return;
        }
        // All of one module inside it, or it whole.
        let of = match items.first().and_then(|i| i.name.rsplit_once("::")) {
            Some((of, _)) if items.len() < m.items.len() => format!("{}::{of}", m.key),
            _ => m.key.clone(),
        };
        println!(
            "{of}: {} declarations; `dz api {of}::<name>` shows one whole, with its members.\n",
            items.len()
        );
        for item in items {
            let gist = gist(&item.docs);
            let gist = if gist.is_empty() { gist } else { format!("  // {gist}") };
            // What is in a module inside this one says which.
            let inner = item.name.rsplit_once("::").map(|(of, _)| of.to_owned() + ": ");
            let inner = inner.filter(|_| of == m.key && !m.foreign).unwrap_or_default();
            println!("{inner}{}{gist}", one_line(&item.header));
        }
    }

    fn whole(&self, f: &Found) {
        match self.place(f.item) {
            Some((file, line)) => println!("{}   ({file}:{line})\n", f.path),
            None => println!("{}\n", f.path),
        }
        println!("{}", f.item.header);
        if !f.item.docs.is_empty() {
            println!("");
            for line in f.item.docs.lines() {
                println!("{}", format!("/// {line}").trim_end());
            }
        }
        if !f.item.traits.is_empty() {
            println!("\nimplements {}", f.item.traits.join(", "));
        }
        if !f.item.members.is_empty() {
            println!("");
            for c in &f.item.members {
                println!("    {}", c.header);
                let gist = gist(&c.docs);
                if !gist.is_empty() {
                    println!("        // {gist}");
                }
            }
        }
        left_out(&f.item.left_out);
    }

    fn brief(&self, f: &Found) {
        println!("{}\n    {}", f.path, one_line(&f.item.header));
        let gist = gist(&f.item.docs);
        if !gist.is_empty() {
            println!("    // {gist}");
        }
    }

    fn search(&self, modules: &[ApiModule], words: &[&str]) -> ExitCode {
        let spellings: Vec<Vec<String>> = words.iter().map(|w| words::spellings(w)).collect();
        // How well one word fits a declaration: its whole name, one of the name's words, part
        // of the name, the type it is in, then its signature or comment (T-0415).
        let fit = |f: &Found, spelt: &[String]| -> u32 {
            let name = f.item.name.to_lowercase();
            let parts = words::parts(&f.item.name);
            if spelt.contains(&name) {
                5
            } else if spelt.iter().any(|s| parts.contains(s)) {
                4
            } else if words::says(&name, spelt) {
                3
            } else if words::says(&f.path.to_lowercase(), spelt) {
                2
            } else if words::says(
                &format!("{} {}", f.item.header, f.item.docs).to_lowercase(),
                spelt,
            ) {
                1
            } else {
                0
            }
        };
        // A header's thousand constants come after `std` and the project's own when they
        // fit as well: `sin` is `Float::sin` before `GL_SINGLE` (T-0414).
        let foreign = |f: &Found| {
            let key = f.path.split("::").next().unwrap_or("");
            modules.iter().any(|m| m.foreign && m.key == key)
        };
        let mut found: Vec<(usize, u32, Found)> = all(modules)
            .into_iter()
            .filter_map(|f| {
                let fits: Vec<u32> = spellings.iter().map(|s| fit(&f, s)).collect();
                let has = fits.iter().filter(|&&n| n > 0).count();
                (has > 0).then(|| (has, fits.iter().sum(), f))
            })
            .collect();
        // Every word, when anything says them all. Otherwise the most of them first, then
        // the best fit: `seconds since instant` is `Instant::since`, then `as_secs`.
        let most = found.iter().map(|(has, _, _)| *has).max().unwrap_or(0);
        if most == words.len() {
            found.retain(|(has, _, _)| *has == most);
        }
        found.sort_by_key(|(has, fit, f)| {
            let depth = f.path.matches("::").count();
            (std::cmp::Reverse(*has), std::cmp::Reverse(*fit), foreign(f), depth)
        });
        if self.as_json {
            let list: Vec<Value> =
                found.iter().take(MOST).map(|(_, _, f)| self.json(f, false)).collect();
            println!("{}", json!(list));
            return ExitCode::SUCCESS;
        }
        if found.is_empty() {
            println!("nothing says any of those words; `dz doc search` reads the documents");
            return ExitCode::SUCCESS;
        }
        if most < words.len() {
            println!(
                "nothing says all {} of those words; these say {most}, then fewer:\n",
                words.len()
            );
        }
        for (_, _, f) in found.iter().take(MOST) {
            self.brief(f);
        }
        if found.len() > MOST {
            println!("… and {} more; add a word", found.len() - MOST);
        }
        ExitCode::SUCCESS
    }

    /// The file and line a declaration is written at, as a person would name them.
    fn place(&self, item: &ApiItem) -> Option<(String, u32)> {
        let (file, span) = item.at?;
        let source = self.loaded.analysis.map.get(file);
        let line = source.location(span.start as usize).line;
        Some((self.loaded.shown(source.path()), line))
    }

    fn json(&self, f: &Found, members: bool) -> Value {
        let place = self.place(f.item);
        let mut out = json!({
            "path": f.path,
            "signature": f.item.header,
            "docs": f.item.docs,
            "file": place.as_ref().map(|p| &p.0),
            "line": place.as_ref().map(|p| p.1),
        });
        if members {
            out["implements"] = json!(f.item.traits);
            out["members"] = f
                .item
                .members
                .iter()
                .map(|c| {
                    let path = format!("{}::{}", f.path, c.name);
                    self.json(&Found { path, item: c }, false)
                })
                .collect();
        }
        out
    }
}
