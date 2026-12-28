//! What a module depends on, by path or fetched with git (spec §3.2).

use super::*;

impl<'a> Loader<'a> {
    /// `[dependencies]`' `path`s in a fetched module name nothing outside its checkout (spec
    /// §3.2, T-0869): its commit says what is in it, and what a path climbs out to is whatever
    /// this machine has there, another package or the files of whoever builds it. Its `sources`
    /// are asked as they are expanded, and a recipe's paths as they are read.
    pub(super) fn dependencies_stay_in_checkout(
        &mut self,
        file: FileId,
        doc: &Document,
        root_dir: &Path,
    ) {
        let entries = doc.tables.iter().filter(|t| t.name == "dependencies");
        let mut named: Vec<(&str, Span)> = Vec::new();
        for entry in entries.flat_map(|t| &t.entries) {
            let Value::InlineTable(fields, _) = &entry.value else { continue };
            for field in fields.iter().filter(|f| f.key == "path") {
                if let Value::Str(s, span) = &field.value {
                    named.push((s, *span));
                }
            }
        }
        for (path, span) in named {
            self.stays_in_checkout(file, path, span, root_dir, &root_dir.join(path));
        }
    }

    /// Reports `written`, which names `path` from `base`, where a fetched module's manifest
    /// `file` has it lead out of the checkout `base` is in (spec §3.2, T-0869, T-0958). `base`
    /// may be the checkout of a recipe's own `git`, whose paths are that repository's.
    pub(super) fn stays_in_checkout(
        &mut self,
        file: FileId,
        written: &str,
        span: Span,
        base: &Path,
        path: &Path,
    ) -> bool {
        // A project's own recipe may build a fetched library with a file of the project's.
        let fetched = fetch::checkout_of(&normalize(self.map.get(file).path())).is_some();
        if !fetched || !self.real_folders.leads_out(base, path) {
            return true;
        }
        self.diags.push(
            Diagnostic::error(
                codes::MANIFEST_BAD_VALUE,
                format!("`{written}` leads out of the checkout this module was fetched into"),
            )
            .at(file, span, "outside the repository")
            .with_help(
                "a fetched module is its commit and nothing else: keep what it needs in its \
                 repository, or depend on it by `git` (spec §3.2)",
            ),
        );
        false
    }

    /// Whether a recipe in `file` may give the compiler these `flags`: any of a project's own
    /// manifest and its `path` dependencies', and none of a package fetched with git. A flag can
    /// run a command, load a plugin or write a file anywhere, and building a package is not
    /// agreeing to that (spec §15.1, T-0957). The one set of them any package had before there
    /// was `language` is taken as it.
    pub(super) fn flags_are_its_own(&mut self, file: FileId, entry: &toml::Entry) -> bool {
        let path = normalize(self.map.get(file).path());
        let Some(checkout) = fetch::checkout_of(&path) else { return true };
        let Value::Array(items, _) = &entry.value else { return true };
        let given: Vec<&str> = items.iter().filter_map(as_str).collect();
        if matches!(given[..], ["-x", "objective-c"]) {
            return true;
        }
        let Some(first) = items.first() else { return true };
        let package = checkout.file_name().map(|n| n.to_string_lossy().into_owned());
        let package = package.unwrap_or_default();
        let package = package.rsplit_once('-').map_or(&*package, |(name, _)| name);
        let flag = given.first().copied().unwrap_or_default();
        self.diags.push(
            Diagnostic::error(
                codes::MANIFEST_BAD_VALUE,
                format!(
                    "`{package}` was fetched with git, and may not give the C compiler `{flag}`"
                ),
            )
            .at(file, first.span(), "a flag of a fetched package")
            .with_help(
                "a flag can run a program or write a file, so only a project's own recipes and \
                 its `path` dependencies' have `flags`; a package says what its sources are \
                 with `language = \"objective-c\"`, and the rest with `defines` (spec §15.1)",
            ),
        );
        false
    }

    /// The same of a recipe's path. An absolute one is left to it, where it names a library
    /// installed on the machine.
    pub(super) fn recipe_stays_in_checkout(
        &mut self,
        file: FileId,
        written: &str,
        span: Span,
        base: &Path,
    ) -> bool {
        Path::new(written).is_absolute()
            || self.stays_in_checkout(file, written, span, base, &base.join(written))
    }

