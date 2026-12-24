//! `[cpp]` and its libraries (spec §15.1).

use super::*;

impl<'a> Loader<'a> {
    /// `namespaces = ["ImGui", "b2::detail"]` on the `cpp` dependency `dep` (spec §15.2):
    /// each a path of identifiers. Whether the header has it is name resolution's to say.
    pub(super) fn lifted_namespaces(
        &mut self,
        file: FileId,
        dep: &str,
        value: &Value,
    ) -> Vec<LiftedNamespace> {
        let Value::Array(items, _) = value else {
            self.type_error(
                file,
                value,
                &format!("dependencies.{dep}.namespaces"),
                "an array of C++ namespaces",
            );
            return Vec::new();
        };
        let ident = |s: &str| {
            s.chars().next().is_some_and(|c| c.is_alphabetic() || c == '_')
                && s.chars().all(|c| c.is_alphanumeric() || c == '_')
        };
        let mut out = Vec::new();
        for item in items {
            let Value::Str(text, span) = item else {
                self.type_error(
                    file,
                    item,
                    &format!("dependencies.{dep}.namespaces entry"),
                    "a string",
                );
                continue;
            };
            let path: Vec<String> = text.split("::").map(str::to_owned).collect();
            if !path.iter().all(|s| ident(s)) {
                self.diags.push(
                    Diagnostic::error(
                        codes::MANIFEST_BAD_VALUE,
                        format!("`{text}` is not a C++ namespace"),
                    )
                    .at(file, *span, "expected a namespace, `Name` or `Outer::Inner`")
                    .with_help("for example `namespaces = [\"ImGui\"]` (spec §15.2)"),
                );
                continue;
            }
            out.push(LiftedNamespace { path, span: *span, dep: dep.to_owned() });
        }
        out
    }

