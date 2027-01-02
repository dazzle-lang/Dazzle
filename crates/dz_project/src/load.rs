//! Modules: their manifests, names and sources (spec §3.1).

use super::*;

impl<'a> Loader<'a> {
    /// Add the prelude as module 0 (spec §3.2, §18.23).
    ///
    /// It is a real module in every respect except that its source comes from the compiler
    /// rather than from disk: it goes into the `SourceMap` under a pseudo-path, so a
    /// diagnostic inside it renders with a caret and a line number exactly as any other
    /// file's would. That matters — a mistake in the prelude is a compiler bug, and it
    /// should be as readable as a user's.
    pub(super) fn add_prelude(&mut self) -> ModuleId {
        let id = ModuleId(self.modules.len() as u32);
        let sources: Vec<PathBuf> = STD_SOURCES.iter().map(|(p, _)| PathBuf::from(p)).collect();
        // Copied and indexed once per process, not once per analysis: the editor analyses on
        // every pause in typing (T-0025).
        static TEXTS: std::sync::OnceLock<Vec<dz_span::Shared>> = std::sync::OnceLock::new();
        let texts = TEXTS.get_or_init(|| {
            STD_SOURCES.iter().map(|(_, text)| dz_span::Shared::new(text)).collect()
        });
        let embedded_files: Vec<FileId> = STD_SOURCES
            .iter()
            .zip(texts)
            .map(|((p, _), shared)| self.map.add_shared(PathBuf::from(p), shared.clone()))
            .collect();
        // A module needs a "manifest" file for diagnostics about it; the standard library has
        // none, so it is the first source.
        self.modules.push(Module {
            id,
            name: STD_MODULE.to_owned(),
            name_span: Span::DUMMY,
            version: env!("CARGO_PKG_VERSION").to_owned(),
            root_dir: PathBuf::from("<std>"),
            manifest: embedded_files[0],
            manifest_path: PathBuf::from(STD_SOURCES[0].0),
            sources,
            embedded_files,
            deps: Vec::new(),
            via_deps: Vec::new(),
            names: Vec::new(),
            namespaces: Vec::new(),
            // The C library, which `Allocators::Global` allocates from (spec §14.2).
            cpp_deps: vec![CppDep {
                alias: STD_LIBC.to_owned(),
                alias_span: Span::DUMMY,
                recipe: STD_LIBC.to_owned(),
                recipe_span: Span::DUMMY,
                open: false,
                public: false,
                export: Vec::new(),
            }],
            // The stdlib's own: the allocators' memory tracking (spec §14.2).
            flags: vec![
                FlagDecl {
                    name: "TRACK_MEMORY".to_owned(),
                    span: Span::DUMMY,
                    default: false,
                    doc: Some("record every allocation and report leaks and bad frees".to_owned()),
                },
                // `--profile` turns it on (T-0510): what the profiler costs a program, a
                // program may leave out of a profiled build itself.
                FlagDecl {
                    name: "PROFILE".to_owned(),
                    span: Span::DUMMY,
                    default: false,
                    doc: Some("time every function and write a report at exit".to_owned()),
                },
                // One of them is on, `--log`'s or `LOG_INFO` (T-0513): the least the log says.
                log_flag("LOG_DEBUG", "the log says everything, `log_debug!` too"),
                log_flag("LOG_INFO", "the log says `log_info!` and above, as with no `--log`"),
                log_flag("LOG_WARN", "the log says `log_warn!` and `log_error!`"),
                log_flag("LOG_ERROR", "the log says `log_error!` alone"),
            ],
            build: BuildConfig::default(),
            // Its recipe: a system header and nothing to compile, since every C++ compiler
            // links the C library already.
            cpp: CppConfig {
                libs: vec![CppLib {
                    name: STD_LIBC.to_owned(),
                    name_span: Span::DUMMY,
                    sources: Vec::new(),
                    headers: Vec::new(),
                    include_dirs: Vec::new(),
                    defines: Vec::new(),
                    lib_dirs: Vec::new(),
                    link_libs: Vec::new(),
                    frameworks: Vec::new(),
                    flags: Vec::new(),
                    import: vec![("stdlib.h".to_owned(), Span::DUMMY)],
                    imports_for: Vec::new(),
                    // std's bodies are trusted already (D-0094 point 8), so it vouches for
                    // the C library it calls.
                    keeps: Some(Vec::new()),
                    // `malloc` and `free` may be called from any thread (spec §22.5).
                    thread_safe: ThreadSafe::All,
                    frees: Vec::new(),
                    spans: Vec::new(),
                    same_thread: Vec::new(),
                    send: Vec::new(),
                    tags: Vec::new(),
                    static_text: Vec::new(),
                    owns: Vec::new(),
                    rename: Vec::new(),
                    uses: Vec::new(),
                    cmake: None,
                    shared_defines: Vec::new(),
                    link_flags: Vec::new(),
                }],
                ..CppConfig::default()
            },
            dazzle: None,
            embedded: true,
            foreign: None,
        });
        id
    }

