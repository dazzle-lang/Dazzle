//! Projects and the workspace graph (spec §3.1).
//!
//! **A module is a project and a project is a module.** A `dazzle.toml` declares one
//! module and lists the files that belong to it; folders carry no meaning. Dependencies
//! name other manifests by path, and the graph they form must be acyclic (spec §3.2).

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use dz_diag::{codes, Diagnostic, Diagnostics};
use dz_span::{FileId, SourceMap, Span};

mod build_keys;
pub mod cmake;
pub mod cname;
pub mod compat;
mod dependencies;
pub mod fetch;
mod load;
mod lone;
mod native_keys;

pub mod toml;

pub use cmake::CmakeBuild;
pub use lone::{one_spelling, project_with_source, source_entry};

/// The header importer, re-exported so every phase that meets an imported header reads its
/// declarations through the crate that holds them.
pub use dz_cppimport as cppimport;

use crate::toml::{Document, Table, Value};

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub struct ModuleId(pub u32);

#[derive(Debug, Clone)]
pub struct BuildConfig {
    pub cpp_standard: String,
    /// `cxx = "g++"` — the C++ compiler that builds this project's generated code, and
    /// the vendored libraries alongside it (spec §16.5).
    ///
    /// `None` lets `dz` pick the first of `clang++`, `g++`, `c++` it finds. A
    /// `[build.target.<os>]` section overrides it per platform, and `--cxx` on the command
    /// line overrides both, so "which compiler" is answerable at whichever level actually
    /// knows: the project, the platform, or the person running the build.
    pub cxx: Option<String>,
    /// `cc = "gcc"` — the C compiler that builds this project's generated C, and the C
    /// sources of its libraries (spec §16.5). `None` lets `dz` pick: the TCC shipped with it
    /// for a debug build, else the first of `cc`, `clang`, `gcc`. Overridden per platform by
    /// `[build.target.<os>]`, and by `--cc` or `DZ_CC` for one build, as `cxx` is.
    pub cc: Option<String>,
    pub output: OutputKind,
    pub optimize: Optimize,
    pub type_info: TypeInfo,
    /// `track_memory = true`: turn on the prelude's `TRACK_MEMORY` flag, which the
    /// standard allocators read (spec §12.10, §14.2). Only the root manifest's counts.
    pub track_memory: bool,
    /// `check_trusted = true`: a debug build also checks that a function keeps the memory
    /// its elements own when its `kills` clause says it does (spec §6.7, T-0116). It walks
    /// every element on each call, so it is for test runs; it turns `track_memory` on.
    pub check_trusted: bool,
    /// `check_overflow = true`: a release build stops at a sum that does not fit its type, as
    /// every debug build does (spec §5.1, D-0063). The root manifest's holds for the whole
    /// program, a dependency's for that module's code alone.
    pub check_overflow: bool,
    /// `regions = false`: every value goes on the heap, and the compiler places no memory
    /// (spec §14.6). On by default; only the root manifest's counts.
    pub regions: bool,
    /// `[build.target.web] asyncify = false`: a web build without Emscripten's Asyncify, for a
    /// game that hands the browser its frame function itself (spec §3.1, T-0500). On by
    /// default, so a loop that never returns still lets the page draw. The root's counts.
    pub asyncify: bool,
    /// `[build] files = ["assets"]`: files and folders, relative to the manifest, that go
    /// with the program, read with `File` at the same relative paths on every target: a page
    /// carries them, and a desktop build copies them beside the program, which starts in its
    /// own folder (spec §3.1, §16.5; T-0505, T-0716). The root's counts.
    pub files: Vec<String>,
    /// `[build.target.windows] console = false`: a Windows program of the GUI subsystem,
    /// which opens no console window beside its own; a panic is shown in a message box when
    /// it has no stream to write to (spec §3.1, §16.5; T-0538). True by default. The root's
    /// counts.
    pub console: bool,
    /// `[build] init = "MyLib_Init"` and `shutdown = "MyLib_Shutdown"`: the names of the two
    /// C functions that set a library up and take it down, with where each is written; made
    /// from the module's name when not given ([`Module::setup_names`], spec §15.5, T-0083).
    pub init: Option<(String, Span)>,
    pub shutdown: Option<(String, Span)>,
}

/// The flags the compiler defines in every package, set from the build mode and the host
/// (spec §12.10). A package may not declare one of these itself.
pub const BUILTIN_FLAGS: &[&str] = &[
    "DEBUG",
    "RELEASE",
    "SHIPPING",
    "OS_WINDOWS",
    "OS_LINUX",
    "OS_MACOS",
    "OS_WEB",
    "POINTER_32",
    "POINTER_64",
];

/// `NAME = false` or `NAME = { default = false, doc = "…" }` under `[flags]` (spec §12.10).
#[derive(Debug, Clone)]
pub struct FlagDecl {
    pub name: String,
    pub span: Span,
    pub default: bool,
    pub doc: Option<String>,
}

impl Default for BuildConfig {
    fn default() -> Self {
        BuildConfig {
            cpp_standard: "c++17".to_owned(),
            cxx: None,
            cc: None,
            output: OutputKind::Executable,
            optimize: Optimize::Debug,
            type_info: TypeInfo::Used,
            track_memory: false,
            check_trusted: false,
            check_overflow: false,
            regions: true,
            asyncify: true,
            files: Vec::new(),
            console: true,
            init: None,
            shutdown: None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutputKind {
    Executable,
    StaticLib,
    SharedLib,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Optimize {
    Debug,
    Release,
    Shipping,
}

/// How much of the type table to emit (spec §13.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TypeInfo {
    None,
    Used,
    All,
}

/// A module's C and C++ settings: its `[cpp]` table and the libraries it vendors (spec
/// §15.1). Paths are resolved against the manifest's directory when it is read, and the
/// host target's sections are already folded in.
#[derive(Debug, Clone, Default)]
pub struct CppConfig {
    pub include_dirs: Vec<PathBuf>,
    pub defines: Vec<String>,
    pub lib_dirs: Vec<PathBuf>,
    pub link_libs: Vec<String>,
    /// `frameworks = ["Cocoa", "IOKit"]` — macOS only, where a system library is a
    /// framework and `-lCocoa` finds nothing. Linked as `-framework <name>`; ignored on
    /// every other platform, so a recipe names them in a `[….target.macos]` section
    /// (spec §15.1).
    pub frameworks: Vec<String>,
    pub libs: Vec<CppLib>,
    /// `[cpp.instantiate]`: the C++ type to instantiate, and the Dazzle name to import it
    /// under — `("std::vector<float>", "StdVecF32")` (spec §15.4).
    pub instantiate: Vec<(String, String)>,
}

/// A C or C++ library vendored as source and compiled by `dz`, from a `[cpp.libs.<name>]`
/// recipe (spec §15.1). One with no `sources` is header-only, or ships its binaries.
#[derive(Debug, Clone)]
pub struct CppLib {
    pub name: String,
    /// The recipe's table header, which a build failure points at.
    pub name_span: Span,
    pub sources: Vec<PathBuf>,
    /// `header = "RGFW.h"` — a single-header library. Its declarations are in the header
    /// and its definitions appear only where the implementation macro is defined, so `dz`
    /// compiles one translation unit of its own that includes it with this recipe's
    /// `defines` in force (spec §15.1). A list, `header = ["sokol_gfx.h", "sokol_gl.h"]`,
    /// is several that depend on each other, included in order in that one unit (T-0093).
    pub headers: Vec<PathBuf>,
    pub include_dirs: Vec<PathBuf>,
    pub defines: Vec<String>,
    pub lib_dirs: Vec<PathBuf>,
    pub link_libs: Vec<String>,
    /// See [`CppConfig::frameworks`].
    pub frameworks: Vec<String>,
    /// `flags = ["-mavx2"]`, passed to the compiler for **this library's** sources, after the
    /// ones `dz` chooses, so a recipe can say something `defines` and `include_dirs` cannot
    /// (spec §15.1); never a fetched package's (`flags_are_its_own`).
    ///
    /// `language = "objective-c"` is here too, as the `-x objective-c` it is. raylib's
    /// `rglfw.c` includes GLFW's Cocoa backend, which is Objective-C, so on macOS that one
    /// translation unit has to be compiled as Objective-C even though it is named `.c`.
    /// raylib's own Makefile does the same thing.
    ///
    /// Only a vendored library's, never the generated code's: invariant 7 says Dazzle's own
    /// output must compile warning-clean under a fixed set of flags, and that is not
    /// something a manifest gets to weaken.
    pub flags: Vec<String>,
    /// `import = ["raylib.h"]`: the header Dazzle code sees of this library, as a
    /// `cpp = "…"` dependency names it (spec §15.1).
    pub import: Vec<(String, Span)>,
    /// The targets this build is not for whose own tables have an `import`: a recipe with only
    /// those has nothing for Dazzle code to see here, and is no mistake (spec §15.1, T-1098).
    pub imports_for: Vec<String>,
    /// `keeps = ["ma_device_init"]`: the recipe vouches for the library's functions, and
    /// names the ones that keep a pointer past the call, which stay `unsafe` to call. `None`
    /// when the key is absent: then a function taking a pointer is `unsafe` to call, and
    /// one taking only values is safe either way (spec §15.2, D-0094 point 6).
    pub keeps: Option<Vec<(String, Span)>>,
    /// `thread_safe = true`, or `thread_safe = ["f", "g"]`: which of the library's functions
    /// may be called from any thread at once. The rest are `#[main_thread]` (spec §15.1,
    /// §22.5), as raylib's and SDL's must be.
    pub thread_safe: ThreadSafe<(String, Span)>,
    /// `frees = ["free_person"]`, or `["pool_free(obj)"]`: functions that free the pointer
    /// they are given, the first pointer parameter or the one named. A handle given to one
    /// is gone, as a moved value is (spec §15.1, T-0378).
    pub frees: Vec<(String, Span)>,
    /// `spans = ["fill_n(out, n)"]`: a pointer parameter and the length of what it points
    /// at, which Dazzle passes as one slice (spec §15.1, T-0378).
    pub spans: Vec<(String, Span)>,
    /// `same_thread = ["glfwSetKeyCallback", "sapp_desc.frame_cb"]`: the callbacks the
    /// library calls back only on the thread that called it, named by the function that
    /// takes one or the field that holds one. Every other callback may run on any thread
    /// (spec §15.1, §22.5, D-0151).
    pub same_thread: Vec<(String, Span)>,
    /// `static_text = ["glGetString", "SDL_GetPlatform"]`: functions whose text lives as
    /// long as the program and never changes, so their result is a `const &str` (spec
    /// §15.1, T-0421). A function not named returns `^cstr`: SDL overwrites
    /// `SDL_GetError`'s text on the next error, and nothing in the header says which is which.
    pub static_text: Vec<(String, Span)>,
    /// `owns = ["make_person", "SDL_CreateWindow"]`: functions whose pointer result is the
    /// caller's, to free, so an `own` field may take it with no `unsafe` (spec §6.3, §15.1,
    /// T-0616). Nothing in a header tells a creator from a getter, whose result its library
    /// still owns, and a getter's stored as an owner is freed twice.
    pub owns: Vec<(String, Span)>,
    /// `send = ["SDL_AudioStream"]`: the library's types that may be given to another thread,
    /// so a struct that owns one behind a pointer is `Send` (spec §15.1, §22.2, D-0236).
    pub send: Vec<(String, Span)>,
    /// `tags = { "SDL_Event.type" = { key = ["SDL_EVENT_KEY_DOWN"] } }`: which member of a C
    /// union its tag says is there (spec §15.1, D-0237).
    pub tags: Vec<TagKey>,
    /// `rename = { match = "match_", "Style.in" = "in_" }`: what Dazzle calls a name of the
    /// header's that it cannot write, or that a program would rather not (spec §15.1, T-1036).
    /// The recipe's other keys, and every program, use the new name.
    pub rename: Vec<Rename>,
    /// `uses = ["sdl3"]`: recipes of the same manifest, or of a module it depends on, whose
    /// headers this library's sources include, so they are compiled with those recipes'
    /// include dirs and shared defines. ImGui's SDL3 backend includes `SDL3/SDL.h`, which
    /// only SDL's CMake install provides, at a path that depends on the build's
    /// configuration; raygui's binding builds raygui against the raylib binding's recipe
    /// (spec §15.1).
    pub uses: Vec<(String, Span)>,
    /// `cmake = "vendor/SDL"`: a library built by its own CMake rather than from `sources`
    /// (spec §15.1, D-0090). Its include dirs, link libraries and the fields below come
    /// from what the build installed, read when the workspace is loaded.
    pub cmake: Option<CmakeBuild>,
    /// Defines that every user of the library's headers needs, from its install's
    /// pkg-config `Cflags`. Shared like `[cpp]`'s, unlike `defines` above.
    pub shared_defines: Vec<String>,
    /// The rest of an install's link line: `-pthread`, a `-Wl,` option.
    pub link_flags: Vec<String>,
}

/// One entry of a recipe's `rename`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rename {
    pub from: String,
    pub from_span: Span,
    pub to: String,
    pub to_span: Span,
}

/// Everything the final link needs, gathered from the whole dependency graph.
#[derive(Debug, Clone, Default)]
pub struct LinkInputs {
    pub dirs: Vec<PathBuf>,
    pub libs: Vec<String>,
    /// macOS frameworks, linked as `-framework <name>`. Empty everywhere else.
    pub frameworks: Vec<String>,
    /// Passed as they are, after the libraries: a CMake install's `-pthread` (spec §15.1).
    pub flags: Vec<String>,
}

/// What the preprocessor is given for one module's C++: see [`Workspace::cpp_flags`].
#[derive(Debug, Clone, Default)]
pub struct CppFlags {
    pub include_dirs: Vec<PathBuf>,
    pub defines: Vec<String>,
}

/// The language a vendored source is compiled as, decided by its extension.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SourceLang {
    C,
    Cpp,
}

pub fn source_language(path: &Path) -> Option<SourceLang> {
    match path.extension()?.to_str()? {
        "c" => Some(SourceLang::C),
        "cc" | "cpp" | "cxx" => Some(SourceLang::Cpp),
        _ => None,
    }
}

/// The platforms a `[cpp.target.<os>]` section may name (spec §15.1).
pub const TARGETS: &[&str] = &["windows", "linux", "macos", "web"];

/// What a build is for (spec §12.10, D-0157): the machine `dz` runs on, or the web. A
/// manifest's `target.<os>` tables and the `OS_*` and `POINTER_*` flags follow it, not the
/// host, so a web build on Windows reads `[cpp.libs.<name>.target.web]` and has `OS_WEB` on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Target {
    /// The machine `dz` runs on.
    #[default]
    Host,
    /// A browser, through Emscripten: WebAssembly with 32-bit pointers.
    Web,
}

impl Target {
    /// The names `--target` takes: `web`, or the host's own name, which is the default.
    pub fn named(name: &str) -> Option<Target> {
        match name {
            "web" => Some(Target::Web),
            _ if name == host_target() => Some(Target::Host),
            _ => None,
        }
    }

    /// The names `--target` takes, for a message that lists them.
    pub fn names() -> Vec<&'static str> {
        vec![host_target(), "web"]
    }

    /// Its operating system, as a manifest's `target.<os>` tables name it (spec §15.1).
    pub fn os(self) -> &'static str {
        match self {
            Target::Host => host_target(),
            Target::Web => "web",
        }
    }

    /// The `#if` flag of its operating system: exactly one is on.
    pub fn os_flag(self) -> &'static str {
        match self.os() {
            "windows" => "OS_WINDOWS",
            "macos" => "OS_MACOS",
            "web" => "OS_WEB",
            _ => "OS_LINUX",
        }
    }

    /// The width of a pointer, and of `usize`, in bits.
    pub fn pointer_bits(self) -> u32 {
        match self {
            Target::Host if cfg!(target_pointer_width = "64") => 64,
            Target::Host => 32,
            Target::Web => 32,
        }
    }

    /// The `#if` flag of its pointer width: exactly one is on.
    pub fn pointer_flag(self) -> &'static str {
        if self.pointer_bits() == 64 {
            "POINTER_64"
        } else {
            "POINTER_32"
        }
    }

    /// What makes libclang read a header as this target's compiler does (T-0020): nothing for
    /// the host, which libclang reads by its own default; for the web, Emscripten's triple
    /// and the C library it builds against, which `emcc --cflags` names. Without Emscripten,
    /// as the host: the triple alone would find no C library at all, so `std`'s own
    /// `stdlib.h` would not import, and `dz check --target web` and `dz c --target web`
    /// need no Emscripten. Only a build compiles what was read, and a build has Emscripten.
    /// Asked once a process.
    pub fn clang_args(self) -> Vec<String> {
        match self {
            Target::Host => Vec::new(),
            Target::Web => {
                static WEB: std::sync::OnceLock<Vec<String>> = std::sync::OnceLock::new();
                WEB.get_or_init(|| {
                    let asked = find_emcc().and_then(|emcc| {
                        let out = std::process::Command::new(emcc).arg("--cflags").output().ok()?;
                        out.status
                            .success()
                            .then(|| target_args(&String::from_utf8_lossy(&out.stdout)))
                    });
                    asked.filter(|args| !args.is_empty()).unwrap_or_default()
                })
                .clone()
            }
        }
    }
}

/// From what a compiler says it gives clang, the arguments that place a parse on its target:
/// the triple, the sysroot, and the include folders it adds there (`-Xclang
/// -iwithsysroot…`). Code generation's options (`-mllvm`, `-fignore-exceptions`) are left
/// out: libclang only reads.
fn target_args(cflags: &str) -> Vec<String> {
    let mut out = Vec::new();
    let words = shell_words(cflags);
    let mut words = words.iter().map(String::as_str);
    while let Some(w) = words.next() {
        match w {
            "-target" | "--target" => {
                if let Some(t) = words.next() {
                    out.push(format!("--target={t}"));
                }
            }
            "-Xclang" => {
                if let Some(a) = words.next().filter(|a| a.starts_with("-i")) {
                    out.extend(["-Xclang".to_owned(), a.to_owned()]);
                }
            }
            w if w.starts_with("--target=") || w.starts_with("--sysroot=") => {
                out.push(w.to_owned())
            }
            _ => {}
        }
    }
    out
}