    /// The same of a header a recipe's `import` names, which is looked for in the include
    /// folders and so climbs out of one of them. A folder outside is an installed library's.
    pub(super) fn imports_stay_in_checkout(&mut self, file: FileId, l: &Lists, module: &Lists) {
        for (header, span) in l.import.iter().filter(|(h, _)| !Path::new(h).is_absolute()) {
            let mut dirs = l.include_dirs.iter().chain(&module.include_dirs);
            if let Some(dir) = dirs.find(|d| d.join(header).is_file()) {
                self.stays_in_checkout(file, header, *span, dir, &dir.join(header));
            }
        }
    }

    pub(super) fn load_dependencies(
        &mut self,
        file: FileId,
        doc: &Document,
        root_dir: &Path,
        self_id: ModuleId,
    ) -> LoadedDeps {
        let mut out = LoadedDeps::default();
        let Some(table) = doc.table("dependencies") else { return out };

        for entry in &table.entries {
            let key = entry.key.as_str();
            let Value::InlineTable(fields, span) = &entry.value else {
                self.type_error(
                    file,
                    &entry.value,
                    &format!("dependencies.{key}"),
                    "a table like { path = \"../libs/math\" }",
                );
                continue;
            };

            // The key is written in code, `key::Name`, so it must be an identifier.
            let valid = key.chars().next().is_some_and(|c| c.is_alphabetic() || c == '_')
                && key.chars().all(|c| c.is_alphanumeric() || c == '_');
            if !valid {
                self.diags.push(
                    Diagnostic::error(
                        codes::MANIFEST_BAD_VALUE,
                        format!("`{key}` cannot name a dependency"),
                    )
                    .at(file, entry.key_span, "not an identifier")
                    .with_help(
                        "the key is how code writes the dependency, `key::Name`, so it is an \
                         identifier: `rl`, `engine` (spec §3.2)",
                    ),
                );
                continue;
            }

            let open = self.bool_field(file, key, fields, "open");
            let public = self.bool_field(file, key, fields, "pub");
            let export = self.name_list(file, key, fields, "export", "an array of names");
            const KEYS: &[&str] = &[
                "path",
                "cpp",
                "via",
                "git",
                "version",
                "rev",
                "open",
                "pub",
                "export",
                "flags",
                "namespaces",
            ];
            for f in fields {
                if !KEYS.contains(&f.key.as_str()) {
                    self.diags.push(
                        Diagnostic::error(
                            codes::MANIFEST_BAD_VALUE,
                            format!("unknown key `{}` in dependency `{key}`", f.key),
                        )
                        .at(file, f.key_span, "not a key of a dependency")
                        .with_help(
                            "a dependency takes one of `path`, `cpp`, `via` or `git` (with \
                             `version` or `rev`), and `open`, `pub`, `export`, `flags` and, on \
                             a `cpp` one, `namespaces` (spec §3.2)",
                        ),
                    );
                }
            }
            // `namespaces = ["ImGui"]`: only a header has namespaces; a Dazzle module's
            // nested modules are dependencies of its own, reached with `via` (spec §3.2).
            if let Some(ns) = fields.iter().find(|f| f.key == "namespaces") {
                if fields.iter().any(|f| f.key == "cpp") {
                    out.namespaces.extend(self.lifted_namespaces(file, key, &ns.value));
                } else {
                    self.diags.push(
                        Diagnostic::error(
                            codes::MANIFEST_BAD_VALUE,
                            format!("dependency `{key}` has no C++ namespaces to name"),
                        )
                        .at(file, ns.key_span, "only a `cpp` dependency takes `namespaces`")
                        .with_help(
                            "`namespaces` names namespaces of an imported header, \
                             `imgui = { cpp = \"imgui\", namespaces = [\"ImGui\"] }`; a module's \
                             public dependency is named with `via` (spec §3.2, §15.2)",
                        ),
                    );
                }
            }
            let source: Vec<&toml::Entry> = fields
                .iter()
                .filter(|f| ["path", "cpp", "via", "git"].contains(&f.key.as_str()))
                .collect();

            // `std = { open = true }`: the compiler's own, found without a path (§14.4).
            if key == STD_MODULE {
                if let Some(f) = source.first() {
                    self.diags.push(
                        Diagnostic::error(
                            codes::MANIFEST_BAD_VALUE,
                            format!("`std` is the standard library and takes no `{}`", f.key),
                        )
                        .at(file, f.key_span, "the compiler carries it")
                        .with_help("write `std = { open = true }`, or `std = {}` to write `std::Name` (spec §14.4)"),
                    );
                }
                out.deps.push(Dependency {
                    alias: key.to_owned(),
                    alias_span: entry.key_span,
                    module: ModuleId(0),
                    implicit: false,
                    flags: Vec::new(),
                    open,
                    public,
                    export,
                    source_span: entry.key_span,
                });
                continue;
            }

            let [source] = source[..] else {
                let (msg, label) = if source.is_empty() {
                    (
                        format!("dependency `{key}` says nothing about where it comes from"),
                        "expected `path`, `cpp`, `via` or `git`",
                    )
                } else {
                    (
                        format!("dependency `{key}` names more than one source"),
                        "one of `path`, `cpp`, `via` or `git`",
                    )
                };
                self.diags.push(
                    Diagnostic::error(codes::MANIFEST_MISSING_FIELD, msg)
                        .at(file, *span, label)
                        .with_help(
                            "`path = \"../libs/math\"` for a project, `git = \"https://…\"` with \
                             `version` or `rev` for one fetched, `cpp = \"raylib\"` for a \
                             `[cpp.libs]` recipe's header, `via = \"rl::shapes\"` for a public \
                             dependency of a dependency (spec §3.2)",
                        ),
                );
                continue;
            };
            // `version` and `rev` pin a git source and mean nothing on any other.
            if source.key != "git" {
                if let Some(f) = fields.iter().find(|f| f.key == "version" || f.key == "rev") {
                    self.diags.push(
                        Diagnostic::error(
                            codes::MANIFEST_BAD_VALUE,
                            format!("`{}` pins a git source, and `{key}` is not one", f.key),
                        )
                        .at(file, f.key_span, format!("`{key}` comes from its `{}`", source.key))
                        .with_help(
                            "a dependency fetched with git is `{ git = \"https://…\", version = \
                             \"1.2.0\" }`; one in the repository is a `path` and has no version \
                             (spec §3.2)",
                        ),
                    );
                    continue;
                }
            }
            let Value::Str(value, value_span) = &source.value else {
                self.type_error(
                    file,
                    &source.value,
                    &format!("dependencies.{key}.{}", source.key),
                    "a string",
                );
                continue;
            };
            match source.key.as_str() {
                "cpp" => {
                    out.cpp.push(CppDep {
                        alias: key.to_owned(),
                        alias_span: entry.key_span,
                        recipe: value.clone(),
                        recipe_span: *value_span,
                        open,
                        public,
                        export,
                    });
                    continue;
                }
                "via" => {
                    let path: Vec<String> = value.split("::").map(str::to_owned).collect();
                    if path.len() < 2 || path.iter().any(|s| s.is_empty()) {
                        self.diags.push(
                            Diagnostic::error(
                                codes::MANIFEST_BAD_VALUE,
                                format!("`{value}` is not a path to a dependency's dependency"),
                            )
                            .at(file, *value_span, "expected `key::name`")
                            .with_help("for example `via = \"rl::shapes\"` (spec §3.2)"),
                        );
                        continue;
                    }
                    out.via.push(ViaDep {
                        alias: key.to_owned(),
                        alias_span: entry.key_span,
                        path,
                        path_span: *value_span,
                        open,
                        public,
                        export,
                    });
                    continue;
                }
                _ => {}
            }
            let (rel, path_span) = (value, value_span);

            // A git source is its checkout's `dazzle.toml`, at the root of the repository
            // (T-0077). Otherwise a dependency path names a directory unless it points
            // straight at a manifest. Deciding by extension rather than by `is_dir` keeps
            // the error message sensible when the directory does not exist at all.
            let dep_path = if source.key == "git" {
                let Some(pin) = self.git_pin(file, &format!("dependency `{key}`"), *span, fields)
                else {
                    continue;
                };
                match self.git_checkout(file, rel, *path_span, &pin) {
                    Some(dir) => dir,
                    None => continue,
                }
            } else {
                normalize(&root_dir.join(rel))
            };
            let dep_manifest = if dep_path.extension().is_some_and(|e| e == "toml") {
                dep_path
            } else {
                dep_path.join("dazzle.toml")
            };

            match self.load_module(&dep_manifest, Some((file, *path_span))) {
                Some(dep_id) => {
                    if dep_id == self_id {
                        self.diags.push(
                            Diagnostic::error(
                                codes::MODULE_CYCLE,
                                "a module cannot depend on itself",
                            )
                            .at(
                                file,
                                *path_span,
                                "this points back at this module",
                            ),
                        );
                        continue;
                    }
                    if self.depends_on(dep_id, self_id) {
                        let a = self.modules[self_id.0 as usize].name.clone();
                        let b = self.modules[dep_id.0 as usize].name.clone();
                        self.diags.push(
                            Diagnostic::error(
                                codes::MODULE_CYCLE,
                                format!("circular dependency between `{a}` and `{b}`"),
                            )
                            .at(file, *path_span, "this closes a cycle")
                            .with_help(
                                "modules may not depend on each other in a cycle (spec §3.2); \
                                 move the shared code into a third module",
                            ),
                        );
                        continue;
                    }
                    out.deps.push(Dependency {
                        alias: entry.key.clone(),
                        alias_span: entry.key_span,
                        module: dep_id,
                        implicit: false,
                        flags: self.dependency_flags(file, &entry.key, fields),
                        open,
                        public,
                        export,
                        source_span: *path_span,
                    });
                }
                None => continue,
            }
        }
        out
    }