    /// `[cpp]`, `[cpp.target.<os>]`, `[cpp.libs.<name>]` and `[cpp.libs.<name>.target.<os>]`
    /// (spec §15.1). A target section adds to its base table and only the host's is kept,
    /// but every section is checked, so a recipe that is wrong for another platform says so
    /// on this one too, but for its folders, which that platform's build may make (T-1095).
    pub(super) fn cpp_config(
        &mut self,
        file: FileId,
        doc: &Document,
        root_dir: &Path,
    ) -> CppConfig {
        const MODULE_KEYS: &[&str] =
            &["include_dirs", "defines", "lib_dirs", "link_libs", "frameworks"];
        const LIB_KEYS: &[&str] = &[
            "git",
            "version",
            "rev",
            "root",
            "sources",
            "header",
            "include_dirs",
            "defines",
            "lib_dirs",
            "link_libs",
            "frameworks",
            "language",
            "flags",
            "import",
            "keeps",
            "thread_safe",
            "frees",
            "spans",
            "same_thread",
            "static_text",
            "owns",
            "send",
            "tags",
            "rename",
            "cmake",
            "options",
            "uses",
        ];
        const LIB_TARGET_KEYS: &[&str] = &[
            "options",
            "sources",
            "include_dirs",
            "defines",
            "lib_dirs",
            "link_libs",
            "frameworks",
            "language",
            "flags",
            "import",
            // What is vouched for of the functions this target's headers declare (T-1098).
            "keeps",
            "thread_safe",
            "frees",
            "spans",
            "same_thread",
            "static_text",
            "owns",
            "send",
            "tags",
            "rename",
        ];
        const MANIFEST_DIR: &str = "the directory holding dazzle.toml";
        const LIB_ROOT: &str = "the library's `root`, or the manifest's directory without one";

        let host = self.target.os();

        // A library's `root` is needed before any of its paths can be resolved, and nothing
        // stops its target sections coming first, so roots are read in a pass of their own.
        let mut roots: HashMap<String, PathBuf> = HashMap::new();
        // Recipes whose git source could not be had: reported once at the URL, and their
        // paths not resolved, which would only report every one of them missing.
        let mut unfetched: HashSet<String> = HashSet::new();
        for table in &doc.tables {
            let parts: Vec<&str> = table.name.split('.').collect();
            if let ["cpp", "libs", name] = parts[..] {
                // `git = "https://…"`: the paths are the fetched tree's, `root` within it
                // (spec §15.1, T-0077).
                let (base, base_desc) = match table.entry("git") {
                    None => {
                        if let Some(f) =
                            table.entries.iter().find(|f| f.key == "version" || f.key == "rev")
                        {
                            self.diags.push(
                                Diagnostic::error(
                                    codes::MANIFEST_BAD_VALUE,
                                    format!("`{}` pins a git source, and `[{}]` has no `git`", f.key, table.name),
                                )
                                .at(file, f.key_span, "nothing to pin")
                                .with_help("a library fetched with git says where from: `git = \"https://…\"` (spec §15.1)"),
                            );
                        }
                        (root_dir.to_path_buf(), MANIFEST_DIR)
                    }
                    Some(entry) => {
                        let Value::Str(url, url_span) = &entry.value else {
                            self.type_error(
                                file,
                                &entry.value,
                                &format!("{}.git", table.name),
                                "a string",
                            );
                            unfetched.insert(name.to_owned());
                            continue;
                        };
                        let what = format!("`[{}]`", table.name);
                        let checkout = self
                            .git_pin(file, &what, table.header_span, &table.entries)
                            .and_then(|pin| self.git_checkout(file, url, *url_span, &pin));
                        match checkout {
                            Some(dir) => (dir, "the root of the fetched repository"),
                            None => {
                                unfetched.insert(name.to_owned());
                                continue;
                            }
                        }
                    }
                };
                let root = match table.get("root") {
                    None => base,
                    Some(Value::Str(r, span)) => {
                        let p = normalize(&base.join(r));
                        if self.recipe_stays_in_checkout(file, r, *span, &base) && !p.is_dir() {
                            self.missing_dir(file, r, *span, base_desc);
                        }
                        p
                    }
                    Some(other) => {
                        self.type_error(file, other, &format!("{}.root", table.name), "a string");
                        base
                    }
                };
                roots.insert(name.to_owned(), root);
            }
        }

        let mut module = Lists::default();
        let mut instantiate: Vec<(String, String)> = Vec::new();
        let mut libs: Vec<(String, Span, Lists)> = Vec::new();
        // A target's table adds to its base table, or says otherwise, wherever it is written:
        // the bases are read first.
        let of_target = |t: &&Table| {
            let parts: Vec<&str> = t.name.split('.').collect();
            matches!(parts[..], ["cpp", "target", _] | ["cpp", "libs", _, "target", _])
        };
        let bases = doc.tables.iter().filter(|t| !of_target(t));
        for table in bases.chain(doc.tables.iter().filter(of_target)) {
            let parts: Vec<&str> = table.name.split('.').collect();
            match parts[..] {
                ["cpp"] => {
                    self.cpp_section(file, table, root_dir, MANIFEST_DIR, MODULE_KEYS, &mut module)
                }
                ["cpp", "target", os] => {
                    let applies = self.check_target(file, table, os) && os == host;
                    let mut elsewhere = Lists { elsewhere: true, ..Lists::default() };
                    let out = if applies { &mut module } else { &mut elsewhere };
                    self.cpp_section(file, table, root_dir, MANIFEST_DIR, MODULE_KEYS, out);
                }
                ["cpp", "libs"] if table.entries.is_empty() => {}
                ["cpp", "libs", name] | ["cpp", "libs", name, "target", _] => {
                    let base = roots.get(name).cloned().unwrap_or_else(|| root_dir.to_path_buf());
                    let idx = match libs.iter().position(|(n, ..)| n == name) {
                        Some(i) => i,
                        None => {
                            libs.push((name.to_owned(), table.header_span, Lists::default()));
                            libs.len() - 1
                        }
                    };
                    // Still a recipe, so a `cpp = "…"` naming it is not also an error.
                    if unfetched.contains(name) {
                        continue;
                    }
                    if let ["cpp", "libs", _, "target", os] = parts[..] {
                        let applies = self.check_target(file, table, os) && os == host;
                        let mut elsewhere = Lists { elsewhere: true, ..Lists::default() };
                        let out = if applies { &mut libs[idx].2 } else { &mut elsewhere };
                        self.cpp_section(file, table, &base, LIB_ROOT, LIB_TARGET_KEYS, out);
                        if !elsewhere.import.is_empty() {
                            libs[idx].2.imports_for.push(os.to_owned());
                        }
                    } else {
                        libs[idx].1 = table.header_span;
                        self.cpp_section(file, table, &base, LIB_ROOT, LIB_KEYS, &mut libs[idx].2);
                    }
                }
                // `"JPH::Array<BodyID>" = "BodyIDs"`: the instantiations this project wants,
                // each imported as an ordinary concrete type (spec §15.4). A template of
                // C++'s standard library is not one: its types do not cross (D-0147).
                ["cpp", "instantiate"] => {
                    for entry in &table.entries {
                        let key = entry.key.trim().trim_start_matches("::");
                        match &entry.value {
                            _ if key.starts_with("std::") => self.diags.push(
                                Diagnostic::error(
                                    codes::INSTANTIATE_STD,
                                    format!(
                                        "`{}` is from C++'s standard library, which is not \
                                         imported",
                                        entry.key
                                    ),
                                )
                                .at(file, entry.key_span, "a standard library type")
                                .with_help(
                                    "C++'s standard library does not cross into Dazzle (spec \
                                     §15.4, D-0147): reach what uses it through a C++ file of \
                                     your own in the recipe's `sources`, whose header holds \
                                     plain functions, views and handles (spec §15.6). A \
                                     library's own templates are instantiated as before",
                                ),
                            ),
                            Value::Str(name, _) => {
                                instantiate.push((entry.key.clone(), name.clone()))
                            }
                            other => self.type_error(
                                file,
                                other,
                                &format!("{}.{}", table.name, entry.key),
                                "a string naming the Dazzle type to import it as",
                            ),
                        }
                    }
                }
                ["cpp", ..] => self.diags.push(
                    Diagnostic::error(
                        codes::MANIFEST_BAD_VALUE,
                        format!("unknown table `[{}]`", table.name),
                    )
                    .at(file, table.header_span, "not a table dazzle.toml has")
                    .with_help(
                        "the C++ tables are `[cpp]`, `[cpp.target.<os>]`, `[cpp.libs.<name>]` \
                         and `[cpp.libs.<name>.target.<os>]` (spec §15.1)",
                    ),
                ),
                _ => {}
            }
        }

        for (_, _, l) in &libs {
            self.imports_stay_in_checkout(file, l, &module);
        }
        // A CMake build says how to compile the library, so a key that says it too would be
        // either ignored or at war with it (spec §15.1).
        for (_, _, l) in libs.iter().filter(|(_, _, l)| l.cmake.is_some()) {
            for (key, span) in &l.compile_keys {
                self.diags.push(
                    Diagnostic::error(
                        codes::MANIFEST_BAD_VALUE,
                        format!("`{key}` cannot be used with `cmake`"),
                    )
                    .at(file, *span, "the library's CMake build decides this")
                    .with_help(
                        "a recipe with `cmake` takes its headers and its link line from what \
                         the build installs; set the build's own settings with `options` \
                         (spec §15.1)",
                    ),
                );
            }
        }
        // `uses` names another recipe, whose headers this one is built against (spec
        // §15.1). One this manifest does not have may be a dependency's, which is known only
        // once every manifest is read: `check_uses`.
        for (name, _, l) in &libs {
            for (used, span) in &l.uses {
                let (message, label) = if used == name {
                    (format!("`[cpp.libs.{name}]` cannot use itself"), "its own name")
                } else {
                    continue;
                };
                self.diags.push(
                    Diagnostic::error(codes::MANIFEST_BAD_VALUE, message)
                        .at(file, *span, label)
                        .with_help(
                        "`uses` names another `[cpp.libs.…]` of this dazzle.toml whose headers \
                         this library's sources include (spec §15.1)",
                    ),
                );
            }
        }
        for (name, name_span, _) in
            libs.iter().filter(|(_, _, l)| l.cmake.is_none() && !l.options.is_empty())
        {
            self.diags.push(
                Diagnostic::error(
                    codes::MANIFEST_BAD_VALUE,
                    format!("`options` in `[cpp.libs.{name}]` needs `cmake`"),
                )
                .at(file, *name_span, "this recipe is built from its sources")
                .with_help(
                    "`options` are a CMake build's settings; a recipe built from `sources` \
                     takes `defines` instead (spec §15.1)",
                ),
            );
        }

        CppConfig {
            include_dirs: module.include_dirs,
            defines: module.defines,
            lib_dirs: module.lib_dirs,
            link_libs: module.link_libs,
            frameworks: module.frameworks,
            instantiate,
            libs: libs
                .into_iter()
                .map(|(name, name_span, l)| CppLib {
                    name,
                    name_span,
                    sources: l.sources,
                    headers: l.headers,
                    include_dirs: l.include_dirs,
                    defines: l.defines,
                    lib_dirs: l.lib_dirs,
                    link_libs: l.link_libs,
                    frameworks: l.frameworks,
                    // After `language`, so that a project's own flags may say otherwise.
                    flags: l
                        .language
                        .into_iter()
                        .flat_map(|x| ["-x".to_owned(), x])
                        .chain(l.flags)
                        .collect(),
                    import: l.import,
                    imports_for: l.imports_for,
                    keeps: l.keeps,
                    thread_safe: l.thread_safe,
                    frees: l.frees,
                    spans: l.spans,
                    same_thread: l.same_thread,
                    static_text: l.static_text,
                    owns: l.owns,
                    send: l.send,
                    tags: l.tags,
                    rename: l.rename,
                    uses: l.uses,
                    // Where it builds is the root project's to say, so it is placed when the
                    // whole workspace has been read (`place_cmake_builds`).
                    cmake: l.cmake.map(|source| CmakeBuild {
                        source,
                        options: l.options,
                        dir: PathBuf::new(),
                        config: "Debug",
                        installed: false,
                    }),
                    shared_defines: Vec::new(),
                    link_flags: Vec::new(),
                })
                .collect(),
        }
    }