    /// `from` is the manifest that depends on this one, used for the cycle message.
    pub(super) fn load_module(
        &mut self,
        manifest_path: &Path,
        from: Option<(FileId, Span)>,
    ) -> Option<ModuleId> {
        let canonical =
            manifest_path.canonicalize().unwrap_or_else(|_| manifest_path.to_path_buf());
        if let Some(id) = self.by_path.get(&canonical) {
            return Some(*id);
        }
        if self.not_for_this_dazzle.contains(&canonical) {
            return None;
        }

        let bytes = match std::fs::read(manifest_path) {
            Ok(b) => b,
            Err(e) => {
                let msg = format!("cannot read {}: {e}", manifest_path.display());
                match from {
                    Some((file, span)) => self.diags.push(
                        Diagnostic::error(codes::MANIFEST_MISSING, msg)
                            .at(file, span, "this dependency's manifest does not exist")
                            .with_help("the path is relative to the manifest that declares it"),
                    ),
                    None => {
                        let d = Diagnostic::error(codes::MANIFEST_MISSING, msg);
                        self.diags.push(if e.kind() == std::io::ErrorKind::NotFound {
                            d.with_help(
                                "name the folder of a project; `dz new <name>` makes one, and `dz run \
                                 file.dz` runs a file that is in none (spec §3.1)",
                            )
                        } else {
                            d
                        });
                    }
                }
                return None;
            }
        };

        let file = match self.map.add_bytes(manifest_path, &bytes) {
            Ok(f) => f,
            Err(e) => {
                self.diags.push(Diagnostic::error(
                    codes::MANIFEST_SYNTAX,
                    format!("{}: {e}", manifest_path.display()),
                ));
                return None;
            }
        };

        let src = self.map.get(file).text().to_owned();
        let doc = toml::parse(file, &src, self.diags);
        // Before its keys are judged, which another version may know.
        let dazzle = self.wanted_dazzle(file, &doc);
        if dazzle.is_some_and(|(wanted, span)| !self.for_this_dazzle(file, &doc, wanted, span)) {
            self.not_for_this_dazzle.insert(canonical);
            return None;
        }
        self.known_tables(file, &doc);

        let root_dir = manifest_path.parent().unwrap_or(Path::new(".")).to_path_buf();
        self.dependencies_stay_in_checkout(file, &doc, &root_dir);
        let id = ModuleId(self.modules.len() as u32);

        // Reserve the slot before loading dependencies so a cycle is detected rather than
        // recursing forever.
        self.by_path.insert(canonical, id);

        let (name, name_span) = self.module_name(file, &doc);
        self.one_module_of_a_name(file, &name, name_span);
        let version = match doc.table("module").and_then(|t| t.get("version")) {
            Some(v) => match as_str(v) {
                Some(s) => s.to_owned(),
                None => {
                    self.type_error(file, v, "module.version", "a string");
                    "0.0.0".to_owned()
                }
            },
            None => "0.0.0".to_owned(),
        };
        let sources = self.expand_sources(file, &doc, &root_dir, &name);
        let build = self.build_config(file, &doc, &root_dir);
        let flags = self.flag_decls(file, &doc);
        let cpp = self.cpp_config(file, &doc, &root_dir);

        self.modules.push(Module {
            id,
            name,
            name_span,
            version,
            root_dir: root_dir.clone(),
            manifest: file,
            manifest_path: manifest_path.to_path_buf(),
            sources,
            embedded_files: Vec::new(),
            deps: Vec::new(),
            cpp_deps: Vec::new(),
            via_deps: Vec::new(),
            names: Vec::new(),
            namespaces: Vec::new(),
            flags,
            build,
            cpp,
            dazzle,
            embedded: false,
            foreign: None,
        });

        let loaded = self.load_dependencies(file, &doc, &root_dir, id);
        let names = self.name_picks(file, &doc, &loaded);
        let module = &mut self.modules[id.0 as usize];
        module.deps = loaded.deps;
        module.cpp_deps = loaded.cpp;
        module.via_deps = loaded.via;
        module.names = names;
        module.namespaces = loaded.namespaces;

        Some(id)
    }