    /// `open = true` or `pub = true` in a dependency; absent is false.
    fn bool_field(&mut self, file: FileId, dep: &str, fields: &[toml::Entry], key: &str) -> bool {
        match fields.iter().find(|f| f.key == key).map(|f| &f.value) {
            None => false,
            Some(Value::Bool(b, _)) => *b,
            Some(other) => {
                self.type_error(file, other, &format!("dependencies.{dep}.{key}"), "true or false");
                false
            }
        }
    }

    /// `[names]`: `Vec2 = "std"` — which dependency a bare name means (spec §3.2).
    pub(super) fn name_picks(
        &mut self,
        file: FileId,
        doc: &Document,
        deps: &LoadedDeps,
    ) -> Vec<NamePick> {
        let Some(table) = doc.table("names") else { return Vec::new() };
        let mut out: Vec<NamePick> = Vec::new();
        for entry in &table.entries {
            let Value::Str(dep, dep_span) = &entry.value else {
                self.type_error(
                    file,
                    &entry.value,
                    &format!("names.{}", entry.key),
                    "a string naming a dependency, like \"std\"",
                );
                continue;
            };
            let known = deps
                .deps
                .iter()
                .map(|d| d.alias.as_str())
                .chain(deps.cpp.iter().map(|d| d.alias.as_str()))
                .chain(deps.via.iter().map(|d| d.alias.as_str()))
                .any(|a| a == dep);
            // `Rectangle = "rl::shapes"`, the spelling code uses for a dependency's public
            // dependency: a value is a key, by the user's call (T-0027), and `via` gives the
            // path one.
            if !known && dep.contains("::") {
                let key = dep.rsplit("::").next().filter(|k| !k.is_empty()).unwrap_or("key");
                self.diags.push(
                    Diagnostic::error(
                        codes::MANIFEST_BAD_VALUE,
                        format!("a `[names]` value is a dependency key, and `{dep}` is a path"),
                    )
                    .at(file, *dep_span, "a path, not a key of `[dependencies]`")
                    .with_help(format!(
                        "give `{dep}` a key with `via` first, then choose that key: under \
                         `[dependencies]`, `{key} = {{ via = \"{dep}\", open = true }}`, and \
                         here, `{} = \"{key}\"` (spec §3.2)",
                        entry.key
                    )),
                );
                continue;
            }
            if !known {
                self.diags.push(
                    Diagnostic::error(
                        codes::MANIFEST_BAD_VALUE,
                        format!("`{dep}` is not a dependency of this module"),
                    )
                    .at(file, *dep_span, "not in `[dependencies]`")
                    .with_help(
                        "`[names]` chooses among this module's dependencies, by key (spec §3.2)",
                    ),
                );
                continue;
            }
            out.push(NamePick {
                name: entry.key.clone(),
                name_span: entry.key_span,
                dep: dep.clone(),
                dep_span: *dep_span,
            });
        }
        out
    }