/// `text` cut into words as a shell reads a command line: at whitespace, except inside
/// `'…'` or `"…"`, whose quotes are not part of the word. `emcc --cflags` quotes every
/// argument with a backslash or a space in it on Windows, `'--sysroot=C:\…\sysroot'`, and
/// a word kept with its quotes named no folder libclang could read (T-0734). A backslash
/// is a path's on Windows, so it escapes nothing.
fn shell_words(text: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut word = String::new();
    let mut in_word = false;
    let mut quote: Option<char> = None;
    for c in text.chars() {
        match quote {
            Some(q) if c == q => quote = None,
            Some(_) => word.push(c),
            None if c == '\'' || c == '"' => {
                quote = Some(c);
                in_word = true;
            }
            None if c.is_whitespace() => {
                if in_word {
                    words.push(std::mem::take(&mut word));
                    in_word = false;
                }
            }
            None => {
                word.push(c);
                in_word = true;
            }
        }
    }
    if in_word {
        words.push(word);
    }
    words
}

#[cfg(test)]
mod target_args_tests {
    /// What Emscripten 7's `emcc --cflags` printed: libclang gets the triple, the sysroot and
    /// its include folders, and none of code generation's options.
    #[test]
    fn a_header_is_read_with_the_targets_triple_and_c_library() {
        let cflags = "-target wasm32-unknown-emscripten -fignore-exceptions -mllvm \
                      -combiner-global-alias-analysis=false -mllvm -enable-emscripten-sjlj \
                      -mllvm -disable-lsr --sysroot=/sdk/sysroot -Xclang \
                      -iwithsysroot/include/fakesdl -Xclang -iwithsysroot/include/compat\n";
        assert_eq!(
            super::target_args(cflags),
            [
                "--target=wasm32-unknown-emscripten",
                "--sysroot=/sdk/sysroot",
                "-Xclang",
                "-iwithsysroot/include/fakesdl",
                "-Xclang",
                "-iwithsysroot/include/compat",
            ]
        );
        assert_eq!(super::Target::Host.clang_args(), Vec::<String>::new());
    }

    /// What it printed on Windows, its arguments with backslashes quoted, and a sysroot under
    /// a folder with a space in its name: the quotes are the shell's, not the path's (T-0734).
    #[test]
    fn quoted_arguments_from_windows_are_read_without_their_quotes() {
        let cflags = "-target wasm32-unknown-emscripten -mllvm -disable-lsr \
                      '--sysroot=C:\\Users\\Ana Lima\\emsdk\\upstream\\emscripten\\cache\\sysroot' \
                      -Xclang '-iwithsysroot/include\\fakesdl' -Xclang \"-iwithsysroot/include\\compat\"\r\n";
        assert_eq!(
            super::target_args(cflags),
            [
                "--target=wasm32-unknown-emscripten",
                "--sysroot=C:\\Users\\Ana Lima\\emsdk\\upstream\\emscripten\\cache\\sysroot",
                "-Xclang",
                "-iwithsysroot/include\\fakesdl",
                "-Xclang",
                "-iwithsysroot/include\\compat",
            ]
        );
    }
}

/// Emscripten's C compiler: `emcc` on the `PATH`, else in the SDK `EMSDK` names, where its
/// `emsdk_env` script points. `None` when neither has one: `dz` does not ship Emscripten.
pub fn find_emcc() -> Option<PathBuf> {
    let names: &[&str] = if cfg!(windows) { &["emcc.bat", "emcc.exe", "emcc"] } else { &["emcc"] };
    let on_path = std::env::var_os("PATH").and_then(|path| {
        std::env::split_paths(&path)
            .find_map(|dir| names.iter().map(|n| dir.join(n)).find(|p| p.is_file()))
    });
    on_path.or_else(|| {
        let sdk = PathBuf::from(std::env::var_os("EMSDK").filter(|s| !s.is_empty())?);
        let dir = sdk.join("upstream").join("emscripten");
        names.iter().map(|n| dir.join(n)).find(|p| p.is_file())
    })
}

/// The root manifest's `[build] target`, the host without one. Read ahead of the manifest
/// itself, whose `target.<os>` tables depend on it; its mistakes are reported when the
/// manifest is read (`build_config`), so a manifest that cannot be read here is the host's.
fn manifest_target(manifest: &Path) -> Target {
    match manifest_build(manifest, "target").as_deref() {
        Some("web") => Target::Web,
        _ => Target::Host,
    }
}

/// What the project at `entry`, a folder or its manifest, says it builds, read ahead of
/// analysis: whether there is a program for `dz run` to run (spec §15.5, T-0083).
pub fn build_output(entry: &Path) -> OutputKind {
    let manifest = if entry.is_dir() { entry.join("dazzle.toml") } else { entry.to_owned() };
    match manifest_build(&manifest, "output").as_deref() {
        Some("static-lib") => OutputKind::StaticLib,
        Some("shared-lib") => OutputKind::SharedLib,
        _ => OutputKind::Executable,
    }
}

/// How the project at `entry` is optimised: `named` by the command, else as its manifest says.
pub fn build_optimize(entry: &Path, named: Option<Optimize>) -> Optimize {
    let manifest = if entry.is_dir() { entry.join("dazzle.toml") } else { entry.to_owned() };
    named.unwrap_or_else(|| match manifest_build(&manifest, "optimize").as_deref() {
        Some("release") => Optimize::Release,
        Some("shipping") => Optimize::Shipping,
        _ => Optimize::Debug,
    })
}

/// Whether the manifest of the project at `entry` names the C compiler it is built with here.
pub fn names_c_compiler(entry: &Path) -> bool {
    let manifest = if entry.is_dir() { entry.join("dazzle.toml") } else { entry.to_owned() };
    let here = format!("build.target.{}", host_target());
    ["build", &here].iter().any(|t| manifest_key(&manifest, t, "cc", |_| Some(())).is_some())
}

/// The files and folders that go with the program of the project at `entry`, `[build] files`, as
/// its manifest names them.
pub fn build_files(entry: &Path) -> Vec<String> {
    let manifest = if entry.is_dir() { entry.join("dazzle.toml") } else { entry.to_owned() };
    let files = manifest_build_key(&manifest, "files", |v| match v {
        toml::Value::Array(all, _) => {
            Some(all.iter().filter_map(as_str).map(str::to_owned).collect())
        }
        _ => None,
    });
    files.unwrap_or_default()
}

/// A text under a manifest's `[build]`, with nothing said of a manifest that is wrong: loading
/// it says that.
fn manifest_build(manifest: &Path, key: &str) -> Option<String> {
    manifest_build_key(manifest, key, |v| as_str(v).map(str::to_owned))
}

fn manifest_build_key<T>(
    manifest: &Path,
    key: &str,
    read: impl Fn(&toml::Value) -> Option<T>,
) -> Option<T> {
    manifest_key(manifest, "build", key, read)
}

fn manifest_key<T>(
    manifest: &Path,
    table: &str,
    key: &str,
    read: impl Fn(&toml::Value) -> Option<T>,
) -> Option<T> {
    let text = std::fs::read_to_string(manifest).ok()?;
    let mut map = SourceMap::new();
    let id = map.add(manifest.to_owned(), text.clone());
    let doc = toml::parse(id, &text, &mut Diagnostics::new());
    doc.table(table).and_then(|t| t.get(key)).and_then(read)
}

/// What a build of the project at `entry` (a `dazzle.toml`, or a folder holding one) is for:
/// `named` by the command, else its `[build] target`, else the host.
pub fn build_target(entry: &Path, named: Option<Target>) -> Target {
    named.unwrap_or_else(|| {
        manifest_target(&if entry.is_dir() { entry.join("dazzle.toml") } else { entry.to_owned() })
    })
}

/// The machine `dz` runs on, as a manifest's `target.<os>` tables name it.
pub fn host_target() -> &'static str {
    if cfg!(target_os = "windows") {
        "windows"
    } else if cfg!(target_os = "macos") {
        "macos"
    } else if cfg!(target_os = "linux") {
        "linux"
    } else {
        "unknown"
    }
}

impl Workspace {
    /// The include dirs and defines one module's C++ is compiled with, and its imported
    /// headers are parsed with: the include dirs of its own `[cpp]` and of every library it
    /// vendors, the defines of its `[cpp]` alone, and the same from everything it depends
    /// on. They travel down the dependency graph because a header means what the defines
    /// say, and every module that includes it has to agree — which is also what lets a
    /// Dazzle module wrapping a library carry the recipe for its users (spec §15.1).
    pub fn cpp_flags(&self, id: ModuleId) -> CppFlags {
        let mut out = CppFlags::default();
        for m in self.reachable(id) {
            let cpp = &self.module(m).cpp;
            let dirs = cpp.include_dirs.iter().chain(cpp.libs.iter().flat_map(|l| &l.include_dirs));
            for dir in dirs {
                // Spelt one way however the project was named on the command line (T-0757):
                // `dz build` in the project and `dz build C:\...\project`, which the editor's
                // F5 runs, gave each folder two spellings, two keys for every cache built from
                // these flags, and the C++ wrappers compiled again, minutes of them.
                let dir = absolute(dir);
                if !out.include_dirs.contains(&dir) {
                    out.include_dirs.push(dir);
                }
            }
            // A library's own `defines` are not among them: they build *its* sources. A
            // single-header library is the reason — `RGFW_IMPLEMENTATION` compiles the
            // implementation into the one source that asks for it, and defining it for
            // every translation unit that includes the header would define every symbol
            // again, which the linker rejects. A define that has to be shared belongs in
            // `[cpp]`, as §15.1's `JPH_PROFILE_ENABLED` is.
            // A CMake install's own `Cflags` defines are the exception: they are what its
            // headers need to mean the right thing, so they go wherever the headers go.
            for d in cpp.defines.iter().chain(cpp.libs.iter().flat_map(|l| &l.shared_defines)) {
                if !out.defines.contains(d) {
                    out.defines.push(d.clone());
                }
            }
        }
        out
    }

    /// The recipe `name` of `module`'s manifest, or of a dependency's that carries it for its
    /// users (spec §15.1): the first one found, nearest first.
    fn recipe(&self, module: ModuleId, name: &str) -> Option<&CppLib> {
        std::iter::once(module)
            .chain(self.module(module).deps.iter().map(|d| d.module))
            .find_map(|m| self.module(m).cpp.libs.iter().find(|l| l.name == name))
    }

    /// The other targets `key`, a `cpp = "…"` dependency of `module`, is a header's module on,
    /// where its recipe imports none for this one (spec §15.1, T-1098).
    pub fn imported_for(&self, module: ModuleId, key: &str) -> &[String] {
        let dep = self.module(module).cpp_deps.iter().find(|d| d.alias == key);
        dep.and_then(|d| self.recipe(module, &d.recipe))
            .filter(|r| r.import.is_empty())
            .map_or(&[], |r| &r.imports_for)
    }

    /// The template instantiations one module's imports should produce: its own, and those
    /// of everything it depends on, so a Dazzle module wrapping a C++ library can name the
    /// instantiations its users need (spec §15.4, and the same reasoning as `cpp_flags`).
    pub fn cpp_instantiate(&self, id: ModuleId) -> Vec<(String, String)> {
        let mut out: Vec<(String, String)> = Vec::new();
        for m in self.reachable(id) {
            for pair in &self.module(m).cpp.instantiate {
                if !out.iter().any(|(_, name)| *name == pair.1) {
                    out.push(pair.clone());
                }
            }
        }
        out
    }

    /// Library search directories, libraries, and macOS frameworks to link — from every
    /// module the root reaches, each once.
    pub fn link_inputs(&self) -> LinkInputs {
        let (mut dirs, mut libs, mut frameworks) = (Vec::new(), Vec::new(), Vec::new());
        let mut flags: Vec<String> = Vec::new();
        for m in self.reachable(self.root) {
            let cpp = &self.module(m).cpp;
            for f in cpp.libs.iter().flat_map(|l| &l.link_flags) {
                if !flags.contains(f) {
                    flags.push(f.clone());
                }
            }
            for f in cpp.libs.iter().flat_map(|l| &l.frameworks).chain(&cpp.frameworks) {
                if !frameworks.contains(f) {
                    frameworks.push(f.clone());
                }
            }
            let module_dirs = cpp.libs.iter().flat_map(|l| &l.lib_dirs).chain(&cpp.lib_dirs);
            for d in module_dirs {
                if !dirs.contains(d) {
                    dirs.push(d.clone());
                }
            }
            for l in cpp.libs.iter().flat_map(|l| &l.link_libs).chain(&cpp.link_libs) {
                if !libs.contains(l) {
                    libs.push(l.clone());
                }
            }
        }
        LinkInputs { dirs, libs, frameworks, flags }
    }

    /// Every vendored library the root reaches, with the module whose manifest declares it.
    pub fn cpp_libs(&self) -> Vec<(&Module, &CppLib)> {
        self.reachable(self.root)
            .into_iter()
            .flat_map(|m| {
                let module = self.module(m);
                module.cpp.libs.iter().map(move |l| (module, l))
            })
            .collect()
    }

    /// `id` and every module it depends on, directly or not, each once and `id` first.
    pub fn reachable(&self, id: ModuleId) -> Vec<ModuleId> {
        let mut out = Vec::new();
        let mut stack = vec![id];
        while let Some(m) = stack.pop() {
            if out.contains(&m) {
                continue;
            }
            out.push(m);
            for d in self.module(m).deps.iter().rev() {
                stack.push(d.module);
            }
        }
        out
    }
}

#[derive(Debug, Clone)]
pub struct Dependency {
    /// The key in `[dependencies]`: the name every file of this module reaches it by
    /// (spec §3.2).
    pub alias: String,
    pub alias_span: Span,
    pub module: ModuleId,
    /// True for the standard library when the manifest does not list it. The module still
    /// depends on it — the language's own constructs are written in it — but cannot name
    /// anything in it (spec §3.2, §14.4).
    pub implicit: bool,
    /// `flags = ["PROFILE"]`: the dependency's flags this module turns on (spec §12.10).
    pub flags: Vec<(String, Span)>,
    /// `open = true`: its exports are also written bare (spec §3.2).
    pub open: bool,
    /// `pub = true`: modules depending on this one reach it as `this::alias` (spec §3.2).
    pub public: bool,
    /// `export = ["Color", "DrawText"]`: the dependency's declarations this module exports,
    /// which its own dependents reach under its name, `rl::Color`, though the dependency is
    /// private (spec §3.2, D-0174).
    pub export: Vec<(String, Span)>,
    /// The value that says where it comes from — `"../libs/math"`, `"raylib"` — which an
    /// editor makes a link (spec §17.4). The key's span for `std`, a dummy for an implicit one.
    pub source_span: Span,
}

/// `rl = { cpp = "raylib" }`: the header of this module's `[cpp.libs.raylib]` recipe, as a
/// dependency (spec §15.1). It becomes a [`Dependency`] once the driver has read the header,
/// which needs every module's include dirs, so the loader only records it.
#[derive(Debug, Clone)]
pub struct CppDep {
    pub alias: String,
    pub alias_span: Span,
    pub recipe: String,
    pub recipe_span: Span,
    pub open: bool,
    pub public: bool,
    /// `export = ["Color", "DrawText"]`: the dependency's declarations this module exports,
    /// which its own dependents reach under its name, `rl::Color`, though the dependency is
    /// private (spec §3.2, D-0174).
    pub export: Vec<(String, Span)>,
}

/// `shapes = { via = "rl::shapes" }`: a public dependency of a dependency, named here
/// (spec §3.2). Resolved by name resolution, which walks the path through the keys.
#[derive(Debug, Clone)]
pub struct ViaDep {
    pub alias: String,
    pub alias_span: Span,
    /// The path's segments: `["rl", "shapes"]`.
    pub path: Vec<String>,
    pub path_span: Span,
    pub open: bool,
    pub public: bool,
    /// `export = ["Color", "DrawText"]`: the dependency's declarations this module exports,
    /// which its own dependents reach under its name, `rl::Color`, though the dependency is
    /// private (spec §3.2, D-0174).
    pub export: Vec<(String, Span)>,
}

/// `imgui = { cpp = "imgui", namespaces = ["ImGui"] }`: a C++ namespace of an imported
/// header named bare, `ImGui::Begin`, in every file of this module (spec §15.2).
#[derive(Debug, Clone)]
pub struct LiftedNamespace {
    /// The namespace's path inside the header: `["ImGui"]`, `["b2", "detail"]`.
    pub path: Vec<String>,
    /// Where the string is in the manifest.
    pub span: Span,
    /// The dependency key whose header holds it.
    pub dep: String,
}

impl LiftedNamespace {
    /// The name code writes it by: the path's last segment.
    pub fn name(&self) -> &str {
        self.path.last().map(String::as_str).unwrap_or_default()
    }
}

/// `Vec2 = "std"` under `[names]`: which opened dependency a bare name means (spec §3.2).
#[derive(Debug, Clone)]
pub struct NamePick {
    pub name: String,
    pub name_span: Span,
    /// A dependency key of this module.
    pub dep: String,
    pub dep_span: Span,
}