    /// The versions of Dazzle the module says it is for, and where (spec §3.1, D-0195). One that
    /// cannot be read is reported, and is any.
    fn wanted_dazzle(&mut self, file: FileId, doc: &Document) -> Option<(compat::Wanted, Span)> {
        let value = doc.table("module")?.get("dazzle")?;
        let Value::Str(text, span) = value else {
            self.type_error(file, value, "module.dazzle", "a string");
            return Some((compat::Wanted::ANY, value.span()));
        };
        match compat::Wanted::parse(text) {
            Ok(wanted) => Some((wanted, *span)),
            Err(message) => {
                self.diags.push(
                    Diagnostic::error(codes::MANIFEST_BAD_VALUE, message)
                        .at(file, *span, "the versions of Dazzle this module is for")
                        .with_help(
                            "`\"0.5.1\"` is that version or a newer one, and `\">=0.5.1, <0.7\"` \
                             stops before 0.7 (spec §3.1)",
                        ),
                );
                Some((compat::Wanted::ANY, *span))
            }
        }
    }

    /// Whether `wanted`, the module's own `dazzle` key, takes the Dazzle this is.
    fn for_this_dazzle(
        &mut self,
        file: FileId,
        doc: &Document,
        wanted: compat::Wanted,
        span: Span,
    ) -> bool {
        let this = compat::Version::this();
        if wanted.takes(this) {
            return true;
        }
        let name = match doc.table("module").and_then(|t| t.get("name")).and_then(as_str) {
            Some(name) => format!("`{name}`"),
            None => "this module".to_owned(),
        };
        let help = if wanted.is_newer_than(this) {
            "`dz upgrade` installs the newest Dazzle; for a library, an older version of it may \
             be for this one (spec §3.1)"
        } else {
            "a newer version of the module may be for this Dazzle; if it is yours, and builds with \
             this one, raise or remove the end of its range (spec §3.1)"
        };
        self.diags.push(
            Diagnostic::error(
                codes::OTHER_DAZZLE,
                format!("{name} needs Dazzle {wanted}, and this is {this}"),
            )
            .at(file, span, "the versions of Dazzle this module is for")
            .with_help(help),
        );
        false
    }