    /// Is `target` reachable from `start` through the dependency edges loaded so far?
    fn depends_on(&self, start: ModuleId, target: ModuleId) -> bool {
        let mut stack = vec![start];
        let mut seen = vec![false; self.modules.len()];
        while let Some(m) = stack.pop() {
            if m == target {
                return true;
            }
            if seen[m.0 as usize] {
                continue;
            }
            seen[m.0 as usize] = true;
            for d in &self.modules[m.0 as usize].deps {
                stack.push(d.module);
            }
        }
        false
    }

    /// `[flags]`: each entry a flag this package reads with `#if` (spec §12.10).
    pub(super) fn flag_decls(&mut self, file: FileId, doc: &Document) -> Vec<FlagDecl> {
        let Some(table) = doc.table("flags") else { return Vec::new() };
        let mut out: Vec<FlagDecl> = Vec::new();
        for entry in &table.entries {
            let name = entry.key.clone();
            let valid = name.chars().next().is_some_and(|c| c.is_alphabetic() || c == '_')
                && name.chars().all(|c| c.is_alphanumeric() || c == '_');
            if !valid {
                self.diags.push(
                    Diagnostic::error(
                        codes::MANIFEST_BAD_VALUE,
                        format!("`{name}` is not a valid flag name"),
                    )
                    .at(file, entry.key_span, "not an identifier")
                    .with_help("a flag is named like a constant: `TRACK_MEMORY` (spec §12.10)"),
                );
                continue;
            }
            if BUILTIN_FLAGS.contains(&name.as_str()) {
                self.diags.push(
                    Diagnostic::error(
                        codes::MANIFEST_BAD_VALUE,
                        format!("`{name}` is a flag the compiler already defines"),
                    )
                    .at(file, entry.key_span, "built in")
                    .with_help(
                        "`DEBUG`, `RELEASE`, `SHIPPING` and the `OS_…` flags come from the build \
                         mode and the platform, in every package; name this one differently \
                         (spec §12.10)",
                    ),
                );
                continue;
            }
            let (default, doc_text) = match &entry.value {
                Value::Bool(b, _) => (*b, None),
                Value::InlineTable(fields, _) => {
                    let mut default = false;
                    let mut doc_text = None;
                    for f in fields {
                        match (f.key.as_str(), &f.value) {
                            ("default", Value::Bool(b, _)) => default = *b,
                            ("doc", Value::Str(t, _)) => doc_text = Some(t.clone()),
                            ("default", other) => self.type_error(
                                file,
                                other,
                                &format!("flags.{name}.default"),
                                "true or false",
                            ),
                            ("doc", other) => self.type_error(
                                file,
                                other,
                                &format!("flags.{name}.doc"),
                                "a string",
                            ),
                            (key, _) => self.diags.push(
                                Diagnostic::error(
                                    codes::MANIFEST_BAD_VALUE,
                                    format!("unknown key `{key}` in flag `{name}`"),
                                )
                                .at(file, f.key_span, "not a key of a flag")
                                .with_help("a flag takes `default` and `doc` (spec §12.10)"),
                            ),
                        }
                    }
                    (default, doc_text)
                }
                other => {
                    self.type_error(
                        file,
                        other,
                        &format!("flags.{name}"),
                        "true, false, or a table like { default = false, doc = \"…\" }",
                    );
                    continue;
                }
            };
            out.push(FlagDecl { name, span: entry.key_span, default, doc: doc_text });
        }
        out
    }