#[derive(Debug)]
pub struct Module {
    pub id: ModuleId,
    /// Declared name, which may contain `::` to place the module in a namespace.
    pub name: String,
    pub name_span: Span,
    pub version: String,
    pub root_dir: PathBuf,
    pub manifest: FileId,
    pub manifest_path: PathBuf,
    /// Source files, in a deterministic order.
    pub sources: Vec<PathBuf>,
    /// The standard library's sources as they went into the source map, one for each of
    /// `sources`; empty for every other module, whose files analysis reads itself. They go
    /// in before any manifest, so they have the same ids in every analysis — which is what
    /// lets the checked standard library be reused from one analysis to the next.
    pub embedded_files: Vec<FileId>,
    pub deps: Vec<Dependency>,
    /// `cpp = "…"` dependencies not yet read; see [`CppDep`].
    pub cpp_deps: Vec<CppDep>,
    pub via_deps: Vec<ViaDep>,
    /// `[names]` (spec §3.2).
    pub names: Vec<NamePick>,
    /// The C++ namespaces its `cpp` dependencies lift to bare names (spec §15.2).
    pub namespaces: Vec<LiftedNamespace>,
    /// The flags this package declares under `[flags]` (spec §12.10).
    pub flags: Vec<FlagDecl>,
    pub build: BuildConfig,
    pub cpp: CppConfig,
    /// Its `dazzle` line, and where that is (spec §3.1, D-0195); `None` when it has none.
    pub dazzle: Option<(compat::Wanted, Span)>,
    /// Set only on the **standard library** (spec §14.4): its sources are carried by the
    /// compiler rather than read from disk, under pseudo-paths, so ordering, spans and
    /// diagnostics all work exactly as they do for real files.
    pub embedded: bool,
    /// Set on a module that is an imported C or C++ header (spec §15.1). Its declarations
    /// come from libclang rather than from Dazzle source, and nothing is generated for it:
    /// its names are the header's own.
    pub foreign: Option<Foreign>,
}

impl Module {
    /// Whether this module, as the root, builds a library for C and not a program.
    pub fn is_library(&self) -> bool {
        self.build.output != OutputKind::Executable
    }

    /// What C calls to set the library up and to take it down (spec §15.5).
    pub fn setup_names(&self) -> (String, String) {
        let (init, shutdown) = cname::default_setup(&self.name);
        let given = |g: &Option<(String, Span)>| g.as_ref().map(|(n, _)| n.clone());
        (given(&self.build.init).unwrap_or(init), given(&self.build.shutdown).unwrap_or(shutdown))
    }
}

/// What an imported header's module holds.
#[derive(Debug)]
pub struct Foreign {
    pub header: std::sync::Arc<dz_cppimport::Header>,
    /// `header.files` as they were added to the source map, so a declaration's span points
    /// into the header it came from.
    pub files: Vec<FileId>,
    /// What the recipe vouches for (spec §15.2).
    pub trust: Trust,
    /// The folders and defines the header was read with, the importing module's: what its
    /// C++ wrappers are compiled with, and keyed by (T-0757).
    pub flags: CppFlags,
}

/// Which of a header's functions are safe to call. One taking only values always is; one
/// taking a pointer, a reference or a C++ receiver is only when a recipe vouched for the
/// library with `keeps` and did not list it there (spec §15.2, D-0094 point 6).
#[derive(Debug, Clone, Default)]
pub struct Trust {
    /// The recipe's name, which a refused call names.
    pub recipe: String,
    /// `None` when no recipe vouched; otherwise the functions listed in `keeps`, written as
    /// Dazzle names them: `ma_device_init`, `JPH::BodyInterface::SetUserData`.
    pub keeps: Option<Vec<String>>,
    /// The functions a recipe says may run on any thread (spec §15.1, §22.5).
    pub thread_safe: ThreadSafe<String>,
    /// `frees`: each function, as `keeps` names it, and the index of the parameter it frees
    /// (spec §15.1, T-0378).
    pub frees: Vec<(String, usize)>,
    /// `spans`: each function, and the indexes of its pointer and its length parameter
    /// (spec §15.1, T-0378).
    pub spans: Vec<(String, usize, usize)>,
    /// `same_thread`: functions as `keeps` names them, and fields as `Type.field`, whose
    /// callbacks run on the calling thread (spec §15.1, D-0151).
    pub same_thread: Vec<String>,
    /// `static_text`: functions as `keeps` names them, whose text result is a `const &str`
    /// (spec §15.1, T-0421).
    pub static_text: Vec<String>,
    /// `owns`: functions as `keeps` names them, whose pointer result is the caller's
    /// (spec §6.3, §15.1, T-0616).
    pub owns: Vec<String>,
    /// `send`: types, as Dazzle names them, that may be given to another thread (spec
    /// §15.1, D-0236).
    pub send: Vec<String>,
    /// `tags`: the C types a `switch` reads by their tag (spec §15.1, D-0237).
    pub tags: Vec<Tagged>,
}

/// An entry of a recipe's `tags` as it is written: the tag's path, `SDL_Event.type`, and the
/// values each member goes with, until [`tagged`] reads them by the header.
#[derive(Debug, Clone)]
pub struct TagKey {
    pub path: String,
    pub span: Span,
    pub members: Vec<TagKeyMember>,
}

#[derive(Debug, Clone)]
pub struct TagKeyMember {
    pub path: String,
    pub span: Span,
    pub values: Vec<(TagValue, Span)>,
}

#[derive(Debug, Clone)]
pub enum TagValue {
    Int(i64),
    /// A constant of the header's, as Dazzle names it.
    Name(String),
}

/// A C type a recipe gives a tag: a union whose own members hold it, `SDL_Event`, or a struct
/// with one beside a union (spec §15.2, D-0237).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tagged {
    /// The type, by [`dz_cppimport::Decl::cpp`].
    pub cpp: String,
    /// The fields from a value of it to its tag.
    pub tag: Vec<String>,
    pub members: Vec<TaggedMember>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaggedMember {
    /// The fields from a value of the type to the member. The last is the name of its `case`.
    pub path: Vec<String>,
    /// The tag's values that say the member is there, at least one.
    pub values: Vec<i128>,
}

impl TaggedMember {
    pub fn name(&self) -> &str {
        self.path.last().map_or("", String::as_str)
    }
}

impl Trust {
    /// What two recipes reading the same declarations say of them together: either one
    /// vouching is enough, and what either says keeps a pointer stays `unsafe`; what either
    /// says runs on any thread, frees a handle, pairs a length, calls back on the calling
    /// thread, lives as long as the program or is the caller's, is so (spec §15.1, §15.2).
    pub fn merge(&mut self, theirs: Trust) {
        self.thread_safe = match (std::mem::take(&mut self.thread_safe), theirs.thread_safe) {
            (ThreadSafe::All, _) | (_, ThreadSafe::All) => ThreadSafe::All,
            (ThreadSafe::Only(mut ours), ThreadSafe::Only(theirs)) => {
                for name in theirs {
                    if !ours.contains(&name) {
                        ours.push(name);
                    }
                }
                ThreadSafe::Only(ours)
            }
            (ThreadSafe::No, other) | (other, ThreadSafe::No) => other,
        };
        if let Some(theirs) = theirs.keeps {
            let keeps = self.keeps.get_or_insert_with(Vec::new);
            for name in theirs {
                if !keeps.contains(&name) {
                    keeps.push(name);
                }
            }
        }
        for f in theirs.frees {
            if !self.frees.iter().any(|g| g.0 == f.0) {
                self.frees.push(f);
            }
        }
        for f in theirs.spans {
            if !self.spans.contains(&f) {
                self.spans.push(f);
            }
        }
        for list in [
            (&mut self.same_thread, theirs.same_thread),
            (&mut self.static_text, theirs.static_text),
            (&mut self.owns, theirs.owns),
            (&mut self.send, theirs.send),
        ] {
            let (ours, theirs) = list;
            for f in theirs {
                if !ours.contains(&f) {
                    ours.push(f);
                }
            }
        }
        for t in theirs.tags {
            if !self.tags.iter().any(|u| u.cpp == t.cpp) {
                self.tags.push(t);
            }
        }
    }
}

/// A recipe's `thread_safe` (spec §15.1): none of the library's functions, every one, or the
/// ones listed, named as `keeps` names them. `N` is a name, with its span where it was read.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum ThreadSafe<N> {
    #[default]
    No,
    All,
    Only(Vec<N>),
}

impl ThreadSafe<String> {
    /// Whether the function Dazzle calls `name` may run on any thread.
    pub fn covers(&self, name: &str) -> bool {
        match self {
            ThreadSafe::No => false,
            ThreadSafe::All => true,
            ThreadSafe::Only(names) => names.iter().any(|n| n == name),
        }
    }
}

impl Workspace {
    /// Make an imported header a module of the workspace, and a dependency of `importer`
    /// under the key `dep` gave it (spec §15.1). A header two modules import with the same
    /// flags is one module: the same C declarations, named once.
    pub fn add_foreign(&mut self, importer: ModuleId, dep: &CppDep, foreign: Foreign) -> ModuleId {
        let existing = self
            .modules
            .iter()
            .find(|m| {
                m.foreign
                    .as_ref()
                    .is_some_and(|f| std::sync::Arc::ptr_eq(&f.header, &foreign.header))
            })
            .map(|m| m.id);
        let id = match existing {
            // Two recipes that read the same header with the same flags share its module.
            // Either one vouching is enough, and what either says keeps a pointer stays
            // `unsafe`.
            Some(id) => {
                let shared = self.modules[id.0 as usize].foreign.as_mut().expect("foreign");
                shared.trust.merge(foreign.trust);
                id
            }
            None => {
                let id = ModuleId(self.modules.len() as u32);
                let header_path = foreign.header.path.clone();
                self.modules.push(Module {
                    id,
                    name: dep.recipe.clone(),
                    name_span: Span::DUMMY,
                    version: String::new(),
                    root_dir: header_path.parent().map(Path::to_path_buf).unwrap_or_default(),
                    manifest: foreign.files.first().copied().unwrap_or(FileId(0)),
                    manifest_path: header_path,
                    sources: Vec::new(),
                    embedded_files: Vec::new(),
                    deps: Vec::new(),
                    cpp_deps: Vec::new(),
                    via_deps: Vec::new(),
                    names: Vec::new(),
                    namespaces: Vec::new(),
                    flags: Vec::new(),
                    build: BuildConfig::default(),
                    cpp: CppConfig::default(),
                    dazzle: None,
                    embedded: false,
                    foreign: Some(foreign),
                });
                id
            }
        };
        self.modules[importer.0 as usize].deps.push(Dependency {
            alias: dep.alias.clone(),
            alias_span: dep.alias_span,
            module: id,
            implicit: false,
            flags: Vec::new(),
            open: dep.open,
            public: dep.public,
            export: dep.export.clone(),
            source_span: dep.recipe_span,
        });
        id
    }
}

impl Workspace {
    /// Give the library `recipe` describes these names too, as its `rename` would, before its
    /// headers are read: `dz bind` tries the ones it will write (spec §15.1, T-1036).
    pub fn rename_in_recipe(&mut self, recipe: &str, names: &[(String, String)]) {
        let libs = self.modules.iter_mut().flat_map(|m| &mut m.cpp.libs);
        for lib in libs.filter(|l| l.name == recipe) {
            let at = lib.name_span;
            lib.rename.extend(names.iter().map(|(from, to)| Rename {
                from: from.clone(),
                from_span: at,
                to: to.clone(),
                to_span: at,
            }));
        }
    }

    /// Whether `module` is the project's: its root, or one reached by `path` inside the
    /// root's folder. What was fetched with git is in that folder too, under `build/deps/`, and
    /// is not (spec §17.3, T-0940).
    pub fn is_the_projects(&self, module: ModuleId) -> bool {
        let m = self.module(module);
        if module == self.root || m.embedded || m.foreign.is_some() {
            return module == self.root;
        }
        // `path = "../beside"` is in the root's folder as it is written.
        let real = |p: &Path| {
            // The folder `dz` was run in has no name.
            let p = if p.as_os_str().is_empty() { Path::new(".") } else { p };
            std::fs::canonicalize(p).unwrap_or_else(|_| normalize(p))
        };
        let (root, dir) = (real(&self.module(self.root).root_dir), real(&m.root_dir));
        dir.starts_with(&root) && !fetch::fetched_into(&root, &dir)
    }

    /// The module whose manifest carries the recipe an imported header's module came from,
    /// when `module` is one (spec §15.1). Its types count as that module's own for the
    /// orphan rule (§7.6); there is one such module, since two recipes for one library are
    /// an error.
    pub fn recipe_owner(&self, module: ModuleId) -> Option<ModuleId> {
        let foreign = self.modules.get(module.0 as usize)?;
        foreign.foreign.as_ref()?;
        self.modules
            .iter()
            .find(|m| m.foreign.is_none() && m.cpp.libs.iter().any(|l| l.name == foreign.name))
            .map(|m| m.id)
    }
}

impl Module {
    /// Look up a dependency by the alias used in `import`.
    pub fn dependency(&self, alias: &str) -> Option<&Dependency> {
        self.deps.iter().find(|d| d.alias == alias)
    }

    /// The bytes of one of this module's sources. Every phase goes through here rather
    /// than calling `std::fs::read`, so the standard library needs no special case
    /// downstream.
    pub fn read_source(&self, path: &Path) -> std::io::Result<Vec<u8>> {
        if self.embedded {
            return std_source(path).map(|t| t.as_bytes().to_vec()).ok_or_else(|| {
                std::io::Error::new(std::io::ErrorKind::NotFound, "not a standard-library file")
            });
        }
        std::fs::read(path)
    }

    /// Is this the standard library (spec §14.4)? It is emitted like any other module —
    /// `Ordering` and `String` are real types — so this is for diagnostics and for what an
    /// editor may change, not for skipping work.
    pub fn is_prelude(&self) -> bool {
        self.embedded
    }
}

#[derive(Debug)]
pub struct Workspace {
    modules: Vec<Module>,
    pub root: ModuleId,
    /// The prelude (spec §3.2, §18.23). Always present, and always module 0.
    pub prelude: ModuleId,
    /// How many modules the prelude's layer holds: the prelude, then the headers it imports.
    /// They are always the first ids, and their files the first in the source map, so a
    /// result computed for them is the same whatever project they are loaded into.
    prelude_layer: u32,
    /// See [`Workspace::layer_ends`].
    layer_ends: Vec<u32>,
    /// What the build is for: its manifests' `target.<os>` tables were read for it, and its
    /// `#if` flags follow it.
    pub target: Target,
    /// How long loading spent outside reading manifests, for `--timings`.
    pub load_times: LoadTimes,
    /// Built so that its code can be swapped while it runs (`dz dev`, T-1580): `dz_c`'s
    /// `hot.rs` says what that changes in the C.
    pub hot: bool,
    /// The parts of `std` ([`STD_PARTS`]) that this build is without, since the program names none
    /// of them (T-1614).
    pub std_unused: Vec<&'static str>,
    /// Every source pattern loading expanded, from where `dz` ran, with what it matched:
    /// what a build stamp expands again to see a file added or removed (`dz build`).
    globs: Vec<(String, Vec<PathBuf>)>,
    /// The lockfile this load wrote, if it did, which `dz` says: it is checked in.
    pub lockfile_written: Option<PathBuf>,
}

/// The parts of loading a workspace that can take far longer than reading its manifests.
#[derive(Clone, Copy, Debug, Default)]
pub struct LoadTimes {
    /// Importing C and C++ headers with libclang (spec §15.1), the standard library's
    /// `stdlib.h` included.
    pub headers: std::time::Duration,
    /// `prepare`: building and installing the libraries that have a CMake build (D-0090).
    pub prepare: std::time::Duration,
}

impl Workspace {
    /// Is `id` the prelude or a header the prelude imports? Nothing in that layer can see
    /// past it, so it can be analysed before, and without, everything else.
    pub fn in_prelude_layer(&self, id: ModuleId) -> bool {
        id.0 < self.prelude_layer
    }

    /// Where the layers the checker checks one after another end, in order, each the
    /// number of modules below it: the prelude's layer, then the imported headers, then
    /// every module but the root (T-0023). Each is closed under dependency, so nothing in
    /// a layer sees past it, and each can be checked once and kept while what it holds is
    /// unchanged. The root's is the last, and not listed.
    pub fn layer_ends(&self) -> &[u32] {
        &self.layer_ends
    }

    /// Where the layer `m` is in ends: every module below it is one `m`'s layer is checked
    /// with, and none at or past it is (T-0023, T-0429).
    pub fn layer_end(&self, m: ModuleId) -> u32 {
        self.layer_ends.iter().copied().find(|&e| m.0 < e).unwrap_or(self.modules.len() as u32)
    }

    pub fn module(&self, id: ModuleId) -> &Module {
        &self.modules[id.0 as usize]
    }

    /// Every source pattern loading expanded, from where `dz` ran, with every path it
    /// matched, folders too, sorted. Expanded again with [`glob_entries`], a different list
    /// means a file was added or removed.
    pub fn globs(&self) -> &[(String, Vec<PathBuf>)] {
        &self.globs
    }

    pub fn modules(&self) -> impl Iterator<Item = &Module> {
        self.modules.iter()
    }

    /// Every module, mutably — for `dz run --release`, which overrides the build settings
    /// the manifests wrote. One command builds one program, so a dependency must not be
    /// left at a different optimisation level than the thing that links it.
    pub fn modules_mut(&mut self) -> impl Iterator<Item = &mut Module> {
        self.modules.iter_mut()
    }

    pub fn len(&self) -> usize {
        self.modules.len()
    }

    pub fn is_empty(&self) -> bool {
        self.modules.is_empty()
    }

    /// Find a module by its declared name.
    pub fn by_name(&self, name: &str) -> Option<&Module> {
        self.modules.iter().find(|m| m.name == name)
    }
}

/// Load a workspace rooted at a `dazzle.toml`, or at a directory containing one.
///
/// Returns `None` only when the root manifest could not be read at all; every other
/// problem is reported as a diagnostic and loading continues, so one broken dependency
/// does not hide the rest.
pub fn load(entry: &Path, map: &mut SourceMap, diags: &mut Diagnostics) -> Option<Workspace> {
    load_for(entry, map, diags, None, None, true, &mut |_, _| {})
}