    /// Every table of the manifest is one `dazzle.toml` has, with keys it has: one misspelled
    /// was a setting quietly ignored (D-0133). `[cpp]`'s, `[fmt]`'s and what each dependency
    /// and flag holds are checked where they are read.
    fn known_tables(&mut self, file: FileId, doc: &Document) {
        const TABLES: &[&str] =
            &["module", "dependencies", "names", "flags", "build", "cpp", "fmt"];
        for table in &doc.tables {
            let parts: Vec<&str> = table.name.split('.').collect();
            match parts[..] {
                [""] => {
                    for entry in &table.entries {
                        self.diags.push(
                            Diagnostic::error(
                                codes::MANIFEST_BAD_VALUE,
                                format!("`{}` is in no table", entry.key),
                            )
                            .at(file, entry.key_span, "above the first table")
                            .with_help(
                                "every key of a dazzle.toml is in a table: write it under \
                                 `[module]`, `[build]` or whichever it belongs to (spec §3.1)",
                            ),
                        );
                    }
                }
                ["module"] => self.known_keys(
                    file,
                    table,
                    &["name", "version", "dazzle", "sources", "exclude"],
                ),
                ["build"] => self.known_keys(
                    file,
                    table,
                    &[
                        "cc",
                        "cxx",
                        "cpp_standard",
                        "output",
                        "init",
                        "shutdown",
                        "optimize",
                        "type_info",
                        "track_memory",
                        "check_trusted",
                        "check_overflow",
                        "regions",
                        "target",
                        "files",
                    ],
                ),
                ["build", "target"] if table.entries.is_empty() => {}
                ["build", "target", os] => {
                    if self.check_target(file, table, os) {
                        let keys: &[&str] = match os {
                            "web" => &["cc", "cxx", "asyncify"],
                            "windows" => &["cc", "cxx", "console"],
                            _ => &["cc", "cxx"],
                        };
                        self.known_keys(file, table, keys);
                    }
                }
                ["dependencies" | "names" | "flags" | "fmt"] | ["cpp", ..] => {}
                [of @ ("dependencies" | "flags"), name] => self.diags.push(
                    Diagnostic::error(
                        codes::MANIFEST_BAD_VALUE,
                        format!("unknown table `[{}]`", table.name),
                    )
                    .at(file, table.header_span, "not a table dazzle.toml has")
                    .with_help(format!(
                        "write it as an entry of `[{of}]`: `{name} = {{ … }}` (spec §3.1)"
                    )),
                ),
                _ => {
                    let d = Diagnostic::error(
                        codes::MANIFEST_BAD_VALUE,
                        format!("unknown table `[{}]`", table.name),
                    )
                    .at(file, table.header_span, "not a table dazzle.toml has");
                    self.diags.push(match dz_diag::closest(parts[0], TABLES.iter().copied()) {
                        Some(near) if parts.len() == 1 => d.did_you_mean(&format!("[{near}]")),
                        _ => d.with_help(format!(
                            "the tables are {} (spec §3.1)",
                            TABLES
                                .iter()
                                .map(|t| format!("`[{t}]`"))
                                .collect::<Vec<_>>()
                                .join(", ")
                        )),
                    });
                }
            }
        }
    }

    /// Every key of `table` is one of `keys`.
    fn known_keys(&mut self, file: FileId, table: &Table, keys: &[&str]) {
        for entry in table.entries.iter().filter(|e| !keys.contains(&e.key.as_str())) {
            // Said where `console` is read, with where it belongs.
            if entry.key == "console" && table.name.starts_with("build") {
                continue;
            }
            let d = unknown_key(file, entry, &table.name);
            self.diags.push(match dz_diag::closest(&entry.key, keys.iter().copied()) {
                Some(near) => d.did_you_mean(&near),
                None => d.with_help(format!(
                    "the keys here are {} (spec §3.1)",
                    keys.iter().map(|k| format!("`{k}`")).collect::<Vec<_>>().join(", ")
                )),
            });
        }
    }