    /// A dependency's `flags = ["PROFILE"]`. Whether each names a flag the dependency
    /// declares is checked once every module is loaded (spec §12.10).
    /// What pins a git source among `fields`: exactly one of `version`, a release tag, or
    /// `rev`, a commit written in full (spec §3.2, T-0077). A branch is neither: it names
    /// different code from one day to the next.
    pub(super) fn git_pin(
        &mut self,
        file: FileId,
        what: &str,
        at: Span,
        fields: &[toml::Entry],
    ) -> Option<fetch::Pin> {
        let version = fields.iter().find(|f| f.key == "version");
        let rev = fields.iter().find(|f| f.key == "rev");
        let (entry, make): (&toml::Entry, fn(String) -> fetch::Pin) = match (version, rev) {
            (Some(v), None) => (v, fetch::Pin::Version),
            (None, Some(r)) => (r, fetch::Pin::Rev),
            (None, None) | (Some(_), Some(_)) => {
                let both = version.is_some();
                self.diags.push(
                    Diagnostic::error(
                        codes::MANIFEST_MISSING_FIELD,
                        if both {
                            format!("{what} has both a `version` and a `rev`")
                        } else {
                            format!("{what} is fetched with git and says nothing about which code")
                        },
                    )
                    .at(
                        file,
                        at,
                        if both { "one of the two" } else { "expected `version` or `rev`" },
                    )
                    .with_help(
                        "`version = \"1.93.0\"` for a release, its tag `v1.93.0` or `1.93.0`, or \
                         `rev = \"…\"` for a commit written in full; `dazzle.lock` then records \
                         the commit, so every build gets the same code (spec §3.2)",
                    ),
                );
                return None;
            }
        };
        let Value::Str(text, span) = &entry.value else {
            self.type_error(file, &entry.value, &format!("{what}'s `{}`", entry.key), "a string");
            return None;
        };
        if entry.key == "rev" && !fetch::is_commit(text) {
            self.diags.push(
                Diagnostic::error(codes::MANIFEST_BAD_VALUE, format!("`{text}` is not a commit"))
                    .at(file, *span, "expected a commit's 40 hex digits")
                    .with_help(
                        "a `rev` is a commit written in full, which names one tree for good; for \
                         a release write `version = \"…\"`, and a branch is not a version (spec \
                         §3.2)",
                    ),
            );
            return None;
        }
        Some(make(text.clone()))
    }

