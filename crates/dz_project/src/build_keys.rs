//! `[build]` and `[library]` (spec §16).

use super::*;

impl<'a> Loader<'a> {
    /// A dependency's list of names, `flags` or `export`; absent is empty.
    pub(super) fn name_list(
        &mut self,
        file: FileId,
        alias: &str,
        fields: &[toml::Entry],
        key: &str,
        expected: &str,
    ) -> Vec<(String, Span)> {
        let Some(entry) = fields.iter().find(|f| f.key == key) else { return Vec::new() };
        let Value::Array(items, _) = &entry.value else {
            self.type_error(file, &entry.value, &format!("dependencies.{alias}.{key}"), expected);
            return Vec::new();
        };
        let mut out = Vec::new();
        for item in items {
            match item {
                Value::Str(name, span) => out.push((name.clone(), *span)),
                other => self.type_error(
                    file,
                    other,
                    &format!("dependencies.{alias}.{key} entry"),
                    "a string",
                ),
            }
        }
        out
    }

    pub(super) fn build_config(
        &mut self,
        file: FileId,
        doc: &Document,
        root_dir: &Path,
    ) -> BuildConfig {
        // `[fmt]` is `dz fmt`'s, read there; checked here, so a wrong key is a project's
        // error and not a setting quietly ignored (D-0133).
        let _ = fmt_config(file, doc, self.diags);
        let mut cfg = BuildConfig::default();
        // A manifest may have `[build.target.<os>]` and no `[build]` of its own: its keys
        // were once ignored with it (T-0500).
        let none =
            toml::Table { name: "build".into(), header_span: Span::new(0, 0), entries: Vec::new() };
        let table = doc.table("build").unwrap_or(&none);

        if let Some(v) = table.get("cpp_standard") {
            match as_str(v) {
                Some(s) => cfg.cpp_standard = s.to_owned(),
                None => self.type_error(file, v, "build.cpp_standard", "a string"),
            }
        }
        for (name, slot) in [("cxx", &mut cfg.cxx), ("cc", &mut cfg.cc)] {
            if let Some(v) = table.get(name) {
                match as_str(v) {
                    Some(s) => *slot = Some(s.to_owned()),
                    None => self.type_error(file, v, &format!("build.{name}"), "a string"),
                }
            }
            // `[build.target.<os>]` replaces what the base table said, for this platform
            // only. Replaces rather than adds: there is one compiler, not a list of them.
            let key = format!("build.target.{}", self.target.os());
            if let Some(v) = doc.table(&key).and_then(|t| t.get(name)) {
                match as_str(v) {
                    Some(s) => *slot = Some(s.to_owned()),
                    None => self.type_error(file, v, &format!("{key}.{name}"), "a string"),
                }
            }
        }
        if let Some(v) = table.get("output") {
            cfg.output = match as_str(v) {
                Some("executable") => OutputKind::Executable,
                Some("static-lib") => OutputKind::StaticLib,
                Some("shared-lib") => OutputKind::SharedLib,
                _ => {
                    self.enum_error(
                        file,
                        v,
                        "build.output",
                        &["executable", "static-lib", "shared-lib"],
                    );
                    cfg.output
                }
            };
        }
        self.library_setup(file, table, &mut cfg);
        if let Some(v) = table.get("optimize") {
            cfg.optimize = match as_str(v) {
                Some("debug") => Optimize::Debug,
                Some("release") => Optimize::Release,
                Some("shipping") => Optimize::Shipping,
                _ => {
                    self.enum_error(file, v, "build.optimize", &["debug", "release", "shipping"]);
                    cfg.optimize
                }
            };
        }
        if let Some(v) = table.get("track_memory") {
            match v {
                Value::Bool(b, _) => cfg.track_memory = *b,
                other => self.type_error(file, other, "build.track_memory", "true or false"),
            }
        }
        if let Some(v) = table.get("check_trusted") {
            match v {
                Value::Bool(b, _) => cfg.check_trusted = *b,
                other => self.type_error(file, other, "build.check_trusted", "true or false"),
            }
        }
        if let Some(v) = table.get("check_overflow") {
            match v {
                Value::Bool(b, _) => cfg.check_overflow = *b,
                other => self.type_error(file, other, "build.check_overflow", "true or false"),
            }
        }
        if let Some(v) = table.get("regions") {
            match v {
                Value::Bool(b, _) => cfg.regions = *b,
                other => self.type_error(file, other, "build.regions", "true or false"),
            }
        }
        // Read whatever the target, so a mistake in it is said on the desktop too.
        if let Some(v) = doc.table("build.target.web").and_then(|t| t.get("asyncify")) {
            match v {
                Value::Bool(b, _) => cfg.asyncify = *b,
                other => self.type_error(file, other, "build.target.web.asyncify", "true or false"),
            }
        }
        // Read whatever the target, so a mistake in it is said on every system; only Windows
        // has a console to leave out, so it is said nowhere else.
        if let Some(v) = doc.table("build.target.windows").and_then(|t| t.get("console")) {
            match v {
                Value::Bool(b, _) => cfg.console = *b,
                other => {
                    self.type_error(file, other, "build.target.windows.console", "true or false")
                }
            }
        }
        for key in ["build", "build.target.linux", "build.target.macos", "build.target.web"] {
            if let Some(v) = doc.table(key).and_then(|t| t.get("console")) {
                self.diags.push(
                    Diagnostic::error(
                        codes::MANIFEST_BAD_VALUE,
                        format!("`console` belongs in `[build.target.windows]`, not `[{key}]`"),
                    )
                    .at(file, v.span(), "only a Windows program has a console window")
                    .with_help(
                        "write `console = false` under `[build.target.windows]`, for a game or a \
                         window that opens no console beside it (spec §3.1)",
                    ),
                );
            }
        }
        if let Some(v) = table.get("files") {
            cfg.files = self.program_files(file, v, root_dir);
        }
        // What the project is built for when the command names nothing (spec §12.10): only
        // the root's counts, read ahead by `manifest_target`, since a dependency is built
        // for whatever the program is.
        if let Some(v) = table.get("target") {
            if as_str(v) != Some("web") {
                self.enum_error(file, v, "build.target", &["web"]);
            }
        }
        if let Some(v) = table.get("type_info") {
            cfg.type_info = match as_str(v) {
                Some("none") => TypeInfo::None,
                Some("used") => TypeInfo::Used,
                Some("all") => TypeInfo::All,
                _ => {
                    self.enum_error(file, v, "build.type_info", &["none", "used", "all"]);
                    cfg.type_info
                }
            };
        }
        cfg
    }