    /// Reports `name` when a module loaded already has it: names are what tells two modules'
    /// types and functions apart, in messages and in the C (spec §3.2, D-0188).
    fn one_module_of_a_name(&mut self, file: FileId, name: &str, span: Span) {
        // A name missing, or taken from the standard library, is reported already.
        if name.is_empty() {
            return;
        }
        let Some(first) = self.modules.iter().find(|m| m.name == name && !m.embedded) else {
            return;
        };
        let at = |f: FileId| self.map.get(f).path().display().to_string();
        self.diags.push(
            Diagnostic::error(
                codes::MODULE_NAME_TAKEN,
                format!(
                    "this program has two modules named `{name}`: {} and {}",
                    at(first.manifest),
                    at(file)
                ),
            )
            .at(file, span, "the second module of this name")
            .with_secondary(first.manifest, first.name_span, "the first")
            .with_help(
                "a program has one module of each name, whichever of its modules depends on it \
                 (spec §3.2): rename one, or, when they are two versions of one library, have \
                 every module depend on the same one",
            ),
        );
    }

    fn module_name(&mut self, file: FileId, doc: &Document) -> (String, Span) {
        let Some(table) = doc.table("module") else {
            self.diags.push(
                Diagnostic::error(
                    codes::MANIFEST_MISSING_FIELD,
                    "manifest has no `[module]` table",
                )
                .at(file, Span::at(0), "expected a `[module]` table here")
                .with_help("every dazzle.toml needs `[module]` with a `name` (spec §3.1)"),
            );
            return (String::new(), Span::DUMMY);
        };
        let Some(entry) = table.entry("name") else {
            self.diags.push(
                Diagnostic::error(codes::MANIFEST_MISSING_FIELD, "`[module]` has no `name`")
                    .at(file, table.header_span, "this table needs a `name` entry")
                    .with_help("for example: name = \"engine\""),
            );
            return (String::new(), table.header_span);
        };
        let Value::Str(name, span) = &entry.value else {
            self.type_error(file, &entry.value, "module.name", "a string");
            return (String::new(), entry.value.span());
        };

        // A module name is `ident` or `ident::ident::…` (spec §3.2).
        let valid = !name.is_empty()
            && name.split("::").all(|seg| {
                !seg.is_empty()
                    && seg.chars().next().is_some_and(|c| c.is_alphabetic() || c == '_')
                    && seg.chars().all(|c| c.is_alphanumeric() || c == '_')
            });
        if !valid {
            self.diags.push(
                Diagnostic::error(
                    codes::MANIFEST_BAD_VALUE,
                    format!("`{name}` is not a valid module name"),
                )
                .at(file, *span, "invalid module name")
                .with_help(
                    "a name is an identifier, or several joined by `::` — for example \
                     \"engine\" or \"engine::render\" (spec §3.2)",
                ),
            );
        } else if name == STD_MODULE || name.starts_with(&format!("{STD_MODULE}::")) {
            // `std` must always mean the compiler's (spec §14.4).
            self.diags.push(
                Diagnostic::error(
                    codes::MANIFEST_BAD_VALUE,
                    format!("`{name}` is reserved for the standard library"),
                )
                .at(file, *span, "a reserved name")
                .with_help("`std` and every name under it belong to the standard library; choose another name (spec §14.4)"),
            );
        }
        (name.clone(), *span)
    }