    /// The checkout of `url` at `pin`, fetched when it must be and this load may (see
    /// [`fetch::Fetcher`]); each way it can fail is a diagnostic at the URL.
    pub(super) fn git_checkout(
        &mut self,
        file: FileId,
        url: &str,
        at: Span,
        pin: &fetch::Pin,
    ) -> Option<PathBuf> {
        use fetch::FetchError as E;
        let fetcher = self.fetcher.as_mut().expect("only the prelude loads without a fetcher");
        let err = match fetcher.checkout(url, pin) {
            Ok(dir) => return Some(dir),
            Err(e) => e,
        };
        let d = match err {
            E::NotFetched => Diagnostic::error(
                codes::GIT_NOT_FETCHED,
                format!("`{url}` at {} is not fetched yet", pin.describe()),
            )
            .at(file, at, "not in `build/deps`")
            .with_help("`dz build` or `dz check` fetches it; the editor never does (spec §3.2)"),
            E::NoGit(e) => Diagnostic::error(
                codes::GIT_FETCH_FAILED,
                format!("cannot fetch `{url}`: `git` could not be run ({e})"),
            )
            .at(file, at, "fetched with git")
            .with_help("install git, or put it on the PATH"),
            E::NoSuchVersion { tried } => Diagnostic::error(
                codes::GIT_FETCH_FAILED,
                format!("`{url}` has no release {}", pin.describe()),
            )
            .at(file, at, format!("no tag {}", tried.join(" or ")))
            .with_help("a `version` names a tag of the repository; `rev` names a commit"),
            E::Git(e) => Diagnostic::error(
                codes::GIT_FETCH_FAILED,
                format!("could not fetch `{url}` at {}", pin.describe()),
            )
            .at(file, at, "git failed")
            .with_note(e),
        };
        self.diags.push(d);
        None
    }

    fn dependency_flags(
        &mut self,
        file: FileId,
        alias: &str,
        fields: &[toml::Entry],
    ) -> Vec<(String, Span)> {
        self.name_list(file, alias, fields, "flags", "an array of flag names")
    }
}