/// Each recipe's `uses` names a recipe of its own manifest or of a module that manifest
/// reaches through its dependencies (spec §15.1): raygui's binding builds raygui against the
/// recipe of raylib's binding, which it depends on.
fn check_uses(modules: &[Module], diags: &mut Diagnostics) {
    for m in modules {
        // The modules `m` reaches, itself first.
        let mut reached = vec![m.id];
        let mut i = 0;
        while i < reached.len() {
            let here = &modules[reached[i].0 as usize];
            for d in &here.deps {
                if !reached.contains(&d.module) {
                    reached.push(d.module);
                }
            }
            i += 1;
        }
        for lib in &m.cpp.libs {
            for (used, span) in &lib.uses {
                let found = reached
                    .iter()
                    .any(|r| modules[r.0 as usize].cpp.libs.iter().any(|l| &l.name == used));
                if !found && used != &lib.name {
                    diags.push(
                        Diagnostic::error(
                            codes::MANIFEST_BAD_VALUE,
                            format!(
                                "no recipe `[cpp.libs.{used}]` in this manifest or one it \
                                 depends on"
                            ),
                        )
                        .at(m.manifest, *span, "not a recipe here")
                        .with_help(
                            "`uses` names another `[cpp.libs.…]`, of this dazzle.toml or of a \
                             dependency's, whose headers this library's sources include (spec \
                             §15.1)",
                        ),
                    );
                }
            }
        }
    }
}

/// `dz build lone.dz`: a source file where a project goes. Read as a manifest it gave an error for
/// each of its lines, about a `[module]` table nobody left out. `dz run` and `dz check` come here
/// with a file of a project alone: any other is given a project of its own (D-0234).
fn source_for_a_project(file: &Path) -> Diagnostic {
    let (what, help) = match project_with_source(file) {
        Some(folder) => (
            "is one file of a project, and `dz` takes the project's folder",
            format!("give the folder: {}", folder.display()),
        ),
        None => (
            "is a source file, and this command takes a project's folder",
            "`dz run` and `dz check` take one file; `dz new <name>` makes a project, whose `src` \
             folder the file goes in (spec §3.1)"
                .to_owned(),
        ),
    };
    Diagnostic::error(codes::MANIFEST_MISSING, format!("{} {what}", file.display())).with_help(help)
}

/// [`load`] for one build. `optimize` overrides every manifest's `[build] optimize`, since
/// one command builds one program, and `target` the root manifest's `[build] target`: what
/// it is built for, the host when neither names one. `prepare` runs once every manifest has been read and
/// before any header is: it is where `dz` builds the libraries with a CMake build, whose
/// headers are the ones their install holds (spec §15.1, D-0090). The editor passes one
/// that does nothing. When it reports an error, loading stops there and the result is
/// `None`, since every header it should have installed would be reported missing too.
/// `online` lets a git source be fetched, and the lockfile written (spec §3.2, T-0077):
/// `dz` passes true, the editor false, so analysing a file never touches the network.
pub fn load_for(
    entry: &Path,
    map: &mut SourceMap,
    diags: &mut Diagnostics,
    optimize: Option<Optimize>,
    target: Option<Target>,
    online: bool,
    prepare: &mut dyn FnMut(&mut Workspace, &mut Diagnostics),
) -> Option<Workspace> {
    let manifest_path =
        normalize(&if entry.is_dir() { entry.join("dazzle.toml") } else { entry.to_owned() });
    if manifest_path.extension().is_some_and(|e| e == "dz") && manifest_path.is_file() {
        diags.push(source_for_a_project(&manifest_path));
        return None;
    }
    let target = target.unwrap_or_else(|| manifest_target(&manifest_path));

    let mut loader = Loader {
        map,
        diags,
        modules: Vec::new(),
        by_path: HashMap::new(),
        globs: Vec::new(),
        fetcher: None,
        target,
        not_for_this_dazzle: HashSet::new(),
        real_folders: fetch::RealFolders::default(),
    };
    let prelude = loader.add_prelude();
    // The prelude's headers are read before any project module exists, so their modules
    // and files come straight after the prelude's own and are numbered the same in every
    // analysis (see `prelude_layer`).
    let mut added: HashMap<PathBuf, FileId> = HashMap::new();
    let mut layer = Workspace {
        modules: std::mem::take(&mut loader.modules),
        root: prelude,
        prelude,
        prelude_layer: 1,
        layer_ends: Vec::new(),
        target,
        load_times: LoadTimes::default(),
        hot: false,
        std_unused: Vec::new(),
        globs: Vec::new(),
        lockfile_written: None,
    };
    let started = std::time::Instant::now();
    import_headers(&mut layer, &[prelude], &mut added, loader.map, loader.diags);
    let load_times = LoadTimes { headers: started.elapsed(), ..LoadTimes::default() };
    let prelude_layer = layer.modules.len() as u32;
    loader.modules = layer.modules;
    // After the prelude, whose files are numbered the same in every analysis.
    loader.fetcher = Some(fetch::Fetcher::new(&manifest_path, online, loader.map, loader.diags));
    let root = loader.load_module(&manifest_path, None);
    // Every other error would be about a module read by the wrong compiler, or not read.
    if !loader.not_for_this_dazzle.is_empty() {
        return None;
    }
    let root = root?;

    // Every module depends on the standard library, because the language's own constructs
    // are written in it (spec §14.4). One whose manifest does not list it gets the
    // dependency anyway, marked implicit, which name resolution treats as not nameable.
    let mut modules = loader.modules;
    let globs = loader.globs;
    let mut lockfile_written = None;
    // Only after a load with no error, since a source that failed to fetch is missing from
    // what was used, and writing then would drop its pinned commit.
    if let Some(fetcher) = loader.fetcher.take().filter(|_| !diags.has_errors()) {
        match fetcher.save() {
            // Read like any file from here on, so that a build knows when it is changed or gone.
            Ok(Some(text)) => {
                map.add(fetcher.lockfile().to_path_buf(), text);
                lockfile_written = Some(fetcher.lockfile().to_path_buf());
            }
            Ok(None) => {}
            Err(e) => diags.push(Diagnostic::warning(
                codes::GIT_FETCH_FAILED,
                format!("could not write `{}`: {e}", fetcher.lockfile().display()),
            )),
        }
    }
    // Not an imported header, which is C declarations and depends on nothing.
    for m in modules.iter_mut().filter(|m| m.foreign.is_none()) {
        if m.id != prelude && !m.deps.iter().any(|d| d.module == prelude) {
            m.deps.push(Dependency {
                alias: STD_MODULE.to_owned(),
                alias_span: Span::DUMMY,
                module: prelude,
                implicit: true,
                flags: Vec::new(),
                open: false,
                public: false,
                export: Vec::new(),
                source_span: Span::DUMMY,
            });
        }
    }

    // Two recipes for one library would compile it twice and link its symbols twice.
    let mut seen: HashMap<&str, (FileId, Span, ModuleId)> = HashMap::new();
    for m in &modules {
        for lib in &m.cpp.libs {
            match seen.get(lib.name.as_str()) {
                // The standard library's recipe is made by the compiler and written nowhere,
                // so there is no line to point at: say whose name it is (T-0594).
                Some(&(_, _, first)) if first == prelude => diags.push(
                    Diagnostic::error(
                        codes::MANIFEST_BAD_VALUE,
                        format!("library `{}` is the standard library's", lib.name),
                    )
                    .at(m.manifest, lib.name_span, "a recipe std already has")
                    .with_help(format!(
                        "`{}` is the C library as `std` imports it, and only `std` names it (spec \
                         §14.2): give this recipe another name",
                        lib.name
                    )),
                ),
                // Two modules of one name, two versions of a library, are one error already
                // (DZ0010), and their recipes are the same ones twice (T-0941).
                Some(&(_, _, first)) if modules[first.0 as usize].name == m.name => {}
                Some(&(first_file, first_span, _)) => diags.push(
                    Diagnostic::error(
                        codes::MANIFEST_BAD_VALUE,
                        format!("library `{}` has two recipes", lib.name),
                    )
                    .at(m.manifest, lib.name_span, "declared again here")
                    .with_label(dz_diag::Label::secondary(first_file, first_span, "first declared here"))
                    .with_help("keep one; a module that depends on it sees its headers already (spec §15.1)"),
                ),
                None => {
                    seen.insert(&lib.name, (m.manifest, lib.name_span, m.id));
                }
            }
        }
    }
    check_uses(&modules, diags);
    let rest: Vec<ModuleId> =
        modules.iter().map(|m| m.id).filter(|id| id.0 >= prelude_layer).collect();
    let mut ws = Workspace {
        hot: false,
        std_unused: Vec::new(),
        modules,
        root,
        prelude,
        prelude_layer,
        layer_ends: Vec::new(),
        target,
        load_times,
        globs,
        lockfile_written,
    };
    // Every module, not just the root: a dependency compiled at a different optimisation
    // level is the classic way to get a binary that behaves differently from either.
    if let Some(m) = optimize {
        for module in ws.modules_mut() {
            module.build.optimize = m;
        }
    }
    place_cmake_builds(&mut ws);
    if !diags.has_errors() {
        let mut prepared = Diagnostics::new();
        let started = std::time::Instant::now();
        prepare(&mut ws, &mut prepared);
        ws.load_times.prepare = started.elapsed();
        let failed = prepared.has_errors();
        diags.extend(prepared);
        if failed {
            return None;
        }
    }
    read_cmake_installs(&mut ws);
    let started = std::time::Instant::now();
    import_headers(&mut ws, &rest, &mut added, map, diags);
    ws.load_times.headers += started.elapsed();
    order_in_layers(&mut ws);
    Some(ws)
}

/// Number the modules so that each layer the checker can keep is a prefix (T-0023): the
/// prelude's layer first, as before; then every imported header, which is C declarations
/// and depends on nothing; then the project's own modules, each after every module it
/// depends on, and the root last.
///
/// A layer is a set of modules nothing of which can see past it. Checked once, it stands for
/// checking those modules again, and its symbols, files and modules must be numbered the
/// same in the next analysis for that: a prefix is, while what is in it is unchanged. Before
/// this, a project's headers were numbered after its own modules, so a declaration added to
/// the root renumbered every one of SDL3's thousands of names.
fn order_in_layers(ws: &mut Workspace) {
    let n = ws.modules.len();
    let first = ws.prelude_layer as usize;
    let mut order: Vec<usize> = (0..first).collect();
    order.extend((first..n).filter(|&i| ws.modules[i].foreign.is_some()));
    let headers_end = order.len();

    fn visit(i: usize, ws: &Workspace, seen: &mut [bool], order: &mut Vec<usize>) {
        if seen[i] {
            return;
        }
        seen[i] = true;
        for d in &ws.modules[i].deps {
            visit(d.module.0 as usize, ws, seen, order);
        }
        order.push(i);
    }
    let mut seen = vec![false; n];
    for &i in &order {
        seen[i] = true;
    }
    let root = ws.root.0 as usize;
    // Placed last whatever reaches it: a cycle back to it is an error reported elsewhere.
    seen[root] = true;
    for d in ws.modules[root].deps.clone() {
        visit(d.module.0 as usize, ws, &mut seen, &mut order);
    }
    // Anything the root does not reach still comes before it.
    for i in first..n {
        if i != root && !seen[i] {
            visit(i, ws, &mut seen, &mut order);
        }
    }
    order.push(root);

    let mut new_of = vec![0u32; n];
    for (new, &old) in order.iter().enumerate() {
        new_of[old] = new as u32;
    }
    let mut old: Vec<Option<Module>> =
        std::mem::take(&mut ws.modules).into_iter().map(Some).collect();
    ws.modules = order.iter().map(|&i| old[i].take().expect("each module once")).collect();
    for m in &mut ws.modules {
        m.id = ModuleId(new_of[m.id.0 as usize]);
        for d in &mut m.deps {
            d.module = ModuleId(new_of[d.module.0 as usize]);
        }
    }
    ws.root = ModuleId(new_of[root]);
    ws.prelude = ModuleId(new_of[ws.prelude.0 as usize]);
    let mut ends = vec![ws.prelude_layer, headers_end as u32, ws.root.0];
    ends.dedup();
    ends.retain(|&e| e > 0 && (e as usize) < n);
    ws.layer_ends = ends;
}

/// Give every CMake recipe its build tree: `build/cmake/<lib>/<config>/` under the **root**
/// project, whichever manifest holds the recipe, as there is one recipe for a library and
/// so one build of it for the whole program (spec §15.1, D-0090).
fn place_cmake_builds(ws: &mut Workspace) {
    let root = ws.module(ws.root);
    let mut base = root.root_dir.join("build").join("cmake");
    // The web's install beside the host's, so building for one never discards the other's
    // (T-0662): the two are configured by different compilers, which a tree cannot change.
    if ws.target == Target::Web {
        base = base.join("web");
    }
    let config = cmake::config_for(root.build.optimize);
    for m in ws.modules_mut() {
        for lib in &mut m.cpp.libs {
            if let Some(c) = &mut lib.cmake {
                c.dir = base.join(&lib.name).join(config);
                c.config = config;
            }
        }
    }
}

/// What each CMake recipe's last build installed: its headers, which the import reads, and
/// its link line.
fn read_cmake_installs(ws: &mut Workspace) {
    for m in ws.modules_mut() {
        for lib in &mut m.cpp.libs {
            let Some(c) = &mut lib.cmake else { continue };
            // An install made in another folder, by a checkout moved or copied, names that
            // folder throughout. `dz` builds it again; until then it is not read, so the
            // import says the library is not built rather than that a header is missing.
            if !c.built_here() {
                continue;
            }
            let Some(usage) = cmake::read_install(&c.install_dir(), &lib.name) else { continue };
            c.installed = true;
            lib.include_dirs = usage.include_dirs;
            lib.shared_defines = usage.defines;
            lib.lib_dirs = usage.lib_dirs;
            lib.link_flags = usage.link_flags;
            // The recipe's own `link_libs` and `frameworks` add what the pkg-config file
            // left out. They come after the install's, being what the library needs.
            let mut libs = usage.link_libs;
            for l in lib.link_libs.drain(..) {
                if !libs.contains(&l) {
                    libs.push(l);
                }
            }
            lib.link_libs = libs;
            let mut frameworks = usage.frameworks;
            for f in lib.frameworks.drain(..) {
                if !frameworks.contains(&f) {
                    frameworks.push(f);
                }
            }
            lib.frameworks = frameworks;
        }
    }
}

/// `rl = { cpp = "raylib" }` (spec §15.1): read the header each such dependency's recipe
/// imports through libclang, with the flags the generated C++ will be compiled with, and
/// add it to the workspace as a module of its own before resolution needs its names. Its
/// files go into the source map, so what points at a declaration points into the header.
///
/// Only `ids` import; `added` is every header file already in the map, so two imports that
/// include one file share it.
/// A `keeps` or `thread_safe` entry must name a function or method of what the recipe
/// imports: a misspelt one would leave the function it meant safe to call, or keep one on
/// the main thread that was meant to run anywhere (spec §15.1, §15.2).
fn unknown_names(
    header: &dz_cppimport::Header,
    key: &str,
    keeps: &[(String, Span)],
    file: FileId,
    diags: &mut Diagnostics,
) {
    let known = header.function_names();
    for (name, span) in keeps {
        if known.contains(name) {
            continue;
        }
        let tail = name.rsplit("::").next().unwrap_or(name);
        let near = known.iter().find(|k| k.rsplit("::").next() == Some(tail));
        let help = match near {
            Some(k) => format!("did you mean `{k}`? A method is named with its type (spec §15.2)"),
            None => "name a function as Dazzle code calls it, and a method or a constructor \
                     with its type: `Counter::get`, `Counter::Counter` (spec §15.2)"
                .to_owned(),
        };
        diags.push(
            Diagnostic::error(
                codes::MANIFEST_BAD_VALUE,
                format!("`{key}` names `{name}`, which the library's headers do not declare"),
            )
            .at(file, *span, "no function or method by this name")
            .with_help(help),
        );
    }
}

/// Headers with a recipe's names in them, and the header and names each was made from: two
/// modules that import through one recipe then have one header still, which is what makes them
/// one module, and the editor's next analysis the layers it kept.
type Shared = std::sync::Arc<dz_cppimport::Header>;
type RenamedHeaders = Vec<(Shared, Vec<Rename>, Shared)>;
static RENAMED: std::sync::Mutex<RenamedHeaders> = std::sync::Mutex::new(Vec::new());

/// `header` with the names the recipe's `rename` gives it (spec §15.1, T-1036). An entry must
/// name something of the header, and not give it a name the header has beside it.
fn renamed(header: &Shared, names: &[Rename], file: FileId, diags: &mut Diagnostics) -> Shared {
    let mut out = dz_cppimport::Header::clone(header);
    // What is inside another first, so each entry says the header's own names on the way to it.
    let mut inner_first: Vec<&Rename> = names.iter().collect();
    inner_first.sort_by_key(|r| {
        std::cmp::Reverse(r.from.split("::").count() * 2 + usize::from(r.from.contains('.')))
    });
    for r in inner_first {
        let from = dz_cppimport::split_tag(&r.from).1;
        let sides = |d: &str| match from.rfind(['.', ':']) {
            Some(at) => format!("{}{d}", &from[..=at]),
            None => d.to_owned(),
        };
        // Whether the new name is another's already, asked by trying to rename that.
        if out.clone().rename(&sides(&r.to), "_") {
            diags.push(
                Diagnostic::error(
                    codes::MANIFEST_BAD_VALUE,
                    format!("the header has a `{}` already", sides(&r.to)),
                )
                .at(file, r.to_span, "another name of the library's")
                .with_help("give it a name the header does not have beside it (spec §15.1)"),
            );
            continue;
        }
        if !out.rename(&r.from, &r.to) {
            diags.push(
                Diagnostic::error(
                    codes::MANIFEST_BAD_VALUE,
                    format!(
                        "`rename` names `{}`, which the library's headers do not declare",
                        r.from
                    ),
                )
                .at(file, r.from_span, "nothing by this name")
                .with_help(
                    "name a function, a type or a constant as the header does, a struct's field \
                     with its type, `\"Style.in\"`, a method or an enumerator as \
                     `\"Type::name\"`, and a type that shares its name with a function as \
                     `\"struct info\"` (spec §15.1)",
                ),
            );
        }
    }
    let mut kept = RENAMED.lock().unwrap_or_else(|e| e.into_inner());
    let same = |h: &Shared| std::sync::Arc::ptr_eq(h, header);
    if let Some((_, _, made)) = kept.iter().find(|(h, n, _)| same(h) && n == names) {
        return made.clone();
    }
    let out = Shared::new(out);
    if kept.len() == 16 {
        kept.remove(0);
    }
    kept.push((header.clone(), names.to_vec(), out.clone()));
    out
}