    /// `tags`: a table of tags, each with a table of the members its values say are there. One
    /// target's entry for a tag replaces the base table's, since the values may be its own.
    fn tags_key(&mut self, file: FileId, table: &Table, value: &Value, out: &mut Lists) {
        let shape = "a table of tags, `{ \"SDL_Event.type\" = { key = \"SDL_EVENT_KEY_DOWN\" } }`";
        let Value::InlineTable(tags, _) = value else {
            self.type_error(file, value, &format!("{}.tags", table.name), shape);
            return;
        };
        for tag in tags {
            let of = format!("{}.tags.{}", table.name, tag.key);
            let Value::InlineTable(entries, _) = &tag.value else {
                self.type_error(file, &tag.value, &of, "a table of members and the values of each");
                continue;
            };
            let mut members = Vec::new();
            for m in entries {
                let given: &[Value] = match &m.value {
                    Value::Array(items, _) => items,
                    one => std::slice::from_ref(one),
                };
                let mut values = Vec::new();
                for v in given {
                    match v {
                        Value::Str(name, span) => {
                            values.push((TagValue::Name(name.clone()), *span))
                        }
                        Value::Int(n, span) => values.push((TagValue::Int(*n), *span)),
                        other => self.type_error(
                            file,
                            other,
                            &format!("{of}.{}", m.key),
                            "a constant of the header's, an integer, or a list of them",
                        ),
                    }
                }
                if given.is_empty() {
                    self.type_error(
                        file,
                        &m.value,
                        &format!("{of}.{}", m.key),
                        "at least one value: a member no value has is not named",
                    );
                    continue;
                }
                members.push(TagKeyMember { path: m.key.clone(), span: m.key_span, values });
            }
            out.tags.retain(|t| t.path != tag.key);
            out.tags.push(TagKey { path: tag.key.clone(), span: tag.key_span, members });
        }
    }