    /// `init` and `shutdown`, the C names of a library's setup (spec §15.5, T-0083): each
    /// free in C and C++, the two different, and only where a library is built.
    fn library_setup(&mut self, file: FileId, table: &Table, cfg: &mut BuildConfig) {
        for (key, slot) in [("init", &mut cfg.init), ("shutdown", &mut cfg.shutdown)] {
            let Some(v) = table.get(key) else { continue };
            let Some(name) = as_str(v) else {
                self.type_error(file, v, &format!("build.{key}"), "a string");
                continue;
            };
            let refusal = if cfg.output == OutputKind::Executable {
                Some((
                    format!("`{key}` names a library's C function, and this builds a program"),
                    "a program is set up before its `on start`",
                    "set `output = \"static-lib\"` or `\"shared-lib\"` for a library, or remove \
                     this (spec §15.5)",
                ))
            } else {
                cname::refused(name).map(|why| {
                    (
                        format!("`{name}` cannot be a C function's name"),
                        why,
                        "it is what a C program calls, for example `MyLib_Init` (spec §15.5)",
                    )
                })
            };
            match refusal {
                None => *slot = Some((name.to_owned(), v.span())),
                Some((message, label, help)) => self.diags.push(
                    Diagnostic::error(codes::MANIFEST_BAD_VALUE, message)
                        .at(file, v.span(), label)
                        .with_help(help),
                ),
            }
        }
        if let (Some((init, _)), Some((shutdown, at))) = (&cfg.init, &cfg.shutdown) {
            if init == shutdown {
                self.diags.push(
                    Diagnostic::error(
                        codes::MANIFEST_BAD_VALUE,
                        format!("`init` and `shutdown` are both `{init}`"),
                    )
                    .at(file, *at, "the same name again")
                    .with_help("they are two C functions, so each needs its own name (spec §15.5)"),
                );
            }
        }
    }
}