/// A `static_text` entry names a function, as `keeps` names one, that returns C's text:
/// `const char *`, or a pointer to bytes, as `glGetString`'s `const GLubyte *` is. A misspelt
/// one would leave the function returning `^cstr`, and one returning anything else has no
/// text to call static (spec §15.1, T-0421).
fn not_text(
    header: &dz_cppimport::Header,
    entries: &[(String, Span)],
    file: FileId,
    diags: &mut Diagnostics,
) {
    use dz_cppimport::DeclKind;
    unknown_names(header, "static_text", entries, file, diags);
    for (name, span) in entries {
        let ret = header.decls.iter().find_map(|d| match &d.kind {
            DeclKind::Fn { ret, .. } if d.qualified() == *name => Some(ret),
            _ => None,
        });
        let Some(ret) = ret else { continue };
        if !text_pointer(ret) {
            diags.push(
                Diagnostic::error(
                    codes::MANIFEST_BAD_VALUE,
                    format!("`static_text` names `{name}`, which does not return C's text"),
                )
                .at(file, *span, "not a function returning `const char *`")
                .with_help(
                    "`static_text` names functions returning a `const char *` whose text lives \
                     as long as the program (spec §15.1)",
                ),
            );
        }
    }
}

/// An `owns` entry names a function, as `keeps` names one, that returns a pointer: what it
/// makes, which an `own` field takes as the caller's to free. A misspelt one would leave its
/// result refused, and one returning anything else has nothing to own (spec §15.1, T-0616).
fn not_pointer(
    header: &dz_cppimport::Header,
    entries: &[(String, Span)],
    file: FileId,
    diags: &mut Diagnostics,
) {
    use dz_cppimport::{CType, DeclKind};
    unknown_names(header, "owns", entries, file, diags);
    for (name, span) in entries {
        let ret = header.decls.iter().find_map(|d| match &d.kind {
            DeclKind::Fn { ret, .. } if d.qualified() == *name => Some(ret),
            _ => None,
        });
        let Some(ret) = ret else { continue };
        if !matches!(ret, CType::Ptr { .. }) {
            diags.push(
                Diagnostic::error(
                    codes::MANIFEST_BAD_VALUE,
                    format!("`owns` names `{name}`, which does not return a pointer"),
                )
                .at(file, *span, "not a function returning a pointer")
                .with_help(
                    "`owns` names functions whose pointer result is the caller's to free, such \
                     as a create function or `malloc` (spec §15.1)",
                ),
            );
        }
    }
}

/// A `send` entry names a struct, a union or a handle of the header's, or a typedef of one: what
/// a pointer owns, and what a value may hold a pointer in. A number and an enum may go to any
/// thread already, and a misspelt name would leave what it meant refused (spec §15.1, D-0236).
fn unknown_types(
    header: &dz_cppimport::Header,
    entries: &[(String, Span)],
    file: FileId,
    diags: &mut Diagnostics,
) {
    for (name, span) in entries {
        if header.type_named(name).is_some() {
            continue;
        }
        diags.push(
            Diagnostic::error(
                codes::MANIFEST_BAD_VALUE,
                format!(
                    "`send` names `{name}`, which is no struct or handle of the library's headers"
                ),
            )
            .at(file, *span, "no type by this name")
            .with_help(
                "`send` names the types that may be given to another thread, as Dazzle code \
                 names them, `SDL_AudioStream` or `JPH::Body` (spec §15.1)",
            ),
        );
    }
}

/// A recipe's `tags`, read by the header: the type, its tag, and which of the tag's values say
/// which member is there. Every name is held to the header, and every value to the tag's type, as
/// a wrong one would let a `switch` read a member that is not there (spec §15.1, D-0237).
fn tagged(
    header: &dz_cppimport::Header,
    entries: &[TagKey],
    file: FileId,
    diags: &mut Diagnostics,
) -> Vec<Tagged> {
    let mut out: Vec<Tagged> = Vec::new();
    let mut bad = |span: Span, message: String, label: &str, help: &str| {
        diags.push(
            Diagnostic::error(codes::MANIFEST_BAD_VALUE, message)
                .at(file, span, label.to_owned())
                .with_help(format!("{help} (spec §15.1)")),
        );
    };
    for entry in entries {
        let steps = |path: &str| path.split('.').map(str::to_owned).collect::<Vec<_>>();
        let (name, tag) = entry.path.split_once('.').unwrap_or((&entry.path, ""));
        let Some(cpp) = header.type_named(name) else {
            bad(
                entry.span,
                format!(
                    "`tags` names `{name}`, which is no struct or union of the library's headers"
                ),
                "no type by this name",
                "an entry names a type and the field that is its tag, `\"SDL_Event.type\"`",
            );
            continue;
        };
        let tag = steps(tag);
        let field = header.member(cpp, &tag);
        let Some(mut of) = field.and_then(|f| header.tag_type(&f.ty)) else {
            bad(
                entry.span,
                format!("`tags` names `{}`, which is no integer or enum in `{name}`", entry.path),
                "not a tag",
                "an entry names a type and the field that is its tag, `\"SDL_Event.type\"`",
            );
            continue;
        };
        // `unsigned kind : 3` holds what three bits do, whatever its type does (T-1193).
        if let Some(f) = field.filter(|f| f.bitfield && f.width > 0) {
            of.bits = f.width.min(of.bits.into()) as _;
        }
        if out.iter().any(|t| t.cpp == cpp) {
            bad(
                entry.span,
                format!("`tags` gives `{name}` a tag twice"),
                "it has one above",
                "a type has one tag",
            );
            continue;
        }
        let mut members: Vec<TaggedMember> = Vec::new();
        for m in &entry.members {
            let path = steps(&m.path);
            let last = path.last().cloned().unwrap_or_default();
            // One whose name is taken has no `case`; one the header has not still has, so what
            // names it is not a second mistake.
            let named = last != OTHER_CASE && !members.iter().any(|x| x.name() == last);
            match header.member(cpp, &path) {
                None => bad(
                    m.span,
                    format!("`{name}` has no member `{}`", m.path),
                    "no such member",
                    "name each member as Dazzle does, and one inside another by its path, `\"u.key\"`",
                ),
                Some(f) if f.bitfield => bad(
                    m.span,
                    format!("`{}` is a bit-field, which no `case` can refer to", m.path),
                    "a few bits of another member",
                    "name the member that holds it",
                ),
                Some(_) if path == tag => bad(
                    m.span,
                    format!("`{}` is the tag itself", m.path),
                    "says which member is there",
                    "a `case other(t)` gives the tag for the values no member has",
                ),
                Some(_) if last == OTHER_CASE => bad(
                    m.span,
                    format!("a member called `{OTHER_CASE}` has the name of the `case` for every other value"),
                    "taken",
                    "give the member another name with `rename`",
                ),
                Some(_) if members.iter().any(|x| x.name() == last) => bad(
                    m.span,
                    format!("two members are called `{last}`, and a `case` names one"),
                    "named above",
                    "give one of them another name with `rename`",
                ),
                Some(_) => {}
            }
            let mut values: Vec<i128> = Vec::new();
            for (v, span) in &m.values {
                let (v, text) = match v {
                    TagValue::Int(n) => (i128::from(*n), n.to_string()),
                    TagValue::Name(n) => match header.constant(n) {
                        Some(v) => (v, n.clone()),
                        None => {
                            bad(
                                *span,
                                format!("the library's headers have no constant `{n}`"),
                                "no number by this name",
                                "a value is an integer, or an enumerator or a macro of the header's",
                            );
                            continue;
                        }
                    },
                };
                let (min, max) = match of.signed {
                    true => (-(1i128 << (of.bits - 1)), (1i128 << (of.bits - 1)) - 1),
                    false => (0, (1i128 << of.bits) - 1),
                };
                if v < min || v > max {
                    bad(
                        *span,
                        format!("`{text}` is {v}, which the tag `{}` never is", entry.path),
                        "does not fit its type",
                        "a value is one the tag's own type holds",
                    );
                } else if values.contains(&v) || members.iter().any(|x| x.values.contains(&v)) {
                    bad(
                        *span,
                        format!("`{text}` is {v}, which is given to a member already"),
                        "given twice",
                        "each value says one member is there",
                    );
                } else {
                    values.push(v);
                }
            }
            if named {
                members.push(TaggedMember { path, values });
            }
        }
        out.push(Tagged { cpp: cpp.to_owned(), tag, members });
    }
    out
}

/// The `case` of a `switch` on a tagged C type for every value its recipe gives no member (spec
/// §15.2, D-0237).
pub const OTHER_CASE: &str = "other";

/// Whether a C type is a pointer to C's text: `const char *`, or a pointer to bytes, `const
/// unsigned char *` or `char *` (spec §15.1, T-0421).
pub fn text_pointer(ty: &dz_cppimport::CType) -> bool {
    use dz_cppimport::CType;
    match ty {
        CType::CStr => true,
        CType::Ptr { pointee, .. } => matches!(**pointee, CType::Int(i) if i.bits == 8),
        _ => false,
    }
}

/// A `same_thread` entry names a function or method that takes a callback, as `keeps` names
/// one, or a field that holds one, `sapp_desc.frame_cb`: a misspelt one would refuse the
/// callback it meant to allow (spec §15.1, D-0151).
fn unknown_callbacks(
    header: &dz_cppimport::Header,
    entries: &[(String, Span)],
    file: FileId,
    diags: &mut Diagnostics,
) {
    use dz_cppimport::{CType, DeclKind};
    fn callback(ty: &CType) -> bool {
        match ty {
            CType::Fn { .. } => true,
            CType::Array { elem, .. } => callback(elem),
            _ => false,
        }
    }
    let global = |name: &str| {
        header.decls.iter().any(|d| {
            matches!(&d.kind, DeclKind::Static { ty } if callback(ty)) && d.qualified() == name
        })
    };
    let functions: Vec<(String, Span)> =
        entries.iter().filter(|(n, _)| !n.contains('.') && !global(n)).cloned().collect();
    unknown_names(header, "same_thread", &functions, file, diags);
    for (entry, span) in entries.iter().filter(|(n, _)| n.contains('.')) {
        let (owner, field) = entry.rsplit_once('.').unwrap_or_default();
        let holds = header.decls.iter().any(|d| match &d.kind {
            DeclKind::Struct { fields, .. } if d.qualified() == owner => {
                fields.iter().any(|f| f.name == field && matches!(f.ty, CType::Fn { .. }))
            }
            _ => false,
        });
        if !holds {
            diags.push(
                Diagnostic::error(
                    codes::MANIFEST_BAD_VALUE,
                    format!("`same_thread` names `{entry}`, which no struct of the library's headers holds a callback in"),
                )
                .at(file, *span, "no field of a function pointer type by this name")
                .with_help(
                    "name a field as `Type.field`, `sapp_desc.frame_cb`, or the function that \
                     takes the callback (spec §15.1)",
                ),
            );
        }
    }
}

/// A `frees` or `spans` entry, `f` or `f(a, b)`, read against the header: the function, a
/// free one the header declares, and the indexes of the parameters it names. `frees` names
/// one pointer parameter, or none for the first; `spans` a pointer and then an integer, its
/// length (spec §15.1, T-0378). A wrong entry is an error, and left out.
fn param_entries(
    header: &dz_cppimport::Header,
    key: &str,
    entries: &[(String, Span)],
    file: FileId,
    diags: &mut Diagnostics,
) -> Vec<(String, Vec<usize>)> {
    use dz_cppimport::{CType, DeclKind};
    let mut out = Vec::new();
    let mut lengths: Vec<(String, usize)> = Vec::new();
    for (entry, span) in entries {
        let mut bad = |label: &str, help: String| {
            diags.push(
                Diagnostic::error(
                    codes::MANIFEST_BAD_VALUE,
                    format!("`{key}` entry `{entry}`: {label}"),
                )
                .at(file, *span, label.to_owned())
                .with_help(help),
            );
        };
        let (name, names) = match entry.split_once('(') {
            Some((name, rest)) => {
                let Some(inner) = rest.trim_end().strip_suffix(')') else {
                    bad("no closing `)`", format!("write `{key} = [\"f(a, b)\"]` (spec §15.1)"));
                    continue;
                };
                let names: Vec<&str> =
                    inner.split(',').map(str::trim).filter(|n| !n.is_empty()).collect();
                (name.trim(), names)
            }
            None => (entry.trim(), Vec::new()),
        };
        let params = header.decls.iter().find_map(|d| match &d.kind {
            DeclKind::Fn { params, .. } if d.qualified() == name => Some(params),
            _ => None,
        });
        let Some(params) = params else {
            bad(
                "no function by this name",
                "name a free function the library's headers declare, as Dazzle code calls it \
                 (spec §15.1)"
                    .to_owned(),
            );
            continue;
        };
        let mut at = Vec::new();
        let mut missing = None;
        for n in &names {
            match params.iter().position(|p| p.name == *n) {
                Some(i) => at.push(i),
                None => missing = Some(*n),
            }
        }
        if let Some(n) = missing {
            let all: Vec<&str> = params.iter().map(|p| p.name.as_str()).collect();
            bad(
                "a parameter it does not have",
                format!("`{name}` has no parameter `{n}`; its parameters are {}", all.join(", ")),
            );
            continue;
        }
        let pointer = |i: usize| match &params[i].ty {
            CType::Ptr { pointee, .. } => !matches!(**pointee, CType::Void),
            _ => false,
        };
        if key == "frees" {
            if at.is_empty() {
                match params.iter().position(|p| matches!(p.ty, CType::Ptr { .. })) {
                    Some(i) => at.push(i),
                    None => {
                        bad(
                            "it takes no pointer",
                            "`frees` names a function that frees a pointer it is given \
                             (spec §15.1)"
                                .to_owned(),
                        );
                        continue;
                    }
                }
            }
            if at.len() != 1 || !matches!(params[at[0]].ty, CType::Ptr { .. }) {
                bad(
                    "not one pointer parameter",
                    format!("name the pointer it frees: `{name}(p)` (spec §15.1)"),
                );
                continue;
            }
        } else {
            let length = |i: usize| matches!(params[i].ty, CType::Int(_) | CType::Size { .. });
            if at.len() != 2 || !pointer(at[0]) || !length(at[1]) {
                bad(
                    "not a pointer and its length",
                    format!(
                        "name a pointer to the first element, not `void *`, and then the \
                         integer that counts them: `{name}(out, n)` (spec §15.1)"
                    ),
                );
                continue;
            }
            if lengths.iter().any(|(f, i)| f == name && *i == at[1]) {
                bad(
                    "a length named twice",
                    "a slice carries its own length, so one length cannot count two of them \
                     (spec §15.1)"
                        .to_owned(),
                );
                continue;
            }
            lengths.push((name.to_owned(), at[1]));
        }
        out.push((name.to_owned(), at));
    }
    out
}

/// Each imported header file's text as this process last added it to a source map, with the
/// import it came from (T-0023). The import gives back the very same `Header` only while
/// none of the files it read has changed on disk, so while it does, the file's text is
/// still what was read: the editor, which loads the workspace on every pause in typing,
/// then neither reads nor indexes SDL3's 3 MB of headers again.
type KeptTexts =
    std::sync::Mutex<HashMap<PathBuf, (std::sync::Arc<dz_cppimport::Header>, dz_span::Shared)>>;

fn kept_texts() -> &'static KeptTexts {
    static KEPT: std::sync::OnceLock<KeptTexts> = std::sync::OnceLock::new();
    KEPT.get_or_init(Default::default)
}

/// `path`'s text, if it was read for this same import.
fn kept_text(path: &Path, from: &std::sync::Arc<dz_cppimport::Header>) -> Option<dz_span::Shared> {
    let kept = kept_texts().lock().ok()?;
    let (header, shared) = kept.get(path)?;
    std::sync::Arc::ptr_eq(header, from).then(|| shared.clone())
}

fn keep_text(path: &Path, from: &std::sync::Arc<dz_cppimport::Header>, shared: dz_span::Shared) {
    if let Ok(mut kept) = kept_texts().lock() {
        kept.insert(path.to_owned(), (from.clone(), shared));
    }
}