    /// One C++ table's entries, every one of them a list of strings.
    fn cpp_section(
        &mut self,
        file: FileId,
        table: &Table,
        base: &Path,
        base_desc: &str,
        allowed: &[&str],
        out: &mut Lists,
    ) {
        for entry in &table.entries {
            let key = entry.key.as_str();
            if !allowed.contains(&key) {
                let list = allowed.iter().map(|k| format!("`{k}`")).collect::<Vec<_>>().join(", ");
                let d = unknown_key(file, entry, &table.name)
                    .with_help(format!("the keys here are {list} (spec §15.1)"));
                self.diags.push(match dz_diag::closest(key, allowed.iter().copied()) {
                    Some(near) => d.did_you_mean(&near),
                    None => d,
                });
                continue;
            }
            if matches!(
                key,
                "root"
                    | "sources"
                    | "header"
                    | "include_dirs"
                    | "defines"
                    | "lib_dirs"
                    | "language"
                    | "flags"
            ) {
                out.compile_keys.push((key.to_owned(), entry.key_span));
            }
            // Where the source comes from: read in a pass of its own, before any path is
            // resolved. A new `version` changes `root`, so it needs no compile key of its own.
            if matches!(key, "root" | "git" | "version" | "rev") {
                continue;
            }
            // `language = "objective-c"`: what the sources are written in, where their names
            // do not say (spec §15.1, T-0957).
            if key == "language" {
                match &entry.value {
                    Value::Str(s, _) if LANGUAGES.contains(&s.as_str()) => {
                        out.language = Some(s.clone())
                    }
                    other => {
                        self.enum_error(file, other, &format!("{}.{key}", table.name), LANGUAGES)
                    }
                }
                continue;
            }
            if key == "flags" && !self.flags_are_its_own(file, entry) {
                continue;
            }
            // `cmake = "vendor/SDL"`: a library built by its own CMake (spec §15.1, D-0090).
            if key == "cmake" {
                match &entry.value {
                    Value::Str(s, span) => {
                        let dir = normalize(&base.join(s));
                        if self.recipe_stays_in_checkout(file, s, *span, base)
                            && !dir.join("CMakeLists.txt").is_file()
                        {
                            self.diags.push(
                                Diagnostic::error(
                                    codes::MANIFEST_BAD_VALUE,
                                    format!("`{s}` has no CMakeLists.txt"),
                                )
                                .at(file, *span, "no CMake project here")
                                .with_help(format!(
                                    "name the folder holding the library's CMakeLists.txt, \
                                     relative to {base_desc}"
                                )),
                            );
                        }
                        out.cmake = Some(dir);
                    }
                    other => self.type_error(
                        file,
                        other,
                        &format!("{}.{key}", table.name),
                        "a string naming the folder with the library's CMakeLists.txt",
                    ),
                }
                continue;
            }
            // `options = { SDL_TEST_LIBRARY = false }`: the configure step's `-D` settings.
            if key == "options" {
                let Value::InlineTable(entries, _) = &entry.value else {
                    self.type_error(
                        file,
                        &entry.value,
                        &format!("{}.{key}", table.name),
                        "a table of CMake options, `{ NAME = \"value\" }`",
                    );
                    continue;
                };
                for option in entries {
                    let value = match &option.value {
                        Value::Str(s, _) => s.clone(),
                        Value::Bool(b, _) => if *b { "ON" } else { "OFF" }.to_owned(),
                        Value::Int(n, _) => n.to_string(),
                        other => {
                            self.type_error(
                                file,
                                other,
                                &format!("{}.{key}.{}", table.name, option.key),
                                "a string, a boolean or an integer",
                            );
                            continue;
                        }
                    };
                    // A target section's value replaces the base table's.
                    out.options.retain(|(k, _)| *k != option.key);
                    out.options.push((option.key.clone(), value));
                }
                continue;
            }
            // `tags = { "SDL_Event.type" = { key = ["SDL_EVENT_KEY_DOWN"] } }`, checked against
            // the header once it is read (`tagged`).
            if key == "tags" {
                self.tags_key(file, table, &entry.value, out);
                continue;
            }
            // `rename = { match = "match_" }`, checked against the header once it is read
            // (`renamed`).
            if key == "rename" {
                let Value::InlineTable(entries, _) = &entry.value else {
                    self.type_error(
                        file,
                        &entry.value,
                        &format!("{}.{key}", table.name),
                        "a table of the header's names and Dazzle's, `{ match = \"match_\" }`",
                    );
                    continue;
                };
                for e in entries {
                    match &e.value {
                        Value::Str(to, to_span) if is_a_name(to) => out.rename.push(Rename {
                            from: e.key.clone(),
                            from_span: e.key_span,
                            to: to.clone(),
                            to_span: *to_span,
                        }),
                        other => self.type_error(
                            file,
                            other,
                            &format!("{}.{key}.{}", table.name, e.key),
                            "a name Dazzle can write, with no `::` and no word it keeps (spec §2.7)",
                        ),
                    }
                }
                continue;
            }
            // `header = "RGFW.h"`: a single-header library, whose implementation `dz`
            // compiles itself rather than making you write a one-line `.c` for it
            // (spec §15.1). A list is several that depend on each other, sokol's, included
            // in order in the one unit, so `sokol_gl.h` finds `sokol_gfx.h` before it
            // (T-0093).
            if key == "header" {
                let named: Vec<(&String, Span)> = match &entry.value {
                    Value::Str(s, span) => vec![(s, *span)],
                    Value::Array(items, _) if !items.is_empty() => {
                        let strings: Option<Vec<(&String, Span)>> = items
                            .iter()
                            .map(|v| match v {
                                Value::Str(s, span) => Some((s, *span)),
                                _ => None,
                            })
                            .collect();
                        match strings {
                            Some(s) => s,
                            None => {
                                self.type_error(
                                    file,
                                    &entry.value,
                                    &format!("{}.{key}", table.name),
                                    "a string naming the library's header, or a list of them",
                                );
                                continue;
                            }
                        }
                    }
                    other => {
                        self.type_error(
                            file,
                            other,
                            &format!("{}.{key}", table.name),
                            "a string naming the library's header, or a list of them",
                        );
                        continue;
                    }
                };
                out.headers.clear();
                for (s, span) in named {
                    let path = normalize(&base.join(s));
                    if self.recipe_stays_in_checkout(file, s, span, base) && !path.is_file() {
                        self.diags.push(
                            Diagnostic::error(
                                codes::MANIFEST_BAD_VALUE,
                                format!("`{s}` is not a file"),
                            )
                            .at(file, span, "no header here")
                            .with_help(format!("the path is relative to {base_desc}")),
                        );
                    }
                    out.headers.push(path);
                }
                continue;
            }
            // `thread_safe = true` for the whole library, or a list of the functions that
            // are (spec §15.1). The list is read below, with the other lists of names.
            if key == "thread_safe" {
                match &entry.value {
                    Value::Bool(b, _) => {
                        out.thread_safe = if *b { ThreadSafe::All } else { ThreadSafe::No };
                        continue;
                    }
                    // A target's list adds to its base table's, and to a `true` nothing.
                    Value::Array(..) if matches!(out.thread_safe, ThreadSafe::No) => {
                        out.thread_safe = ThreadSafe::Only(Vec::new())
                    }
                    Value::Array(..) => {}
                    other => {
                        self.type_error(
                            file,
                            other,
                            &format!("{}.{key}", table.name),
                            "`true`, `false`, or an array of the functions that are",
                        );
                        continue;
                    }
                }
            }
            let Value::Array(items, _) = &entry.value else {
                self.type_error(
                    file,
                    &entry.value,
                    &format!("{}.{key}", table.name),
                    "an array of strings",
                );
                continue;
            };
            // `keeps = []` says something: the recipe vouches, and nothing keeps a pointer.
            if key == "keeps" {
                out.keeps.get_or_insert_with(Vec::new);
            }
            for item in items {
                let Value::Str(s, span) = item else {
                    self.diags.push(
                        Diagnostic::error(
                            codes::MANIFEST_BAD_VALUE,
                            format!("`{}.{key}` entries must be strings", table.name),
                        )
                        .at(
                            file,
                            item.span(),
                            format!("this is {}", item.type_name()),
                        ),
                    );
                    continue;
                };
                match key {
                    "defines" => out.defines.push(s.clone()),
                    "link_libs" => out.link_libs.push(s.clone()),
                    "frameworks" => out.frameworks.push(s.clone()),
                    "flags" => out.flags.push(s.clone()),
                    // Found through the include dirs when the header is read, as
                    // `#include <…>` finds it (spec §15.1), so not a path to check here.
                    "import" => out.import.push((s.clone(), *span)),
                    // Checked against the header once it is read (`unknown_keeps`).
                    "keeps" => out.keeps.get_or_insert_with(Vec::new).push((s.clone(), *span)),
                    // Checked against the header once it is read, as `keeps` is.
                    "thread_safe" => {
                        if let ThreadSafe::Only(names) = &mut out.thread_safe {
                            names.push((s.clone(), *span));
                        }
                    }
                    // Checked against the header once it is read (`param_entries`).
                    "frees" => out.frees.push((s.clone(), *span)),
                    "spans" => out.spans.push((s.clone(), *span)),
                    // Checked against the header once it is read (`unknown_callbacks`).
                    "same_thread" => out.same_thread.push((s.clone(), *span)),
                    // Checked against the header once it is read (`not_text`).
                    "static_text" => out.static_text.push((s.clone(), *span)),
                    // Checked against the header once it is read (`not_pointer`).
                    "owns" => out.owns.push((s.clone(), *span)),
                    // Checked against the header once it is read (`unknown_types`).
                    "send" => out.send.push((s.clone(), *span)),
                    // Checked against the manifest's other recipes once all are read.
                    "uses" => out.uses.push((s.clone(), *span)),
                    "sources" => {
                        self.lib_sources(file, base, base_desc, s, *span, &mut out.sources)
                    }
                    _ => {
                        let dir = normalize(&base.join(s));
                        // Another target's folder may hold what only that target's build
                        // makes, so it is looked for when that target is built (T-1095).
                        if self.recipe_stays_in_checkout(file, s, *span, base)
                            && !out.elsewhere
                            && !dir.is_dir()
                        {
                            self.missing_dir(file, s, *span, base_desc);
                        }
                        let list = if key == "include_dirs" {
                            &mut out.include_dirs
                        } else {
                            &mut out.lib_dirs
                        };
                        if !list.contains(&dir) {
                            list.push(dir);
                        }
                    }
                }
            }
        }
    }