    fn expand_sources(
        &mut self,
        file: FileId,
        doc: &Document,
        root_dir: &Path,
        module_name: &str,
    ) -> Vec<PathBuf> {
        let Some(table) = doc.table("module") else { return Vec::new() };
        let Some(entry) = table.entry("sources") else {
            self.diags.push(
                Diagnostic::error(codes::MANIFEST_MISSING_FIELD, "`[module]` has no `sources`")
                    .at(file, table.header_span, "this table needs a `sources` entry")
                    .with_help("for example: sources = [\"src/**/*.dz\"]"),
            );
            return Vec::new();
        };
        let Value::Array(patterns, _) = &entry.value else {
            self.type_error(file, &entry.value, "module.sources", "an array of strings");
            return Vec::new();
        };

        let excludes: Vec<String> = match table.get("exclude") {
            Some(Value::Array(items, _)) => {
                items.iter().filter_map(|v| as_str(v).map(str::to_owned)).collect()
            }
            Some(other) => {
                self.type_error(file, other, "module.exclude", "an array of strings");
                Vec::new()
            }
            None => Vec::new(),
        };
        let exclude_matchers: Vec<glob::Pattern> = excludes
            .iter()
            .filter_map(|p| glob::Pattern::new(&pattern_in(root_dir, p)).ok())
            .collect();

        let mut out: Vec<PathBuf> = Vec::new();
        let mut named = NamedFiles::default();
        for pattern in patterns {
            let Value::Str(pat, span) = pattern else {
                self.type_error(file, pattern, "module.sources entry", "a string");
                continue;
            };
            let joined = pattern_in(root_dir, pat);
            let matches = match glob_entries(&joined) {
                Ok(m) => {
                    self.globs.push((joined.clone(), m.clone()));
                    m
                }
                Err(e) => {
                    self.diags.push(
                        Diagnostic::error(
                            codes::MANIFEST_BAD_VALUE,
                            format!("invalid source pattern: {e}"),
                        )
                        .at(file, *span, "not a valid glob"),
                    );
                    continue;
                }
            };
            let mut found = 0usize;
            // One error a pattern, for the pattern itself or the first link out it follows.
            let mut inside =
                self.stays_in_checkout(file, pat, *span, root_dir, &root_dir.join(pat));
            for entry in matches {
                if entry.is_dir() {
                    continue;
                }
                if exclude_matchers.iter().any(|m| m.matches_path(&entry)) {
                    continue;
                }
                found += 1;
                inside = inside && self.stays_in_checkout(file, pat, *span, root_dir, &entry);
                if !inside {
                    continue;
                }
                if named.is_new(&entry) {
                    out.push(entry);
                }
            }
            if found == 0 {
                self.diags.push(
                    Diagnostic::warning(
                        codes::MANIFEST_NO_SOURCES,
                        format!("source pattern `{pat}` matched no files"),
                    )
                    .at(file, *span, "nothing here"),
                );
            }
        }

        if out.is_empty() {
            self.diags.push(
                Diagnostic::error(
                    codes::MANIFEST_NO_SOURCES,
                    format!("module `{module_name}` has no source files"),
                )
                .at(file, entry.value.span(), "these patterns matched nothing")
                .with_help("paths are relative to the directory holding dazzle.toml"),
            );
        }
        // Deterministic order, so diagnostics and codegen do not depend on the filesystem.
        out.sort();
        out
    }

    /// `files`' entries: paths inside the project that exist, as written.
    pub(super) fn program_files(
        &mut self,
        file: FileId,
        v: &Value,
        root_dir: &Path,
    ) -> Vec<String> {
        let what = "build.files";
        let Value::Array(items, _) = v else {
            self.type_error(file, v, what, "an array of paths");
            return Vec::new();
        };
        let mut out = Vec::new();
        for item in items {
            let Value::Str(text, span) = item else {
                self.type_error(file, item, &format!("{what} entry"), "a string");
                continue;
            };
            let path = Path::new(text);
            // The files are at the paths the program names, beside it or in its page, so a
            // path is the project's: one leaving it would have no place there.
            let inside = !text.is_empty()
                && path.is_relative()
                && path.components().all(|c| matches!(c, std::path::Component::Normal(_)));
            let problem = if !inside {
                Some("not a path inside the project")
            } else if !root_dir.join(path).exists() {
                Some("no such file or folder")
            } else {
                None
            };
            match problem {
                Some(label) => self.diags.push(
                    Diagnostic::error(
                        codes::MANIFEST_BAD_VALUE,
                        format!("cannot carry `{text}` with the program"),
                    )
                    .at(file, *span, label)
                    .with_help(
                        "name a file or folder relative to this manifest, such as \
                             `\"assets\"`, which the program reads at the same path (spec §3.1)",
                    ),
                ),
                None => out.push(text.clone()),
            }
        }
        out
    }
}