fn import_headers(
    ws: &mut Workspace,
    ids: &[ModuleId],
    added: &mut HashMap<PathBuf, FileId>,
    map: &mut SourceMap,
    diags: &mut Diagnostics,
) {
    use crate::cppimport::{import, ImportError, Request};

    let root = ws.module(ws.root);
    // Where the generated C++ is compiled, so a quoted include is searched for from there.
    let from_dir = root.root_dir.join("build").join("cpp");
    // The prelude's headers are read before the root manifest is, so with the default
    // standard: C++17, the oldest the generated code compiles as, so whatever it declares
    // there is declared under any later standard a project picks.
    let cpp_standard = root.build.cpp_standard.clone();
    // Imports are kept between processes too (T-0101).
    let cache = user_cache_dir();
    // Read for the machine the program is built for, not the one `dz` runs on (T-0020).
    let target_args = ws.target.clang_args();
    // A recipe two modules import is checked once, so a wrong `keeps` entry is one error.
    let mut checked_keeps: std::collections::HashSet<(FileId, Span)> = Default::default();
    let mut checked_params: std::collections::HashSet<(FileId, Span)> = Default::default();
    let mut checked_names: std::collections::HashSet<(FileId, Span)> = Default::default();

    for &id in ids {
        let module = ws.module(id);
        let manifest = module.manifest;
        let embedded = module.embedded;
        let wanted = module.cpp_deps.clone();
        // The standard library's import is the same for every project: a system header, no
        // flags of the project's. So it is read from one place, which makes it one cache
        // entry for the whole process rather than one per project (spec §14.2).
        // WASI has no temporary directory, and a WebAssembly build reads no header from one.
        let std_dir =
            || if cfg!(target_family = "wasm") { PathBuf::new() } else { std::env::temp_dir() };
        let from_dir = if embedded { std_dir() } else { from_dir.clone() };
        for dep in wanted {
            let Some(recipe) = ws.recipe(id, &dep.recipe).cloned() else {
                diags.push(
                    Diagnostic::error(
                        codes::MANIFEST_BAD_VALUE,
                        format!("no `[cpp.libs.{}]` recipe for `{}`", dep.recipe, dep.alias),
                    )
                    .at(manifest, dep.recipe_span, "no recipe by this name")
                    .with_help(format!(
                        "add `[cpp.libs.{}]` with `import = [\"header.h\"]` (spec §15.1)",
                        dep.recipe
                    )),
                );
                continue;
            };
            let names: Vec<String> = recipe.import.iter().map(|(n, _)| n.clone()).collect();
            let header = match &recipe.import[..] {
                [(_, first), ..] => *first,
                // Another target's: there is no module here, and what names it is under an
                // `#if` (T-1098).
                [] if !recipe.imports_for.is_empty() => continue,
                [] => {
                    diags.push(
                        Diagnostic::error(
                            codes::MANIFEST_MISSING_FIELD,
                            format!("recipe `{}` imports no header", recipe.name),
                        )
                        .at(manifest, dep.recipe_span, "nothing here for Dazzle code to see")
                        .with_help(format!(
                            "name the header in `[cpp.libs.{}]`: `import = [\"{}.h\"]` (spec §15.1)",
                            recipe.name, recipe.name
                        )),
                    );
                    continue;
                }
            };
            // A failure names the header clang could not read, when its message says which.
            let span_for = |messages: &[String]| {
                recipe
                    .import
                    .iter()
                    .find(|(n, _)| messages.iter().any(|m| m.contains(n.as_str())))
                    .map_or(header, |(_, s)| *s)
            };
            // The header's span is in whichever manifest holds the recipe.
            let header_file = ws
                .modules()
                .find(|m| {
                    m.cpp
                        .libs
                        .iter()
                        .any(|l| l.name == recipe.name && l.name_span == recipe.name_span)
                })
                .map_or(manifest, |m| m.manifest);
            let (pf_file, header) = (header_file, header);
            // A CMake library's headers are the ones its build installed, and only `dz`
            // builds it: the editor never runs CMake (D-0090). Until a build has, in this
            // folder, there is nothing to read, and clang's "file not found" would not say
            // why.
            if recipe.cmake.as_ref().is_some_and(|c| !c.installed) {
                diags.push(
                    Diagnostic::error(
                        codes::CPP_NOT_BUILT,
                        format!(
                            "`{}` is built with CMake and has not been built in this folder yet",
                            recipe.name
                        ),
                    )
                    .at(pf_file, header, "its build installs this header")
                    .with_help(
                        "`dz fetch`, `dz build` or `dz check` builds and installs it, after \
                         which its headers can be read here too (spec §15.1)",
                    ),
                );
                continue;
            }
            {
                let name = names.join("`, `");
                let flags = ws.cpp_flags(id);
                let instantiate = ws.cpp_instantiate(id);
                let req = Request {
                    headers: &names,
                    include_dirs: &flags.include_dirs,
                    defines: &flags.defines,
                    cpp_standard: &cpp_standard,
                    from_dir: &from_dir,
                    instantiate: &instantiate,
                    cache: cache.as_deref(),
                    target: &target_args,
                };
                let imported = import(&req);
                match imported {
                    Ok(h) => {
                        let mut ids = Vec::new();
                        for p in &h.files {
                            if let Some(f) = added.get(p) {
                                ids.push(*f);
                                continue;
                            }
                            if let Some(shared) = kept_text(p, &h) {
                                let f = map.add_shared(p, shared);
                                added.insert(p.clone(), f);
                                ids.push(f);
                                continue;
                            }
                            match crate::cppimport::read_file(p)
                                .ok()
                                .and_then(|b| map.add_bytes(p, &b).ok())
                            {
                                Some(f) => {
                                    added.insert(p.clone(), f);
                                    ids.push(f);
                                    keep_text(p, &h, map.get(f).shared());
                                }
                                None => break,
                            }
                        }
                        if ids.len() != h.files.len() {
                            diags.push(
                                Diagnostic::error(
                                    codes::CPP_HEADER_FAILED,
                                    format!("cannot import `{name}`"),
                                )
                                .at(
                                    pf_file,
                                    header,
                                    "one of the files it includes could not be read",
                                ),
                            );
                            continue;
                        }
                        // Before the recipe's other keys, which say Dazzle's names.
                        let h = if recipe.rename.is_empty() {
                            h
                        } else {
                            let mut sink = Diagnostics::default();
                            let first = checked_names.insert((pf_file, recipe.name_span));
                            let report = if first { &mut *diags } else { &mut sink };
                            renamed(&h, &recipe.rename, pf_file, report)
                        };
                        let keeps = recipe.keeps.as_ref().map(|k| {
                            if checked_keeps.insert((pf_file, recipe.name_span)) {
                                unknown_names(&h, "keeps", k, pf_file, diags);
                            }
                            k.iter().map(|(n, _)| n.clone()).collect()
                        });
                        let thread_safe = match &recipe.thread_safe {
                            ThreadSafe::No => ThreadSafe::No,
                            ThreadSafe::All => ThreadSafe::All,
                            ThreadSafe::Only(names) => {
                                let at = names.first().map_or(recipe.name_span, |n| n.1);
                                if checked_keeps.insert((pf_file, at)) {
                                    unknown_names(&h, "thread_safe", names, pf_file, diags);
                                }
                                ThreadSafe::Only(names.iter().map(|(n, _)| n.clone()).collect())
                            }
                        };
                        // Checked once per recipe, as `keeps` is, but read for each import.
                        let mut sink = Diagnostics::default();
                        let first = checked_params.insert((pf_file, recipe.name_span));
                        let report = if first { &mut *diags } else { &mut sink };
                        let frees = param_entries(&h, "frees", &recipe.frees, pf_file, report)
                            .into_iter()
                            .map(|(f, at)| (f, at[0]))
                            .collect();
                        let spans = param_entries(&h, "spans", &recipe.spans, pf_file, report)
                            .into_iter()
                            .map(|(f, at)| (f, at[0], at[1]))
                            .collect();
                        if first {
                            unknown_callbacks(&h, &recipe.same_thread, pf_file, diags);
                            not_text(&h, &recipe.static_text, pf_file, diags);
                            not_pointer(&h, &recipe.owns, pf_file, diags);
                            unknown_types(&h, &recipe.send, pf_file, diags);
                        }
                        let static_text =
                            recipe.static_text.iter().map(|(n, _)| n.clone()).collect();
                        let owns = recipe.owns.iter().map(|(n, _)| n.clone()).collect();
                        let send = recipe.send.iter().map(|(n, _)| n.clone()).collect();
                        let mut sink = Diagnostics::default();
                        let report = if first { &mut *diags } else { &mut sink };
                        let tags = tagged(&h, &recipe.tags, pf_file, report);
                        let same_thread =
                            recipe.same_thread.iter().map(|(n, _)| n.clone()).collect();
                        let trust = Trust {
                            recipe: recipe.name.clone(),
                            keeps,
                            thread_safe,
                            frees,
                            spans,
                            same_thread,
                            static_text,
                            owns,
                            send,
                            tags,
                        };
                        let flags = flags.clone();
                        ws.add_foreign(id, &dep, Foreign { header: h, files: ids, trust, flags });
                    }
                    // The standard library has no manifest to point at, and its import failing
                    // is about the machine, not about anything the program wrote.
                    Err(ImportError::Unavailable(why)) if embedded => diags.push(
                        Diagnostic::error(
                            codes::CPP_UNAVAILABLE,
                            format!(
                                "libclang is not available, and the standard library reads \
                                 `{name}` through it"
                            ),
                        )
                        .with_note(why)
                        .with_help(
                            "install LLVM, or set LIBCLANG_PATH to the directory holding \
                             libclang (spec §14.2, §15.1)",
                        ),
                    ),
                    Err(ImportError::Unavailable(why)) => diags.push(
                        Diagnostic::error(
                            codes::CPP_UNAVAILABLE,
                            "libclang is not available, so a C or C++ header cannot be read",
                        )
                        .at(pf_file, header, "needs libclang")
                        .with_note(why)
                        .with_help(
                            "install LLVM, or set LIBCLANG_PATH to the directory holding \
                             libclang (spec §15.1)",
                        ),
                    ),
                    Err(ImportError::Failed(messages)) if embedded => {
                        let mut d = Diagnostic::error(
                            codes::CPP_HEADER_FAILED,
                            format!("the standard library cannot import `{name}`"),
                        )
                        .with_help(
                            unmade_sysroot(&target_args)
                                .unwrap_or_else(|| libc_dev_help(std::env::consts::OS).to_owned()),
                        );
                        for m in messages.iter().take(5) {
                            d = d.with_note(m.clone());
                        }
                        diags.push(d);
                    }
                    Err(ImportError::Failed(messages)) => {
                        let mut d = Diagnostic::error(
                            codes::CPP_HEADER_FAILED,
                            format!("cannot import `{name}`"),
                        )
                        .at(pf_file, span_for(&messages), "clang could not read this header")
                        .with_help(
                            unmade_sysroot(&target_args)
                                .unwrap_or_else(|| header_failed_help(ws.target)),
                        );
                        for m in messages.iter().take(5) {
                            d = d.with_note(m.clone());
                        }
                        diags.push(d);
                    }
                }
            }
        }
    }
}

/// Whether this machine's headers are read as Microsoft's compiler reads them (T-0755).
pub fn reads_microsoft_headers() -> bool {
    dz_cppimport::reads_microsoft_headers()
}

/// DZ0702's help where the C library of the target's SDK is not there yet: Emscripten makes its
/// system headers in its cache the first time it compiles, and naming their folder, which is all
/// `dz` has asked of it so far, does not (T-1104).
fn unmade_sysroot(target_args: &[String]) -> Option<String> {
    let root = target_args.iter().find_map(|a| a.strip_prefix("--sysroot="))?;
    (!Path::new(root).join("include").is_dir()).then(|| {
        format!(
            "Emscripten has not made its system headers yet, which go in `{root}`: run \
             `embuilder build sysroot` once, or compile any file with `emcc` (spec §16.5)"
        )
    })
}

/// DZ0702's help for a header of the project's own. A web build reads C++ headers with
/// Emscripten's libc++, which a libclang older than [`dz_cppimport::WEB_LIBCLANG`] cannot
/// read (T-0661): then the libclang is what is wrong, not where the headers are.
fn header_failed_help(target: Target) -> String {
    if target == Target::Web {
        if let Some(major) = dz_cppimport::libclang_major(true) {
            if major < dz_cppimport::WEB_LIBCLANG {
                return format!(
                    "a web build reads C++ headers with Emscripten's C++ library, which needs \
                     libclang {} or newer, and the one loaded is {major}: install a newer \
                     LLVM, or set LIBCLANG_PATH to the directory holding its libclang; a \
                     release of `dz` carries one (spec §15.1)",
                    dz_cppimport::WEB_LIBCLANG
                );
            }
        }
    }
    "headers are found through the `include_dirs` of this module's `[cpp]` and \
     `[cpp.libs]` tables, and its dependencies' (spec §15.1)"
        .to_owned()
}

/// What to install when the C library's headers or the files a program links with are not
/// on the machine, on the operating system `os` (`std::env::consts::OS`): the help of the
/// standard library failing to import `stdlib.h`, and of a link that found no `crt1.o` or
/// `libc.so` (T-0347). On Linux they are a package of their own, which a desktop install
/// often leaves out and the TCC shipped with `dz` cannot do without; a C compiler is not
/// what is missing, so naming one would send the user the wrong way. On Windows a machine
/// with no Visual Studio reads the bundled TCC's (`dz_cppimport`, `tcc_headers`), so this is
/// said only where neither is. Elsewhere they come with the compiler's tools.
pub fn libc_dev_help(os: &str) -> &'static str {
    match os {
        "linux" => {
            "the C library's development files are not installed: its headers, which the \
             standard library reads, and the files every program is linked with. Install them: \
             `sudo apt install libc6-dev` on Debian and Ubuntu, `sudo dnf install glibc-devel` \
             on Fedora, `sudo pacman -S glibc` on Arch (spec §14.2)"
        }
        "macos" => {
            "the C library's headers come with Xcode's command line tools: install them with \
             `xcode-select --install` (spec §14.2)"
        }
        "windows" => {
            "the C library's headers come with Visual Studio's C++ workload, or with the TCC a \
             release of Dazzle carries in `lib/tcc/`: run the `dz` of a release, or install \
             Visual Studio's \"Desktop development with C++\" (spec §14.2)"
        }
        _ => {
            "the C library's headers come with the C++ compiler; check that one is installed \
             (spec §14.2)"
        }
    }
}

/// The standard library's module name, and the dependency key a manifest lists it under
/// (spec §3.2, §14.4). Reserved: no project may be called this.
pub const STD_MODULE: &str = "std";

/// The C library as the standard library imports it, `stdlib.h`: both its dependency key,
/// so `std` calls `libc::malloc`, and its recipe's name. Only `std` can name it (spec §14.2).
pub const STD_LIBC: &str = "libc";