    /// One `sources` entry of a library: a path or a glob. A glob may sweep up headers and
    /// other files, which are skipped; a path written out must be a C or C++ source and
    /// must exist.
    fn lib_sources(
        &mut self,
        file: FileId,
        base: &Path,
        base_desc: &str,
        pattern: &str,
        span: Span,
        out: &mut Vec<PathBuf>,
    ) {
        if !self.recipe_stays_in_checkout(file, pattern, span, base) {
            return;
        }
        let is_glob = pattern.contains(['*', '?', '[']);
        let joined = normalize(Path::new(&pattern_in(base, pattern)));
        let joined = joined.to_string_lossy().replace('\\', "/");
        let matches: Vec<PathBuf> = match glob_entries(&joined) {
            Ok(m) => {
                self.globs.push((joined.clone(), m.clone()));
                m.into_iter().filter(|p| p.is_file()).collect()
            }
            Err(e) => {
                self.diags.push(
                    Diagnostic::error(
                        codes::MANIFEST_BAD_VALUE,
                        format!("invalid source pattern: {e}"),
                    )
                    .at(file, span, "not a valid glob"),
                );
                return;
            }
        };
        let mut found = 0usize;
        let mut named = NamedFiles::default();
        for p in out.iter() {
            named.is_new(p);
        }
        for p in &matches {
            if source_language(p).is_none() {
                if !is_glob {
                    self.diags.push(
                        Diagnostic::error(
                            codes::MANIFEST_BAD_VALUE,
                            format!("`{pattern}` is not a C or C++ source"),
                        )
                        .at(file, span, "not compilable")
                        .with_help(
                            "a library source ends in .c, .cc, .cpp or .cxx; headers are found \
                             through `include_dirs` (spec §15.1)",
                        ),
                    );
                    return;
                }
                continue;
            }
            found += 1;
            // Through a link: the pattern itself was asked above.
            if !Path::new(pattern).is_absolute()
                && !self.stays_in_checkout(file, pattern, span, base, p)
            {
                return;
            }
            if named.is_new(p) {
                out.push(p.clone());
            }
        }
        if found == 0 {
            let (msg, label) = if is_glob {
                (format!("`{pattern}` matched no C or C++ sources"), "nothing here")
            } else {
                (format!("source `{pattern}` does not exist"), "no such file")
            };
            self.diags.push(
                Diagnostic::error(codes::MANIFEST_NO_SOURCES, msg)
                    .at(file, span, label)
                    .with_help(format!("the path is relative to {base_desc}")),
            );
        }
    }

    pub(super) fn check_target(&mut self, file: FileId, table: &Table, os: &str) -> bool {
        if TARGETS.contains(&os) {
            return true;
        }
        self.diags.push(
            Diagnostic::error(codes::MANIFEST_BAD_VALUE, format!("unknown target `{os}`"))
                .at(file, table.header_span, "not a target dz builds for")
                .with_help(format!("targets are {} (spec §15.1)", TARGETS.join(", "))),
        );
        false
    }

    fn missing_dir(&mut self, file: FileId, path: &str, span: Span, base_desc: &str) {
        self.diags.push(
            Diagnostic::error(
                codes::MANIFEST_BAD_VALUE,
                format!("directory `{path}` does not exist"),
            )
            .at(file, span, "no such directory")
            .with_help(format!("the path is relative to {base_desc}")),
        );
    }
}
