//! Projects and the workspace graph (spec §3.1).
//!
//! **A module is a project and a project is a module.** A `dazzle.toml` declares one
//! module and lists the files that belong to it; folders carry no meaning. Dependencies
//! name other manifests by path, and the graph they form must be acyclic (spec §3.2).

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use dz_diag::{codes, Diagnostic, Diagnostics};
use dz_span::{FileId, SourceMap, Span};

pub mod cmake;
pub mod cname;
pub mod compat;
pub mod fetch;
pub mod toml;

pub use cmake::CmakeBuild;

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

/// A text under a manifest's `[build]`, with nothing said of a manifest that is wrong: loading
/// it says that.
fn manifest_build(manifest: &Path, key: &str) -> Option<String> {
    let text = std::fs::read_to_string(manifest).ok()?;
    let mut map = SourceMap::new();
    let id = map.add(manifest.to_owned(), text.clone());
    let doc = toml::parse(id, &text, &mut Diagnostics::new());
    doc.table("build").and_then(|t| t.get(key)).and_then(as_str).map(str::to_owned)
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
        ] {
            let (ours, theirs) = list;
            for f in theirs {
                if !ours.contains(&f) {
                    ours.push(f);
                }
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

/// `dz run lone.dz`: a source file where a project goes. Read as a manifest it gave an error for
/// each of its lines, about a `[module]` table nobody left out.
fn source_for_a_project(file: &Path) -> Diagnostic {
    let project = std::path::absolute(file).ok().and_then(|f| {
        f.ancestors().skip(1).find(|d| d.join("dazzle.toml").is_file()).map(normalize)
    });
    let help = match project {
        Some(folder) => format!("give the folder of its project: {}", folder.display()),
        None => "`dz new <name>` makes a project: the file goes in its `src` folder, and the \
                 folder is what `dz` takes (spec §3.1)"
            .to_owned(),
    };
    Diagnostic::error(
        codes::MANIFEST_MISSING,
        format!("{} is a source file, and `dz` takes a project's folder", file.display()),
    )
    .with_help(help)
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
        let sides = |d: &str| match r.from.rfind(['.', ':']) {
            Some(at) => format!("{}{d}", &r.from[..=at]),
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
                     with its type, `\"Style.in\"`, and a method or an enumerator as \
                     `\"Type::name\"` (spec §15.1)",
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
    let functions: Vec<(String, Span)> =
        entries.iter().filter(|(n, _)| !n.contains('.')).cloned().collect();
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
            // The recipe is this manifest's, or a dependency's that carries it for its users
            // (spec §15.1): the first one found, nearest first.
            let recipe = std::iter::once(id)
                .chain(ws.module(id).deps.iter().map(|d| d.module))
                .find_map(|m| ws.module(m).cpp.libs.iter().find(|l| l.name == dep.recipe).cloned());
            let Some(recipe) = recipe else {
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
                        }
                        let static_text =
                            recipe.static_text.iter().map(|(n, _)| n.clone()).collect();
                        let owns = recipe.owns.iter().map(|(n, _)| n.clone()).collect();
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
                        .with_help(libc_dev_help(std::env::consts::OS));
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
                        .with_help(header_failed_help(ws.target));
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
    ("<std>/core/as.dz", include_str!("std/core/as.dz")),
    ("<std>/core/assert.dz", include_str!("std/core/assert.dz")),
    ("<std>/core/assign_ops.dz", include_str!("std/core/assign_ops.dz")),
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
    ("<std>/core/replace.dz", include_str!("std/core/replace.dz")),
    ("<std>/core/reference.dz", include_str!("std/core/reference.dz")),
    ("<std>/core/reverse.dz", include_str!("std/core/reverse.dz")),
    ("<std>/core/take.dz", include_str!("std/core/take.dz")),
    ("<std>/io/directory.dz", include_str!("std/io/directory.dz")),
    ("<std>/io/file.dz", include_str!("std/io/file.dz")),
    ("<std>/io/file_mode.dz", include_str!("std/io/file_mode.dz")),
    ("<std>/io/io_error.dz", include_str!("std/io/io_error.dz")),
    ("<std>/io/native.dz", include_str!("std/io/native.dz")),
    ("<std>/io/path.dz", include_str!("std/io/path.dz")),
    ("<std>/io/process.dz", include_str!("std/io/process.dz")),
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
    ("<std>/memory/scope_arena.dz", include_str!("std/memory/scope_arena.dz")),
    ("<std>/memory/scope_pool.dz", include_str!("std/memory/scope_pool.dz")),
    ("<std>/memory/shared_arena.dz", include_str!("std/memory/shared_arena.dz")),
    ("<std>/memory/tracker.dz", include_str!("std/memory/tracker.dz")),
    ("<std>/memory/unguarded.dz", include_str!("std/memory/unguarded.dz")),
    ("<std>/memory/weak.dz", include_str!("std/memory/weak.dz")),
    ("<std>/random/random.dz", include_str!("std/random/random.dz")),
    ("<std>/random/random_state.dz", include_str!("std/random/random_state.dz")),
    ("<std>/reflect/field_info.dz", include_str!("std/reflect/field_info.dz")),
    ("<std>/reflect/type.dz", include_str!("std/reflect/type.dz")),
    ("<std>/reflect/type_kind.dz", include_str!("std/reflect/type_kind.dz")),
    ("<std>/reflect/type_row.dz", include_str!("std/reflect/type_row.dz")),
    ("<std>/reflect/variant_info.dz", include_str!("std/reflect/variant_info.dz")),
    ("<std>/reflect/visibility.dz", include_str!("std/reflect/visibility.dz")),
    ("<std>/sync/atomic.dz", include_str!("std/sync/atomic.dz")),
    ("<std>/sync/mutex.dz", include_str!("std/sync/mutex.dz")),
    ("<std>/sync/parallel_iterate.dz", include_str!("std/sync/parallel_iterate.dz")),
    ("<std>/sync/mutex_guard.dz", include_str!("std/sync/mutex_guard.dz")),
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
    let mut out: Vec<PathBuf> = glob::glob(pattern)?
        .flatten()
        .filter(|path| !fetch::glob_entered_checkout(&base, path))
        .collect();
    out.sort();
    Ok(out)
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
}

impl<'a> Loader<'a> {
    /// Add the prelude as module 0 (spec §3.2, §18.23).
    ///
    /// It is a real module in every respect except that its source comes from the compiler
    /// rather than from disk: it goes into the `SourceMap` under a pseudo-path, so a
    /// diagnostic inside it renders with a caret and a line number exactly as any other
    /// file's would. That matters — a mistake in the prelude is a compiler bug, and it
    /// should be as readable as a user's.
    fn add_prelude(&mut self) -> ModuleId {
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
                    // std's bodies are trusted already (D-0094 point 8), so it vouches for
                    // the C library it calls.
                    keeps: Some(Vec::new()),
                    // `malloc` and `free` may be called from any thread (spec §22.5).
                    thread_safe: ThreadSafe::All,
                    frees: Vec::new(),
                    spans: Vec::new(),
                    same_thread: Vec::new(),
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
    fn load_module(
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
                    None => self.diags.push(Diagnostic::error(codes::MANIFEST_MISSING, msg)),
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

    /// `[dependencies]`' `path`s in a fetched module name nothing outside its checkout (spec
    /// §3.2, T-0869): its commit says what is in it, and what a path climbs out to is whatever
    /// this machine has there, another package or the files of whoever builds it. Its `sources`
    /// are asked as they are expanded, and a recipe's paths as they are read.
    fn dependencies_stay_in_checkout(&mut self, file: FileId, doc: &Document, root_dir: &Path) {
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
    fn stays_in_checkout(
        &mut self,
        file: FileId,
        written: &str,
        span: Span,
        base: &Path,
        path: &Path,
    ) -> bool {
        // A project's own recipe may build a fetched library with a file of the project's.
        let fetched = fetch::checkout_of(&normalize(self.map.get(file).path())).is_some();
        if !fetched || !fetch::leads_out(base, path) {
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
    fn flags_are_its_own(&mut self, file: FileId, entry: &toml::Entry) -> bool {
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
    fn recipe_stays_in_checkout(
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
    fn imports_stay_in_checkout(&mut self, file: FileId, l: &Lists, module: &Lists) {
        for (header, span) in l.import.iter().filter(|(h, _)| !Path::new(h).is_absolute()) {
            let mut dirs = l.include_dirs.iter().chain(&module.include_dirs);
            if let Some(dir) = dirs.find(|d| d.join(header).is_file()) {
                self.stays_in_checkout(file, header, *span, dir, &dir.join(header));
            }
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

    fn load_dependencies(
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
    fn name_picks(&mut self, file: FileId, doc: &Document, deps: &LoadedDeps) -> Vec<NamePick> {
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
    fn flag_decls(&mut self, file: FileId, doc: &Document) -> Vec<FlagDecl> {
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
    fn git_pin(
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
    fn git_checkout(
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

    /// `namespaces = ["ImGui", "b2::detail"]` on the `cpp` dependency `dep` (spec §15.2):
    /// each a path of identifiers. Whether the header has it is name resolution's to say.
    fn lifted_namespaces(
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

    /// `files`' entries: paths inside the project that exist, as written.
    fn program_files(&mut self, file: FileId, v: &Value, root_dir: &Path) -> Vec<String> {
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

    fn dependency_flags(
        &mut self,
        file: FileId,
        alias: &str,
        fields: &[toml::Entry],
    ) -> Vec<(String, Span)> {
        self.name_list(file, alias, fields, "flags", "an array of flag names")
    }

    /// A dependency's list of names, `flags` or `export`; absent is empty.
    fn name_list(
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

    fn build_config(&mut self, file: FileId, doc: &Document, root_dir: &Path) -> BuildConfig {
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
                    "a program is set up before its `main`",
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

    /// `[cpp]`, `[cpp.target.<os>]`, `[cpp.libs.<name>]` and `[cpp.libs.<name>.target.<os>]`
    /// (spec §15.1). A target section adds to its base table and only the host's is kept,
    /// but every section is checked, so a recipe that is wrong for another platform says so
    /// on this one too.
    fn cpp_config(&mut self, file: FileId, doc: &Document, root_dir: &Path) -> CppConfig {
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
        for table in &doc.tables {
            let parts: Vec<&str> = table.name.split('.').collect();
            match parts[..] {
                ["cpp"] => {
                    self.cpp_section(file, table, root_dir, MANIFEST_DIR, MODULE_KEYS, &mut module)
                }
                ["cpp", "target", os] => {
                    let applies = self.check_target(file, table, os) && os == host;
                    let mut elsewhere = Lists::default();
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
                        let mut elsewhere = Lists::default();
                        let out = if applies { &mut libs[idx].2 } else { &mut elsewhere };
                        self.cpp_section(file, table, &base, LIB_ROOT, LIB_TARGET_KEYS, out);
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
                    keeps: l.keeps,
                    thread_safe: l.thread_safe,
                    frees: l.frees,
                    spans: l.spans,
                    same_thread: l.same_thread,
                    static_text: l.static_text,
                    owns: l.owns,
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
                    Value::Array(..) => out.thread_safe = ThreadSafe::Only(Vec::new()),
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
                    // Checked against the manifest's other recipes once all are read.
                    "uses" => out.uses.push((s.clone(), *span)),
                    "sources" => {
                        self.lib_sources(file, base, base_desc, s, *span, &mut out.sources)
                    }
                    _ => {
                        let dir = normalize(&base.join(s));
                        if self.recipe_stays_in_checkout(file, s, *span, base) && !dir.is_dir() {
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

    fn check_target(&mut self, file: FileId, table: &Table, os: &str) -> bool {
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
    keeps: Option<Vec<(String, Span)>>,
    thread_safe: ThreadSafe<(String, Span)>,
    frees: Vec<(String, Span)>,
    spans: Vec<(String, Span)>,
    same_thread: Vec<(String, Span)>,
    static_text: Vec<(String, Span)>,
    owns: Vec<(String, Span)>,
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