/// The standard library (spec §14.4): one module, carried by the compiler as Dazzle source,
/// one declaration to a file. Each entry is the pseudo-path the file is shown under — it
/// names nothing on disk — and its text. Folders are organisation only, as in any project
/// (§3.1). A test holds this list to the files under `src/std`.
pub const STD_SOURCES: &[(&str, &str)] = &[
    ("<std>/collections/binary_heap.dz", include_str!("std/collections/binary_heap.dz")),
    ("<std>/collections/bit_set.dz", include_str!("std/collections/bit_set.dz")),
    ("<std>/collections/bit_set_iter.dz", include_str!("std/collections/bit_set_iter.dz")),
    ("<std>/collections/deque.dz", include_str!("std/collections/deque.dz")),
    ("<std>/collections/deque_iter.dz", include_str!("std/collections/deque_iter.dz")),
    ("<std>/collections/deque_iter_mut.dz", include_str!("std/collections/deque_iter_mut.dz")),
    ("<std>/collections/extend.dz", include_str!("std/collections/extend.dz")),
    ("<std>/collections/hash_map.dz", include_str!("std/collections/hash_map.dz")),
    ("<std>/collections/hash_map_iter.dz", include_str!("std/collections/hash_map_iter.dz")),
    (
        "<std>/collections/hash_map_iter_mut.dz",
        include_str!("std/collections/hash_map_iter_mut.dz"),
    ),
    ("<std>/collections/hash_map_keys.dz", include_str!("std/collections/hash_map_keys.dz")),
    ("<std>/collections/hash_map_values.dz", include_str!("std/collections/hash_map_values.dz")),
    (
        "<std>/collections/hash_map_values_mut.dz",
        include_str!("std/collections/hash_map_values_mut.dz"),
    ),
    ("<std>/collections/hash_set.dz", include_str!("std/collections/hash_set.dz")),
    ("<std>/collections/indexed.dz", include_str!("std/collections/indexed.dz")),
    ("<std>/collections/mapped.dz", include_str!("std/collections/mapped.dz")),
    ("<std>/collections/filtered.dz", include_str!("std/collections/filtered.dz")),
    ("<std>/collections/key.dz", include_str!("std/collections/key.dz")),
    ("<std>/collections/list.dz", include_str!("std/collections/list.dz")),
    ("<std>/collections/radix_sort.dz", include_str!("std/collections/radix_sort.dz")),
    ("<std>/collections/search.dz", include_str!("std/collections/search.dz")),
    ("<std>/collections/slice_iter.dz", include_str!("std/collections/slice_iter.dz")),
    ("<std>/collections/slot_map.dz", include_str!("std/collections/slot_map.dz")),
    ("<std>/collections/slot_map_iter.dz", include_str!("std/collections/slot_map_iter.dz")),
    (
        "<std>/collections/slot_map_iter_mut.dz",
        include_str!("std/collections/slot_map_iter_mut.dz"),
    ),
    ("<std>/collections/sort.dz", include_str!("std/collections/sort.dz")),
    ("<std>/collections/slice_iter_mut.dz", include_str!("std/collections/slice_iter_mut.dz")),
    ("<std>/collections/str_keys.dz", include_str!("std/collections/str_keys.dz")),
    ("<std>/collections/str_set.dz", include_str!("std/collections/str_set.dz")),
    ("<std>/collections/type_map.dz", include_str!("std/collections/type_map.dz")),
    ("<std>/collections/union.dz", include_str!("std/collections/union.dz")),
    ("<std>/core/as.dz", include_str!("std/core/as.dz")),
    ("<std>/core/assert.dz", include_str!("std/core/assert.dz")),
    ("<std>/core/assign_ops.dz", include_str!("std/core/assign_ops.dz")),
    ("<std>/core/flow.dz", include_str!("std/core/flow.dz")),
    ("<std>/core/format.dz", include_str!("std/core/format.dz")),
    ("<std>/core/formatter.dz", include_str!("std/core/formatter.dz")),
    ("<std>/core/hash.dz", include_str!("std/core/hash.dz")),
    ("<std>/core/iterate.dz", include_str!("std/core/iterate.dz")),
    ("<std>/core/implicit_as.dz", include_str!("std/core/implicit_as.dz")),
    ("<std>/core/ops.dz", include_str!("std/core/ops.dz")),
    ("<std>/core/elements.dz", include_str!("std/core/elements.dz")),
    ("<std>/core/enum.dz", include_str!("std/core/enum.dz")),
    ("<std>/core/flags.dz", include_str!("std/core/flags.dz")),
    ("<std>/core/error.dz", include_str!("std/core/error.dz")),
    ("<std>/core/main_failed.dz", include_str!("std/core/main_failed.dz")),
    ("<std>/core/passed_message.dz", include_str!("std/core/passed_message.dz")),
    ("<std>/core/ordering.dz", include_str!("std/core/ordering.dz")),
    ("<std>/core/ownership.dz", include_str!("std/core/ownership.dz")),
    ("<std>/core/program.dz", include_str!("std/core/program.dz")),
    ("<std>/core/reload.dz", include_str!("std/core/reload.dz")),
    ("<std>/core/reshape.dz", include_str!("std/core/reshape.dz")),
    ("<std>/core/replace.dz", include_str!("std/core/replace.dz")),
    ("<std>/core/reference.dz", include_str!("std/core/reference.dz")),
    ("<std>/core/unextended.dz", include_str!("std/core/unextended.dz")),
    ("<std>/core/reverse.dz", include_str!("std/core/reverse.dz")),
    ("<std>/core/take.dz", include_str!("std/core/take.dz")),
    ("<std>/core/tuples.dz", include_str!("std/core/tuples.dz")),
    ("<std>/data/data_form.dz", include_str!("std/data/data_form.dz")),
    ("<std>/data/data_kind.dz", include_str!("std/data/data_kind.dz")),
    ("<std>/data/data_mark.dz", include_str!("std/data/data_mark.dz")),
    ("<std>/data/data_reader.dz", include_str!("std/data/data_reader.dz")),
    ("<std>/data/data_step.dz", include_str!("std/data/data_step.dz")),
    ("<std>/data/data_text.dz", include_str!("std/data/data_text.dz")),
    ("<std>/data/data_writer.dz", include_str!("std/data/data_writer.dz")),
    ("<std>/data/impls.dz", include_str!("std/data/impls.dz")),
    ("<std>/data/serialize.dz", include_str!("std/data/serialize.dz")),
    ("<std>/data/write_quoted.dz", include_str!("std/data/write_quoted.dz")),
    ("<std>/hash/sha256.dz", include_str!("std/hash/sha256.dz")),
    ("<std>/io/directory.dz", include_str!("std/io/directory.dz")),
    ("<std>/io/env_file.dz", include_str!("std/io/env_file.dz")),
    ("<std>/io/file.dz", include_str!("std/io/file.dz")),
    ("<std>/io/file_lock.dz", include_str!("std/io/file_lock.dz")),
    ("<std>/io/file_mode.dz", include_str!("std/io/file_mode.dz")),
    ("<std>/io/io_error.dz", include_str!("std/io/io_error.dz")),
    ("<std>/io/native.dz", include_str!("std/io/native.dz")),
    ("<std>/io/path.dz", include_str!("std/io/path.dz")),
    ("<std>/io/process.dz", include_str!("std/io/process.dz")),
    ("<std>/io/process_output.dz", include_str!("std/io/process_output.dz")),
    ("<std>/modules/base64/decode.dz", include_str!("std/modules/base64/decode.dz")),
    ("<std>/modules/base64/encode.dz", include_str!("std/modules/base64/encode.dz")),
    ("<std>/modules/csv/cell.dz", include_str!("std/modules/csv/cell.dz")),
    ("<std>/modules/csv/read.dz", include_str!("std/modules/csv/read.dz")),
    ("<std>/modules/csv/reader.dz", include_str!("std/modules/csv/reader.dz")),
    ("<std>/modules/csv/write.dz", include_str!("std/modules/csv/write.dz")),
    ("<std>/modules/io/flush.dz", include_str!("std/modules/io/flush.dz")),
    ("<std>/modules/io/native.dz", include_str!("std/modules/io/native.dz")),
    ("<std>/modules/io/read_bytes.dz", include_str!("std/modules/io/read_bytes.dz")),
    ("<std>/modules/io/read_line.dz", include_str!("std/modules/io/read_line.dz")),
    ("<std>/modules/io/read_text.dz", include_str!("std/modules/io/read_text.dz")),
    ("<std>/modules/io/write_bytes.dz", include_str!("std/modules/io/write_bytes.dz")),
    ("<std>/modules/json/field.dz", include_str!("std/modules/json/field.dz")),
    ("<std>/modules/json/nothing.dz", include_str!("std/modules/json/nothing.dz")),
    ("<std>/modules/json/read.dz", include_str!("std/modules/json/read.dz")),
    ("<std>/modules/json/value.dz", include_str!("std/modules/json/value.dz")),
    ("<std>/modules/json/write.dz", include_str!("std/modules/json/write.dz")),
    ("<std>/modules/json/write_lines.dz", include_str!("std/modules/json/write_lines.dz")),
    ("<std>/modules/toml/key.dz", include_str!("std/modules/toml/key.dz")),
    ("<std>/modules/toml/kind.dz", include_str!("std/modules/toml/kind.dz")),
    ("<std>/modules/toml/node.dz", include_str!("std/modules/toml/node.dz")),
    ("<std>/modules/toml/parser.dz", include_str!("std/modules/toml/parser.dz")),
    ("<std>/modules/toml/read.dz", include_str!("std/modules/toml/read.dz")),
    ("<std>/modules/toml/words.dz", include_str!("std/modules/toml/words.dz")),
    ("<std>/modules/toml/write.dz", include_str!("std/modules/toml/write.dz")),
    ("<std>/modules/toml/writer.dz", include_str!("std/modules/toml/writer.dz")),
    ("<std>/math/constants.dz", include_str!("std/math/constants.dz")),
    ("<std>/math/depth_range.dz", include_str!("std/math/depth_range.dz")),
    ("<std>/math/float.dz", include_str!("std/math/float.dz")),
    ("<std>/math/float_bits.dz", include_str!("std/math/float_bits.dz")),
    ("<std>/math/integer.dz", include_str!("std/math/integer.dz")),
    ("<std>/math/mat4.dz", include_str!("std/math/mat4.dz")),
    ("<std>/math/number.dz", include_str!("std/math/number.dz")),
    ("<std>/math/quat.dz", include_str!("std/math/quat.dz")),
    ("<std>/math/vec2.dz", include_str!("std/math/vec2.dz")),
    ("<std>/math/vec2i.dz", include_str!("std/math/vec2i.dz")),
    ("<std>/math/vec3.dz", include_str!("std/math/vec3.dz")),
    ("<std>/math/vec3i.dz", include_str!("std/math/vec3i.dz")),
    ("<std>/math/vec4.dz", include_str!("std/math/vec4.dz")),
    ("<std>/memory/allocation.dz", include_str!("std/memory/allocation.dz")),
    ("<std>/memory/allocator.dz", include_str!("std/memory/allocator.dz")),
    ("<std>/memory/allocators.dz", include_str!("std/memory/allocators.dz")),
    ("<std>/memory/box.dz", include_str!("std/memory/box.dz")),
    ("<std>/memory/c_heap.dz", include_str!("std/memory/c_heap.dz")),
    ("<std>/memory/capacity.dz", include_str!("std/memory/capacity.dz")),
    ("<std>/memory/checking.dz", include_str!("std/memory/checking.dz")),
    ("<std>/memory/heap.dz", include_str!("std/memory/heap.dz")),
    ("<std>/memory/nullable.dz", include_str!("std/memory/nullable.dz")),
    ("<std>/memory/poison.dz", include_str!("std/memory/poison.dz")),
    ("<std>/memory/rc.dz", include_str!("std/memory/rc.dz")),
    ("<std>/memory/rc_block.dz", include_str!("std/memory/rc_block.dz")),
    ("<std>/memory/owner_arena.dz", include_str!("std/memory/owner_arena.dz")),
    ("<std>/memory/turn_arena.dz", include_str!("std/memory/turn_arena.dz")),
    ("<std>/memory/scope_arena.dz", include_str!("std/memory/scope_arena.dz")),
    ("<std>/memory/scope_pool.dz", include_str!("std/memory/scope_pool.dz")),
    ("<std>/memory/shared_arena.dz", include_str!("std/memory/shared_arena.dz")),
    ("<std>/memory/shared_lane.dz", include_str!("std/memory/shared_lane.dz")),
    ("<std>/memory/tracker.dz", include_str!("std/memory/tracker.dz")),
    ("<std>/memory/unguarded.dz", include_str!("std/memory/unguarded.dz")),
    ("<std>/memory/weak.dz", include_str!("std/memory/weak.dz")),
    ("<std>/random/random.dz", include_str!("std/random/random.dz")),
    ("<std>/random/random_state.dz", include_str!("std/random/random_state.dz")),
    ("<std>/random/rng.dz", include_str!("std/random/rng.dz")),
    ("<std>/reflect/field_info.dz", include_str!("std/reflect/field_info.dz")),
    ("<std>/reflect/type.dz", include_str!("std/reflect/type.dz")),
    ("<std>/reflect/type_kind.dz", include_str!("std/reflect/type_kind.dz")),
    ("<std>/reflect/type_row.dz", include_str!("std/reflect/type_row.dz")),
    ("<std>/reflect/variant_info.dz", include_str!("std/reflect/variant_info.dz")),
    ("<std>/reflect/visibility.dz", include_str!("std/reflect/visibility.dz")),
    ("<std>/sync/atomic.dz", include_str!("std/sync/atomic.dz")),
    ("<std>/sync/mutex.dz", include_str!("std/sync/mutex.dz")),
    ("<std>/sync/parallel_iterate.dz", include_str!("std/sync/parallel_iterate.dz")),
    ("<std>/sync/merge.dz", include_str!("std/sync/merge.dz")),
    (
        "<std>/collections/merge_collections.dz",
        include_str!("std/collections/merge_collections.dz"),
    ),
    ("<std>/sync/mutex_guard.dz", include_str!("std/sync/mutex_guard.dz")),
    ("<std>/sync/unlockable.dz", include_str!("std/sync/unlockable.dz")),
    ("<std>/sync/thread.dz", include_str!("std/sync/thread.dz")),
    ("<std>/sync/send.dz", include_str!("std/sync/send.dz")),
    ("<std>/sync/share.dz", include_str!("std/sync/share.dz")),
    ("<std>/sync/synchronises.dz", include_str!("std/sync/synchronises.dz")),
    ("<std>/sync/once.dz", include_str!("std/sync/once.dz")),
    ("<std>/sync/once_slot.dz", include_str!("std/sync/once_slot.dz")),
    ("<std>/sync/channel.dz", include_str!("std/sync/channel.dz")),
    ("<std>/sync/channel_state.dz", include_str!("std/sync/channel_state.dz")),
    ("<std>/sync/sender.dz", include_str!("std/sync/sender.dz")),
    ("<std>/sync/receiver.dz", include_str!("std/sync/receiver.dz")),
    ("<std>/text/chars.dz", include_str!("std/text/chars.dz")),
    ("<std>/text/join.dz", include_str!("std/text/join.dz")),
    ("<std>/text/string.dz", include_str!("std/text/string.dz")),
    ("<std>/text/string_32.dz", include_str!("std/text/string_32.dz")),
    ("<std>/text/text.dz", include_str!("std/text/text.dz")),
    ("<std>/time/duration.dz", include_str!("std/time/duration.dz")),
    ("<std>/time/instant.dz", include_str!("std/time/instant.dz")),
    ("<std>/profile/native.dz", include_str!("std/profile/native.dz")),
    ("<std>/profile/profile.dz", include_str!("std/profile/profile.dz")),
    ("<std>/profile/profile_drops.dz", include_str!("std/profile/profile_drops.dz")),
    ("<std>/profile/profile_function.dz", include_str!("std/profile/profile_function.dz")),
    ("<std>/profile/profile_line.dz", include_str!("std/profile/profile_line.dz")),
    ("<std>/profile/profile_log_line.dz", include_str!("std/profile/profile_log_line.dz")),
    ("<std>/profile/profile_region.dz", include_str!("std/profile/profile_region.dz")),
    ("<std>/profile/profile_tables.dz", include_str!("std/profile/profile_tables.dz")),
    ("<std>/profile/profile_zone_row.dz", include_str!("std/profile/profile_zone_row.dz")),
    ("<std>/profile/zone_guard.dz", include_str!("std/profile/zone_guard.dz")),
    ("<std>/profile/zone_started.dz", include_str!("std/profile/zone_started.dz")),
    ("<std>/log/level.dz", include_str!("std/log/level.dz")),
    ("<std>/log/log.dz", include_str!("std/log/log.dz")),
    ("<std>/log/log_level.dz", include_str!("std/log/log_level.dz")),
    ("<std>/log/write.dz", include_str!("std/log/write.dz")),
    ("<std>/time/native.dz", include_str!("std/time/native.dz")),
    ("<std>/time/time.dz", include_str!("std/time/time.dz")),
];

/// One of `std`'s flags for the least level its log says (spec §12.9).
fn log_flag(name: &str, doc: &str) -> FlagDecl {
    FlagDecl { name: name.to_owned(), span: Span::DUMMY, default: false, doc: Some(doc.to_owned()) }
}

/// The parts of `std` that a program may be built without (T-1614): each with the names by which a
/// program reaches it, and the parts it needs itself. A part is a submodule, or the folder `data` or `hash`.
///
/// Every function of `std` that is not generic is checked, placed and lowered in every build, so
/// one that most programs never call is paid for by all of them. Nothing outside a part may name
/// it, `std` included, but for the parts listed as needing it.
pub const STD_PARTS: &[(&str, &[&str], &[&str])] = &[
    ("base64", &["base64"], &[]),
    ("csv", &["csv"], &["data"]),
    ("io", &["io"], &[]),
    ("json", &["json"], &["data"]),
    ("toml", &["toml"], &["data"]),
    ("data", &["Serialize", "DataReader", "DataWriter", "DataKind"], &[]),
    ("hash", &["sha256"], &[]),
];

/// The parts that are no submodule, so what is in them is named without a path.
const PART_FOLDERS: [&str; 2] = ["data", "hash"];

/// The part of `std` ([`STD_PARTS`]) that a source file is in, if it is in one.
pub fn std_part(pseudo: &str) -> Option<&'static str> {
    let folder = || PART_FOLDERS.into_iter().find(|f| pseudo.starts_with(&format!("<std>/{f}/")));
    let folder = std_submodule(pseudo).or_else(folder)?;
    STD_PARTS.iter().map(|(part, ..)| *part).find(|p| *p == folder)
}

/// The parts of `std` that a program of `texts` is built without: those none of them names. A
/// submodule is named by a path (`json::read`, `import std::json`), so a program's own `json` that
/// is a field or a file is not it. One in a comment or a text counts, which costs only the time.
pub fn std_parts_unused<'a>(texts: impl IntoIterator<Item = &'a str>) -> Vec<&'static str> {
    let mut used = [false; STD_PARTS.len()];
    for text in texts {
        for (n, (part, names, _)) in STD_PARTS.iter().enumerate() {
            let path = !PART_FOLDERS.contains(part);
            used[n] = used[n] || names.iter().any(|name| names_word(text, name, path));
        }
    }
    for (n, (.., needs)) in STD_PARTS.iter().enumerate() {
        if used[n] {
            for (m, (part, ..)) in STD_PARTS.iter().enumerate() {
                used[m] |= needs.contains(part);
            }
        }
    }
    STD_PARTS.iter().zip(used).filter(|(_, used)| !used).map(|((part, ..), _)| *part).collect()
}

/// Whether `text` has `word`, not as a part of a longer one, and, with `path`, beside a `::`.
fn names_word(text: &str, word: &str, path: bool) -> bool {
    let part = |b: Option<&u8>| b.is_some_and(|b| b.is_ascii_alphanumeric() || *b == b'_');
    text.match_indices(word).any(|(at, _)| {
        let (before, after) = (&text[..at], &text[at + word.len()..]);
        !part(before.as_bytes().last())
            && !part(after.as_bytes().first())
            && (!path || before.ends_with("::") || after.starts_with("::"))
    })
}

/// The submodule of `std` a source file is in: `io` for `<std>/modules/io/read_line.dz`. The other
/// folders only sort the files (spec §14.4).
pub fn std_submodule(pseudo: &str) -> Option<&str> {
    Some(pseudo.strip_prefix("<std>/modules/")?.split_once('/')?.0)
}

/// The text of the standard-library file shown at `pseudo`, if it is one.
pub fn std_source(pseudo: &Path) -> Option<&'static str> {
    let wanted = pseudo.to_string_lossy().replace('\\', "/");
    STD_SOURCES.iter().find(|(p, _)| *p == wanted).map(|(_, text)| *text)
}

/// `pattern`, which a manifest or a stamp gives, as one from `root`, whose own name is no
/// pattern: a project in `game[2]` had no sources, and one in `a?b` those of `acb` too
/// (T-0863).
pub fn pattern_in(root: &Path, pattern: &str) -> String {
    let written = |p: &Path| {
        let p = p.to_string_lossy();
        // No name holds `*` or `?` on Windows, where a path may start with `\\?\`.
        if cfg!(windows) {
            p.replace('\\', "/").replace('[', "[[]")
        } else {
            glob::Pattern::escape(&p)
        }
    };
    let pattern = pattern.replace('\\', "/");
    if Path::new(&pattern).is_absolute() || root.as_os_str().is_empty() {
        return pattern;
    }
    format!("{}/{pattern}", written(root).trim_end_matches('/'))
}

/// The files a `sources` list has named so far. One named two ways, `src/a.dz` and
/// `src/../src/a.dz`, or `SRC/A.DZ` where the system does not tell them apart, is one file, and
/// was loaded twice (T-0975).
#[derive(Default)]
struct NamedFiles {
    /// By the file's own name in lower case, so the system is asked which file a path is only
    /// where two have one name.
    by_name: HashMap<std::ffi::OsString, Vec<(PathBuf, Option<PathBuf>)>>,
}

impl NamedFiles {
    /// Whether `path` is a file not named yet, which it then is.
    fn is_new(&mut self, path: &Path) -> bool {
        let name = path.file_name().unwrap_or_default().to_ascii_lowercase();
        let same = self.by_name.entry(name).or_default();
        if same.iter().any(|(p, _)| p == path) {
            return false;
        }
        let real = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
        let mut own = None;
        if !same.is_empty() {
            let this = real(path);
            if same.iter_mut().any(|(p, r)| *r.get_or_insert_with(|| real(p)) == this) {
                return false;
            }
            own = Some(this);
        }
        same.push((path.to_path_buf(), own));
        true
    }
}

/// `pattern` as the path it is, up to where it first matches more than one name, and whether
/// that is all of it.
fn as_written(pattern: &str) -> (String, bool) {
    let mut out = String::new();
    let mut rest = pattern;
    while let Some(c) = rest.chars().next() {
        let one = ["[[]", "[]]", "[?]", "[*]"].into_iter().find(|e| rest.starts_with(e));
        match one {
            Some(e) => out.push_str(&e[1..2]),
            None if matches!(c, '*' | '?' | '[') => return (out, false),
            None => out.push(c),
        }
        rest = &rest[one.map_or(c.len_utf8(), str::len)..];
    }
    (out, true)
}

/// Every path `pattern` matches, folders too, sorted: how a manifest's `sources` are
/// expanded, and how a build stamp expands them again to compare. What the project fetched
/// into its `build/deps/` is left out (T-0782).
pub fn glob_entries(pattern: &str) -> Result<Vec<PathBuf>, glob::PatternError> {
    // A pattern with nothing to match is a path, and matches itself if it exists. Asked
    // as a pattern, an absolute one is walked a folder at a time from the drive's root,
    // listing each: 2 ms a file on Windows, for every file a recipe names, on every load
    // the editor makes (T-0023).
    let (base, whole) = as_written(pattern);
    if whole {
        let path = PathBuf::from(base);
        return Ok(if path.exists() { vec![path] } else { Vec::new() });
    }
    let mut out: Vec<PathBuf> = match files_below(pattern) {
        Some(found) => found,
        None => glob::glob(pattern)?.flatten().collect(),
    };
    out.retain(|path| !fetch::glob_entered_checkout(&base, path));
    out.sort();
    Ok(out)
}

/// What `glob` finds for `folder/**/*.dz`, as nearly every manifest writes its `sources`, each path
/// spelled as it spells it; `None` for any other pattern. `glob` asks for each folder above that one,
/// from the drive's root, and an edit's build of 100 modules looks for each one's files three times:
/// 110 of its 790 ms on Windows (T-1616).
fn files_below(pattern: &str) -> Option<Vec<PathBuf>> {
    let special = |s: &str| s.contains(['*', '?', '[', '\\']);
    let (folder, last) = pattern.split_once("/**/*")?;
    if special(folder) || special(last) || last.contains('/') {
        return None;
    }
    let root = match folder.as_bytes() {
        [b'/', ..] if !cfg!(windows) => 1,
        [_, b':', b'/', ..] if cfg!(windows) => 3,
        _ if Path::new(folder).is_absolute() || folder.starts_with('/') || folder.contains(':') => {
            return None
        }
        _ => 0,
    };
    let mut base = PathBuf::from(&folder[..root]);
    for part in folder[root..].split('/') {
        if matches!(part, "" | "." | "..") {
            return None;
        }
        base.push(part);
    }
    let mut out = Vec::new();
    let mut folders = vec![base];
    while let Some(folder) = folders.pop() {
        // One that cannot be read whole has nothing, as `glob` has it.
        let entries = std::fs::read_dir(&folder).and_then(|d| d.collect::<Result<Vec<_>, _>>());
        for entry in entries.into_iter().flatten() {
            let path = entry.path();
            let is_folder = match entry.file_type() {
                Ok(t) if !t.is_symlink() => t.is_dir(),
                _ => path.is_dir(),
            };
            if entry.file_name().to_str().is_some_and(|n| n.ends_with(last)) {
                out.push(path.clone());
            }
            if is_folder {
                folders.push(path);
            }
        }
    }
    Some(out)
}

#[cfg(test)]
mod files_below_tests {
    use super::*;

    fn by_glob(pattern: &str) -> Vec<String> {
        let mut found: Vec<PathBuf> = glob::glob(pattern).unwrap().flatten().collect();
        found.sort();
        found.iter().map(|p| p.display().to_string()).collect()
    }

    /// What is found, and how each path is spelled, is what `glob` says (T-1616): a build's stamp
    /// keeps a hash of the text.
    #[test]
    fn what_is_below_a_folder_is_what_glob_finds() {
        let root = std::env::temp_dir().join(format!("dz-files-below-{}", std::process::id()));
        for file in ["a.dz", ".dz", "b.dzz", "in/c.dz", "in/.d/e.dz", "in/dir.dz/f.dz", "g.DZ"] {
            let file = root.join("src").join(file);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, "").unwrap();
        }
        let root_text = root.to_string_lossy().replace('\\', "/");
        let mut patterns = vec!["src/std/**/*.dz".to_owned(), "src/**/*.rs".to_owned()];
        for rest in ["src/**/*.dz", "src/**/*", "none/**/*.dz", "src/a.dz/**/*.dz", "**/*.dz"] {
            patterns.push(format!("{root_text}/{rest}"));
        }
        for pattern in patterns {
            let mut found = files_below(&pattern).unwrap_or_else(|| panic!("{pattern}"));
            found.sort();
            let found: Vec<String> = found.iter().map(|p| p.display().to_string()).collect();
            assert_eq!(found, by_glob(&pattern), "{pattern}");
            assert_eq!(found.is_empty(), pattern.contains("/none/") || pattern.contains("/a.dz/"));
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn any_other_pattern_is_globs() {
        for pattern in [
            "**/*.dz",
            "./src/**/*.dz",
            "a/../b/**/*.dz",
            "a*/**/*.dz",
            "a/*.dz",
            "a/**/b.dz",
            "a/**/*/b.dz",
            "a/**/*.d?",
            "a//b/**/*.dz",
            "//host/a/**/*.dz",
        ] {
            assert!(files_below(pattern).is_none(), "{pattern}");
        }
    }
}

/// Where `dz` keeps what outlives one process and one project: the runtime and `std`,
/// compiled (T-0182), and imported headers (T-0101). `DZ_CACHE_DIR` if it is set, otherwise
/// the platform's per-user cache (`$XDG_CACHE_HOME` or `~/.cache` on Linux,
/// `~/Library/Caches` on macOS, `%LOCALAPPDATA%` on Windows) with `dazzle` appended, made
/// absolute. `None` where there is none, or it cannot be created.
pub fn user_cache_dir() -> Option<PathBuf> {
    if cfg!(target_family = "wasm") {
        return None;
    }
    let var = |name| std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from);
    let dir = if let Some(dir) = var("DZ_CACHE_DIR") {
        dir
    } else if cfg!(windows) {
        var("LOCALAPPDATA")?.join("dazzle")
    } else if cfg!(target_os = "macos") {
        var("HOME")?.join("Library").join("Caches").join("dazzle")
    } else {
        // The XDG spec says a relative path is invalid and is to be ignored.
        let xdg = var("XDG_CACHE_HOME").filter(|d| d.is_absolute());
        xdg.or_else(|| var("HOME").map(|h| h.join(".cache")))?.join("dazzle")
    };
    std::fs::create_dir_all(&dir).ok()?;
    // Absolute, since what is in it is named in `#line`s and in stamps.
    if dir.is_absolute() {
        Some(dir)
    } else {
        std::env::current_dir().ok().map(|cwd| cwd.join(dir))
    }
}

/// Every source the compiler carries rather than reads, as `(pseudo-path, text)`. The
/// language server and a debugger are shown copies of these.
pub fn embedded_sources() -> Vec<(&'static str, &'static str)> {
    STD_SOURCES.to_vec()
}

/// What one manifest's `[dependencies]` declared, by kind.
#[derive(Default)]
struct LoadedDeps {
    deps: Vec<Dependency>,
    cpp: Vec<CppDep>,
    via: Vec<ViaDep>,
    namespaces: Vec<LiftedNamespace>,
}

struct Loader<'a> {
    map: &'a mut SourceMap,
    diags: &'a mut Diagnostics,
    modules: Vec<Module>,
    /// Canonical manifest path to module, so a diamond dependency loads once.
    by_path: HashMap<PathBuf, ModuleId>,
    /// Every source pattern expanded, with what it matched (`Workspace::globs`).
    globs: Vec<(String, Vec<PathBuf>)>,
    /// The lockfile and the cache of git sources; `None` only while the prelude loads,
    /// which fetches nothing.
    fetcher: Option<fetch::Fetcher>,
    /// What the build is for, whose `target.<os>` tables apply.
    target: Target,
    /// The manifests of modules for another version of Dazzle, each said once.
    not_for_this_dazzle: HashSet<PathBuf>,
    /// Where the folders of the checkouts read are, for the paths that may not lead out of them.
    real_folders: fetch::RealFolders,
}

impl<'a> Loader<'a> {
    fn type_error(&mut self, file: FileId, value: &Value, what: &str, expected: &str) {
        self.diags.push(
            Diagnostic::error(codes::MANIFEST_BAD_VALUE, format!("`{what}` must be {expected}"))
                .at(file, value.span(), format!("this is {}", value.type_name())),
        );
    }

    fn enum_error(&mut self, file: FileId, value: &Value, what: &str, allowed: &[&str]) {
        let list = allowed.iter().map(|a| format!("\"{a}\"")).collect::<Vec<_>>().join(", ");
        self.diags.push(
            Diagnostic::error(codes::MANIFEST_BAD_VALUE, format!("invalid value for `{what}`"))
                .at(file, value.span(), "not one of the allowed values")
                .with_help(format!("valid values are {list}")),
        );
    }
}

/// A key the table named `table` does not have.
fn unknown_key(file: FileId, entry: &toml::Entry, table: &str) -> Diagnostic {
    Diagnostic::error(
        codes::MANIFEST_BAD_VALUE,
        format!("unknown key `{}` in `[{table}]`", entry.key),
    )
    .at(file, entry.key_span, "not a key of this table")
}

/// What a recipe's `language` may be: what no file name `dz` compiles says (spec §15.1).
const LANGUAGES: &[&str] = &["objective-c", "objective-c++"];

/// Whether Dazzle source can use `s` as a name (spec §2.3, §2.7).
fn is_a_name(s: &str) -> bool {
    s.starts_with(|c: char| c == '_' || c.is_alphabetic())
        && s.chars().all(|c| c == '_' || c.is_alphanumeric())
        && dz_lex::keyword(s).is_none()
        && !dz_lex::RESERVED.contains(&s)
}

/// The lists one C++ table contributes, gathered before they become a [`CppConfig`].
#[derive(Default)]
struct Lists {
    /// A `target` table's of a system this build is not for: read for its mistakes, and then
    /// dropped.
    elsewhere: bool,
    sources: Vec<PathBuf>,
    headers: Vec<PathBuf>,
    include_dirs: Vec<PathBuf>,
    defines: Vec<String>,
    lib_dirs: Vec<PathBuf>,
    link_libs: Vec<String>,
    frameworks: Vec<String>,
    language: Option<String>,
    flags: Vec<String>,
    import: Vec<(String, Span)>,
    /// The other targets that import a header: see [`CppLib::imports_for`].
    imports_for: Vec<String>,
    keeps: Option<Vec<(String, Span)>>,
    thread_safe: ThreadSafe<(String, Span)>,
    frees: Vec<(String, Span)>,
    spans: Vec<(String, Span)>,
    same_thread: Vec<(String, Span)>,
    static_text: Vec<(String, Span)>,
    owns: Vec<(String, Span)>,
    send: Vec<(String, Span)>,
    tags: Vec<TagKey>,
    rename: Vec<Rename>,
    /// `cmake = "…"`: the folder, checked to hold a `CMakeLists.txt`.
    cmake: Option<PathBuf>,
    options: Vec<(String, String)>,
    /// `uses = ["sdl3"]`: other recipes of this manifest whose headers this one's sources
    /// include.
    uses: Vec<(String, Span)>,
    /// The keys that say how to compile a library from source, which a CMake build says
    /// instead: refused alongside `cmake` (spec §15.1).
    compile_keys: Vec<(String, Span)>,
}

/// `[fmt]`: what a project says of `dz fmt`'s layout (spec §3.1, §17.3; D-0133).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FmtConfig {
    /// Where parameter lists, literals and arrays break, and short arms stop fitting.
    pub max_width: usize,
    /// A `switch` arm whose body is one value on its `case` line.
    pub compact_arms: bool,
}

impl Default for FmtConfig {
    fn default() -> Self {
        FmtConfig { max_width: 100, compact_arms: true }
    }
}

/// The narrowest and widest `max_width` taken: below 40 every list breaks, and past 400 a
/// line is no longer read.
const FMT_WIDTH: std::ops::RangeInclusive<i64> = 40..=400;

/// A manifest's `[fmt]`, or the defaults where it says nothing; a wrong key or value is
/// reported, and its default kept.
pub fn fmt_config(file: FileId, doc: &Document, diags: &mut Diagnostics) -> FmtConfig {
    let mut cfg = FmtConfig::default();
    let Some(table) = doc.table("fmt") else { return cfg };
    for entry in &table.entries {
        let bad = |what: &str| {
            Diagnostic::error(
                codes::MANIFEST_BAD_VALUE,
                format!("`fmt.{}` must be {what}", entry.key),
            )
            .at(
                file,
                entry.value.span(),
                format!("this is {}", entry.value.type_name()),
            )
        };
        match (entry.key.as_str(), &entry.value) {
            ("max_width", Value::Int(n, _)) if FMT_WIDTH.contains(n) => cfg.max_width = *n as usize,
            ("max_width", _) => diags.push(bad("an integer from 40 to 400")),
            ("compact_arms", Value::Bool(b, _)) => cfg.compact_arms = *b,
            ("compact_arms", _) => diags.push(bad("`true` or `false`")),
            (key, _) => diags.push(
                Diagnostic::error(
                    codes::MANIFEST_BAD_VALUE,
                    format!("unknown key `{key}` in `[fmt]`"),
                )
                .at(file, entry.key_span, "not a key of this table")
                .with_help("the keys here are `max_width` and `compact_arms` (spec §17.3)"),
            ),
        }
    }
    cfg
}

/// The `[fmt]` of the project `file` is in: the nearest `dazzle.toml` in its folder or above,
/// read into `map`, its mistakes into `diags`. The defaults for a file in no project, or one
/// that cannot be read.
pub fn fmt_config_near(file: &Path, map: &mut SourceMap, diags: &mut Diagnostics) -> FmtConfig {
    let start = file.canonicalize().unwrap_or_else(|_| file.to_path_buf());
    let Some(manifest) =
        start.ancestors().skip(1).map(|d| d.join("dazzle.toml")).find(|m| m.is_file())
    else {
        return FmtConfig::default();
    };
    let Ok(text) = std::fs::read_to_string(&manifest) else { return FmtConfig::default() };
    let id = map.add(manifest, text.clone());
    let doc = toml::parse(id, &text, diags);
    fmt_config(id, &doc, diags)
}

fn as_str(v: &Value) -> Option<&str> {
    match v {
        Value::Str(s, _) => Some(s),
        _ => None,
    }
}

/// `path` spelt one way: its symbolic links resolved, so a project reached through one
/// (macOS's temporary folder, `/var` to `/private/var`, or a link of the user's) is the same
/// folder whether it was named from inside, where the working folder comes back resolved,
/// or by the path the link gives. A path that does not exist is made absolute against the
/// working folder, `.` and `..` collapsed.
fn absolute(path: &Path) -> PathBuf {
    if let Ok(real) = std::fs::canonicalize(path) {
        return without_verbatim(real);
    }
    if path.is_absolute() {
        return normalize(path);
    }
    normalize(&std::env::current_dir().map_or_else(|_| path.to_path_buf(), |cwd| cwd.join(path)))
}

/// Windows' canonical `\\?\C:\…` as `C:\…`, which a C compiler takes and a diagnostic reads
/// plainly. Only before a drive letter: `\\?\UNC\server\…` means a share, and stripped it
/// would name nothing.
fn without_verbatim(path: PathBuf) -> PathBuf {
    let text = path.to_string_lossy();
    match text.strip_prefix(r"\\?\") {
        Some(rest) if rest.as_bytes().get(1) == Some(&b':') => PathBuf::from(rest),
        _ => path,
    }
}

/// Collapse `.` and `..` lexically.
///
/// Not `canonicalize`: that requires the path to exist and, on Windows, returns a `\\?\`
/// UNC path that would then show up in every diagnostic. Paths here only ever appear in
/// messages, so a purely textual normalisation is both sufficient and prettier.
fn normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for part in path.components() {
        match part {
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => {
                // Only pop a real directory name; keep `..` that would escape the root.
                let popped =
                    matches!(out.components().next_back(), Some(std::path::Component::Normal(_)))
                        && out.pop();
                if !popped {
                    out.push("..");
                }
            }
            other => out.push(other.as_os_str()),
        }
    }
    if out.as_os_str().is_empty() {
        PathBuf::from(".")
    } else {
        out
    }
}
