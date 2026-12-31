//! How the C++ compiler `dz` drives is spoken to (T-0253).
//!
//! `dz` was written against GCC's command line, which clang++, g++ and `c++` all speak.
//! `cl.exe` speaks MSVC's: other spellings for the same flags, an object named by `/Fo`, an
//! executable by `/Fe`, its dependencies as JSON, and its diagnostics on standard output. It
//! also needs the environment a Visual Studio Developer Prompt sets (`INCLUDE`, `LIB`, and a
//! `PATH` holding its linker), which `dz` finds itself rather than requiring the prompt.
//!
//! Everything that differs between the two is here, asked for by the build, so the build
//! writes no flag of either family itself.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use dz_project::Optimize;

/// Which command line a compiler speaks.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Family {
    /// clang++, g++, `c++`, and anything else not named below.
    Gnu,
    /// `cl.exe`. Told by its name, since it has no `--version` to ask; `clang-cl` speaks the
    /// same command line but is not supported yet, being neither family's tools.
    Msvc,
}

pub fn family(cxx: &str) -> Family {
    let stem = Path::new(cxx).file_stem().map(|s| s.to_string_lossy().to_ascii_lowercase());
    match stem.as_deref() {
        Some("cl") => Family::Msvc,
        _ => Family::Gnu,
    }
}

pub fn is_msvc(cxx: &str) -> bool {
    family(cxx) == Family::Msvc
}

/// The compiler `cxx` names, as a path when `cl` is not on the `PATH` but Visual Studio
/// has one: the build stamp and the object cache key on the compiler's file, so they need
/// one they can find. Anything else is returned as it was given.
pub fn resolve(cxx: &str) -> String {
    #[cfg(windows)]
    if is_msvc(cxx) && Path::new(cxx).components().count() == 1 {
        if let Some(tool) = msvc_tool() {
            return tool.path().to_string_lossy().into_owned();
        }
    }
    // The TCC shipped with `dz` answers to its name where the user has installed none.
    if matches!(cxx, "tcc" | "tcc.exe") && crate::fresh::which(cxx).is_none() {
        if let Some(tcc) = bundled_tcc() {
            return tcc.to_string_lossy().into_owned();
        }
    }
    cxx.to_owned()
}

/// A command running `program` (the compiler, or a tool it needs such as CMake) with the
/// environment `cxx` needs.
pub fn command_for(cxx: &str, program: impl AsRef<std::ffi::OsStr>) -> Command {
    let command = Command::new(program);
    #[cfg(windows)]
    if is_msvc(cxx) {
        if let Some(tool) = msvc_tool() {
            let mut command = command;
            command.envs(tool.env().into_iter().map(|(k, v)| (k, v)));
            return command;
        }
    }
    #[cfg(not(windows))]
    let _ = cxx;
    command
}

/// The compiler whose environment a build with `cc` and `cxx` runs in: `cl.exe`'s where either
/// is it, since the other finds its own tools. `--cc cl` with `DZ_CXX=clang++` ran CMake
/// without it, and CMake, which links C by `cl.exe`'s rules, found no `rc.exe` (T-0772).
pub fn environment<'a>(cc: Option<&'a str>, cxx: &'a str) -> &'a str {
    cc.filter(|cc| is_msvc(cc)).unwrap_or(cxx)
}

/// CMake needs to find Ninja itself. Visual Studio's CMake workload installs
/// both, but an ordinary Windows shell often has neither on PATH.
pub fn cmake_command(cxx: &str, program: &str) -> Command {
    #[cfg(windows)]
    if is_msvc(cxx) {
        static TOOLS: std::sync::OnceLock<Option<PathBuf>> = std::sync::OnceLock::new();
        if let Some(dir) = TOOLS.get_or_init(vs_cmake_dir) {
            let mut cmd = command_for(cxx, program);
            let path = cmd
                .get_envs()
                .find(|(k, _)| k.eq_ignore_ascii_case("PATH"))
                .and_then(|(_, v)| v.map(std::ffi::OsStr::to_owned))
                .or_else(|| std::env::var_os("PATH"))
                .unwrap_or_default();
            let dirs =
                std::env::split_paths(&path).chain([dir.join("CMake/bin"), dir.join("Ninja")]);
            if let Ok(path) = std::env::join_paths(dirs) {
                cmd.env("PATH", path);
            }
            return cmd;
        }
    }
    let mut cmd = command_for(cxx, program);
    if !CHAR_HAS_SIGN {
        // What CMake begins a project's own flags with.
        for var in ["CFLAGS", "CXXFLAGS"] {
            let own = std::env::var(var).unwrap_or_default();
            cmd.env(var, format!("-fsigned-char {own}").trim_end());
        }
    }
    cmd
}

#[cfg(windows)]
fn vs_cmake_dir() -> Option<PathBuf> {
    if crate::fresh::which("cmake").is_some() && crate::fresh::which("ninja").is_some() {
        return None;
    }
    let installer = PathBuf::from(std::env::var_os("ProgramFiles(x86)")?)
        .join("Microsoft Visual Studio/Installer/vswhere.exe");
    let output = Command::new(installer)
        .args([
            "-latest",
            "-products",
            "*",
            "-requires",
            "Microsoft.VisualStudio.Component.VC.CMake.Project",
            "-property",
            "installationPath",
            "-utf8",
        ])
        .output()
        .ok()?;
    let root = std::str::from_utf8(&output.stdout).ok()?.trim();
    (output.status.success() && !root.is_empty())
        .then(|| Path::new(root).join("Common7/IDE/CommonExtensions/Microsoft/CMake"))
}

/// Whether a plain `char` has a sign here with nothing said. Where it has none, ARM Linux among them,
/// every C compiler is told that it has, so that a program is the same on each system (D-0286).
const CHAR_HAS_SIGN: bool = cfg!(any(
    windows,
    target_vendor = "apple",
    target_arch = "x86_64",
    target_arch = "x86",
    target_family = "wasm"
));

/// A command running the compiler itself. The bundled TCC is told where its own headers and
/// `libtcc1.a` are, since they are wherever the release was unpacked (T-0347).
pub fn command(cxx: &str) -> Command {
    let mut command = command_for(cxx, cxx);
    if !CHAR_HAS_SIGN {
        command.arg("-fsigned-char");
    }
    let same = |t: &Path| {
        t == Path::new(cxx) || t.canonicalize().ok() == Path::new(cxx).canonicalize().ok()
    };
    let named_so = Path::new(cxx).file_stem().is_some_and(|n| n == "tcc");
    if let Some(dir) = bundled_tcc().filter(|t| named_so && same(t)).and_then(Path::parent) {
        command.arg(format!("-B{}", dir.display()));
    }
    command
}

/// The TCC shipped with `dz` (T-0347), in a `lib/tcc/` beside the executable or beside the
/// folder it is in, as a release unpacks:
///
/// ```text
/// dazzle-<target>/
///   bin/dz                  (or dz.exe)
///   lib/tcc/tcc             (or tcc.exe), with TCC's `include/` and `libtcc1.a` beside it
/// ```
///
/// Not on the `PATH`, so a `tcc` the user installed is never shadowed, nor this one taken
/// for theirs. `cargo build` bundles nothing; a TCC put in `target/debug/lib/tcc/` is found
/// as a release's is, which is how CI tests it.
pub fn bundled_tcc() -> Option<&'static Path> {
    static TCC: std::sync::OnceLock<Option<PathBuf>> = std::sync::OnceLock::new();
    TCC.get_or_init(|| {
        let exe = std::env::current_exe().ok()?;
        let dir = exe.parent()?;
        let name = if cfg!(windows) { "tcc.exe" } else { "tcc" };
        [Some(dir.join("lib")), dir.parent().map(|p| p.join("lib"))]
            .into_iter()
            .flatten()
            .map(|lib| lib.join("tcc").join(name))
            .find(|tcc| tcc.is_file())
    })
    .as_deref()
}

/// What the compiler said about a file it refused. `cl.exe` writes its diagnostics to
/// standard output, after a line naming the file it is compiling, which says nothing.
pub fn complaints(cxx: &str, out: &Output) -> String {
    let stderr = String::from_utf8_lossy(&out.stderr);
    if !is_msvc(cxx) {
        return stderr.into_owned();
    }
    let stdout = String::from_utf8_lossy(&out.stdout);
    let said: Vec<&str> = stdout.lines().filter(|line| !names_a_source(line)).collect();
    let mut text = said.join("\n");
    if !stderr.trim().is_empty() {
        text.push('\n');
        text.push_str(&stderr);
    }
    text
}

/// A line that is only a source file's name, as `cl.exe` prints for each one it compiles.
fn names_a_source(line: &str) -> bool {
    let line = line.trim();
    !line.is_empty()
        && !line.contains([' ', '/', '\\', ':'])
        && [".cpp", ".cc", ".cxx", ".c"].iter().any(|ext| line.ends_with(ext))
}

/// The flags that make an optimisation level, for the generated code and the libraries
/// alike. Bounds checks are not a build setting (spec §5.3), so none of these turns one off.
pub fn optimisation(cxx: &str, level: Optimize) -> Vec<String> {
    let flags: &[&str] = match (family(cxx), level) {
        (Family::Gnu, Optimize::Debug) => &["-O0", "-g"],
        (Family::Gnu, Optimize::Release) => &["-O2"],
        (Family::Gnu, Optimize::Shipping) => &["-O3", "-DNDEBUG"],
        // `/Z7` puts the debug information in each object rather than in one `.pdb` that every
        // compile running at once would have to share.
        (Family::Msvc, Optimize::Debug) => &["/Od", "/Z7"],
        (Family::Msvc, Optimize::Release) => &["/O2"],
        (Family::Msvc, Optimize::Shipping) => &["/O2", "/DNDEBUG"],
    };
    flags.iter().map(|f| (*f).to_owned()).collect()
}

/// `-std=c++17`, or `/std:c++17`. MSVC has no `/std:c++23`; past C++20 it is `c++latest`.
pub fn standard(cxx: &str, standard: &str) -> String {
    match family(cxx) {
        Family::Gnu => format!("-std={standard}"),
        Family::Msvc => match standard {
            "c++14" | "c++17" | "c++20" => format!("/std:{standard}"),
            _ => "/std:c++latest".to_owned(),
        },
    }
}

pub fn define(cxx: &str, define: &str) -> String {
    match family(cxx) {
        Family::Gnu => format!("-D{define}"),
        Family::Msvc => format!("/D{define}"),
    }
}

pub fn include_dir(cxx: &str, dir: &Path) -> String {
    match family(cxx) {
        Family::Gnu => format!("-I{}", dir.display()),
        Family::Msvc => format!("/I{}", dir.display()),
    }
}

/// The language a library's source is compiled as, which a recipe may change by adding its
/// own after (`-x objective-c`).
pub fn language(cxx: &str, c: bool, cpp_standard: &str) -> Vec<String> {
    match (family(cxx), c) {
        (Family::Gnu, true) => vec!["-x".to_owned(), "c".to_owned()],
        (Family::Gnu, false) => {
            vec!["-x".to_owned(), "c++".to_owned(), standard(cxx, cpp_standard)]
        }
        (Family::Msvc, true) => vec!["/nologo".to_owned(), "/TC".to_owned(), "/utf-8".to_owned()],
        (Family::Msvc, false) => vec![
            "/nologo".to_owned(),
            "/TP".to_owned(),
            "/utf-8".to_owned(),
            // C++ exceptions, as CMake and Visual Studio's own projects compile: without it
            // MSVC unwinds nothing, and a wrapper's `try` is not there (D-0149).
            "/EHsc".to_owned(),
            standard(cxx, cpp_standard),
        ],
    }
}

/// A recipe's own `flags`, which manifests write in GCC's spelling (`-std=c17`, `-include
/// sokol_gfx.h`), so one recipe serves every compiler. For `cl.exe` the ones with a
/// counterpart are translated; any other is passed as written, and `cl.exe` says it ignored
/// it (`-x objective-c` is macOS's, in a table `cl.exe` never reads).
pub fn recipe_flags(cxx: &str, flags: &[String]) -> Vec<String> {
    if !is_msvc(cxx) {
        return flags.to_vec();
    }
    let mut out = Vec::new();
    let mut flags = flags.iter();
    while let Some(flag) = flags.next() {
        let translated = if let Some(std) = flag.strip_prefix("-std=") {
            if std.starts_with("c++") || std.starts_with("gnu++") {
                standard(cxx, &std.replace("gnu++", "c++"))
            } else {
                // `cl.exe` knows `c11` and `c17`; GNU dialects are those plus extensions.
                format!("/std:{}", std.replace("gnu", "c"))
            }
        } else if flag == "-include" {
            match flags.next() {
                Some(header) => format!("/FI{header}"),
                None => continue,
            }
        } else if let Some(header) = flag.strip_prefix("-include") {
            format!("/FI{header}")
        } else if let Some(rest) = flag.strip_prefix("-D") {
            format!("/D{rest}")
        } else if let Some(rest) = flag.strip_prefix("-I") {
            format!("/I{rest}")
        } else if flag == "-w" {
            "/w".to_owned()
        } else {
            flag.clone()
        };
        out.push(translated);
    }
    out
}

/// No warnings, for a library: they are not the project's to fix (invariant 7 is about the
/// code Dazzle generates).
pub fn no_warnings(cxx: &str) -> String {
    match family(cxx) {
        Family::Gnu => "-w".to_owned(),
        Family::Msvc => "/w".to_owned(),
    }
}

/// An object's extension: `cl.exe` names any other file it is given to link as an
/// "unrecognized source file type" (D9024), once per object.
pub fn object_ext(cxx: &str) -> &'static str {
    match family(cxx) {
        Family::Gnu => "o",
        Family::Msvc => "obj",
    }
}

/// Link-time optimisation: the flag each file is compiled with.
///
/// A release build with clang takes ThinLTO (T-0292). Its `-flto=auto` is full LTO, which
/// optimises the whole program on one core at every link: 27 s after a one-line change to a
/// 100-module project, against 1.4 s. A shipping build keeps full LTO, whose program runs up
/// to 9% faster on some of the benchmarks. g++'s `-flto=auto` already runs in parallel.
pub fn lto(cxx: &str, level: Optimize, gcc: bool) -> String {
    match family(cxx) {
        Family::Gnu if level == Optimize::Release && !gcc => THIN_LTO.to_owned(),
        // `=auto` runs the link-time work in parallel, and keeps g++ from printing a note
        // about running it serially.
        Family::Gnu => "-flto=auto".to_owned(),
        Family::Msvc => "/GL".to_owned(),
    }
}

pub const THIN_LTO: &str = "-flto=thin";

/// Compiling one file: `source` to `object`, with the headers it read listed in `depfile`,
/// if that is given.
/// `cl.exe` lists them as JSON, which `native::write_stamp` reads as it reads a make rule.
pub fn compile_one(
    cxx: &str,
    source: &Path,
    object: &Path,
    depfile: Option<&Path>,
) -> Vec<std::ffi::OsString> {
    let mut args: Vec<std::ffi::OsString> = Vec::new();
    match family(cxx) {
        Family::Gnu => {
            args.extend(["-c".into(), source.into(), "-o".into(), object.into()]);
            if let Some(depfile) = depfile {
                args.extend(["-MD".into(), "-MF".into(), depfile.into()]);
            }
        }
        Family::Msvc => {
            let mut fo = std::ffi::OsString::from("/Fo");
            fo.push(object);
            args.extend(["/c".into(), source.into(), fo]);
            if let Some(depfile) = depfile {
                args.extend(["/sourceDependencies".into(), depfile.into()]);
            }
        }
    }
    args
}

/// A header compiled once for the files that include it first (T-0765).
pub struct Precompiled<'a> {
    /// The header, which each of those files includes by its name, from its own folder.
    pub header: &'a Path,
    /// Where it is compiled to: a name that ends in `.gch`, since GCC finds one by its name.
    pub to: &'a Path,
    /// `cl.exe` compiles a header through a source that includes it, to an object as well,
    /// which holds the header's types for the debugger and which it wants linked with every
    /// object compiled over the header (LNK2011). The others use neither.
    pub source: &'a Path,
    pub object: &'a Path,
}

impl Precompiled<'_> {
    /// The arguments that compile it, after the flags of the files over it, listing what it
    /// read in `depfile`. `gcc` is whether the compiler is GCC and not clang.
    pub fn compile(&self, cxx: &str, gcc: bool, depfile: &Path) -> Vec<std::ffi::OsString> {
        let mut args: Vec<std::ffi::OsString> = Vec::new();
        match family(cxx) {
            Family::Gnu => {
                // Clang leaves the templates a header instantiates to each file over it unless
                // told, which was more than half the time of each of Jolt's wrappers.
                if !gcc {
                    args.push("-fpch-instantiate-templates".into());
                }
                args.extend(["-x".into(), "c++-header".into()]);
                args.extend(compile_one(cxx, self.header, self.to, Some(depfile)));
            }
            Family::Msvc => {
                args.extend(self.msvc("/Yc"));
                args.extend(compile_one(cxx, self.source, self.object, Some(depfile)));
            }
        }
        args
    }

    /// The arguments that compile a file over it.
    pub fn over(&self, cxx: &str, gcc: bool) -> Vec<std::ffi::OsString> {
        match family(cxx) {
            // GCC is given the header's name and looks for it with `.gch` after it.
            Family::Gnu if gcc => vec!["-include".into(), self.to.with_extension("").into()],
            Family::Gnu => vec!["-include-pch".into(), self.to.into()],
            Family::Msvc => self.msvc("/Yu"),
        }
    }

    /// `cl.exe`'s two flags: which `#include` ends what is precompiled, and the file.
    fn msvc(&self, through: &str) -> Vec<std::ffi::OsString> {
        let mut name = std::ffi::OsString::from(through);
        name.push(self.header.file_name().unwrap_or_default());
        let mut file = std::ffi::OsString::from("/Fp");
        file.push(self.to);
        vec![name, file]
    }
}

/// What the libraries the program links with become on the link's command line: `dirs` to
/// search, `libs` by name.
pub fn libraries(cxx: &str, dirs: &[PathBuf], libs: &[String]) -> Vec<String> {
    match family(cxx) {
        Family::Gnu => dirs
            .iter()
            .map(|d| format!("-L{}", d.display()))
            .chain(libs.iter().map(|l| format!("-l{l}")))
            .collect(),
        Family::Msvc => dirs
            .iter()
            .map(|d| format!("/LIBPATH:{}", d.display()))
            .chain(libs.iter().map(|l| {
                if l.ends_with(".lib") {
                    l.clone()
                } else {
                    format!("{l}.lib")
                }
            }))
            .collect(),
    }
}

/// The link: `objects` and then `link_args` (the libraries' objects and `libraries`' flags)
/// into `exe`. GCC's drivers take the compile flags too, which carry `-flto` and a
/// sanitizer's runtime; `cl.exe` hands what follows `/link` to `link.exe`.
pub fn link(
    cxx: &str,
    args: &[String],
    objects: &[PathBuf],
    link_args: &[String],
    exe: &Path,
    lto: bool,
    debug: bool,
) -> Command {
    let mut command = command(cxx);
    match family(cxx) {
        Family::Gnu => {
            command.args(args).args(objects).args(link_args);
            // Threads (spec §22.3) need it on older glibc, where they are not in libc itself.
            // Windows has its own threads, and MinGW's win32 thread model has no `-pthread`.
            if cfg!(not(windows)) {
                command.arg("-pthread");
            }
            command.arg("-o").arg(exe);
            // Last, so it covers only the libraries the driver adds of itself: libstdc++
            // and libm are then loaded only by a program that uses them.
            if cfg!(target_os = "linux") {
                command.arg("-Wl,--as-needed");
            }
        }
        Family::Msvc => {
            let mut fe = std::ffi::OsString::from("/Fe");
            fe.push(exe);
            command.args(args).arg(fe).args(objects).arg("/link");
            if lto {
                command.arg("/LTCG");
            }
            if debug {
                command.arg("/DEBUG");
            }
            command.args(link_args);
        }
    }
    command
}

/// The longest command line `fit_line` leaves as it is. Windows' is 32,767 UTF-16 units, the
/// program's path and the spaces and quotes between arguments included; this leaves room
/// for those.
const LONGEST_LINE: usize = 30_000;

/// `command`, which runs `compiler`, as it can run: past `LONGEST_LINE` its arguments are
/// written to `rsp` and it is handed `@rsp`, which GCC, Clang, `cl.exe` and emcc all read
/// (T-0748). A link of a C++ library's wrappers names hundreds of objects by their paths in
/// the shared cache, which Windows refused with "the filename or extension is too long".
/// An argument that is not Unicode leaves the command as it was.
pub fn fit_line(command: Command, compiler: &str, rsp: &Path) -> std::io::Result<Command> {
    let len = command.get_program().len() + command.get_args().map(|a| a.len() + 3).sum::<usize>();
    let args: Option<Vec<&str>> = command.get_args().map(|a| a.to_str()).collect();
    let Some(args) = args.filter(|_| len > LONGEST_LINE) else { return Ok(command) };
    std::fs::write(rsp, response_file(family(compiler), &args))?;
    let mut out = Command::new(command.get_program());
    for (key, value) in command.get_envs() {
        match value {
            Some(value) => out.env(key, value),
            None => out.env_remove(key),
        };
    }
    if let Some(dir) = command.get_current_dir() {
        out.current_dir(dir);
    }
    let mut at = std::ffi::OsString::from("@");
    at.push(rsp);
    out.arg(at);
    Ok(out)
}

/// `args` as a response file, one to a line, quoted as `family` reads them: GCC's and
/// Clang's backslash escapes a backslash or a quote anywhere, `cl.exe`'s only a run of them
/// before a quote, as on its command line.
///
/// In `cl.exe`'s, `/link` passes the linker only the rest of its own line, and a response
/// file cannot name another (T-0752): written one to a line, SDL 2's `/LIBPATH:` after it went
/// back to `cl.exe`, which ignored it. So what follows `/link` is split: the files, objects
/// and `.lib`s, which `cl.exe` hands the linker wherever they stand, stay one to a line
/// before it, and the linker's options, which are few, share its line, last.
fn response_file(family: Family, args: &[&str]) -> String {
    let link = args.iter().position(|a| *a == "/link").filter(|_| family == Family::Msvc);
    let Some(link) = link else {
        return args.iter().map(|a| quoted(family, a) + "\n").collect();
    };
    let (options, files): (Vec<&str>, Vec<&str>) =
        args[link + 1..].iter().partition(|a| a.starts_with('/') || a.starts_with('-'));
    let mut out: String =
        args[..link].iter().chain(&files).map(|a| quoted(family, a) + "\n").collect();
    out.push_str("/link");
    for option in options {
        out.push(' ');
        out.push_str(&quoted(family, option));
    }
    out.push('\n');
    out
}

/// One argument of a response file, in quotes, as `family` reads it.
fn quoted(family: Family, arg: &str) -> String {
    let mut out = String::from('"');
    match family {
        Family::Gnu => {
            for c in arg.chars() {
                if c == '\\' || c == '"' {
                    out.push('\\');
                }
                out.push(c);
            }
        }
        Family::Msvc => {
            // Each backslash is written as it is, and a run of them is written again
            // before a quote, the argument's own or the closing one, which a backslash
            // more escapes.
            let mut slashes = 0;
            for c in arg.chars() {
                match c {
                    '\\' => slashes += 1,
                    '"' => {
                        out.extend(std::iter::repeat_n('\\', slashes + 1));
                        slashes = 0;
                    }
                    _ => slashes = 0,
                }
                out.push(c);
            }
            out.extend(std::iter::repeat_n('\\', slashes));
        }
    }
    out.push('"');
    out
}

/// Use the active Developer Prompt or discover the native toolset and Windows SDK.
#[cfg(windows)]
fn msvc_tool() -> Option<&'static find_msvc_tools::Tool> {
    static TOOL: std::sync::OnceLock<Option<find_msvc_tools::Tool>> = std::sync::OnceLock::new();
    TOOL.get_or_init(|| find_msvc_tools::find_tool(std::env::consts::ARCH, "cl.exe")).as_ref()
}

/// The flag that keeps an optimised build right with the toolsets that need it, 14.50 and 14.51:
/// theirs reads a pointer from before a call that sets it, a null one in a map just made, with
/// `/O2 /GL` (T-1307). It costs a program 8% to 20%, where leaving `/GL` out costs up to three times.
/// Microsoft does not document it. 14.44 and older are right without it.
pub fn msvc_cure(cc: &str) -> Option<&'static str> {
    let named = msvc_toolset(Path::new(cc));
    #[cfg(windows)]
    let named = named.or_else(|| msvc_toolset(msvc_tool()?.path()));
    matches!(named?, (14, 50 | 51)).then_some("/d2SSAOptimizer-")
}

/// The toolset a `cl.exe` is of, by the folder it is installed in:
/// `VC/Tools/MSVC/14.50.35717/bin/Hostx64/x64/cl.exe` is of 14.50.
fn msvc_toolset(cl: &Path) -> Option<(u32, u32)> {
    let mut parts = cl.iter().skip_while(|p| !p.eq_ignore_ascii_case("MSVC")).skip(1);
    let mut version = parts.next()?.to_str()?.split('.');
    Some((version.next()?.parse().ok()?, version.next()?.parse().ok()?))
}

/// The native Windows toolset is the fallback when no GNU-style driver is installed.
pub fn native_compiler() -> Option<String> {
    #[cfg(windows)]
    {
        msvc_tool().map(|t| t.path().to_string_lossy().into_owned())
    }
    #[cfg(not(windows))]
    {
        None
    }
}

/// The clang Visual Studio installs beside its own toolset, its "C++ Clang tools" component:
/// the one release of clang known to compile that toolset's C++ headers, which refuse an
/// older one than they were written for (Visual Studio 18's want Clang 22, T-0768).
pub fn visual_studio_clang() -> Option<String> {
    #[cfg(windows)]
    {
        clang_beside(msvc_tool()?.path()).map(|p| p.to_string_lossy().into_owned())
    }
    #[cfg(not(windows))]
    {
        None
    }
}

/// The clang of the Visual Studio whose `cl.exe` this is: from `VC/Tools/MSVC/<version>/bin/
/// Hostx64/x64/cl.exe`, `VC/Tools/Llvm/x64/bin/clang.exe`.
#[cfg(any(windows, test))]
fn clang_beside(cl: &Path) -> Option<PathBuf> {
    let tools = cl.ancestors().find(|d| d.ends_with("VC/Tools"))?;
    let host = if cfg!(target_arch = "aarch64") { "ARM64" } else { "x64" };
    Some(tools.join("Llvm").join(host).join("bin").join("clang.exe")).filter(|c| c.is_file())
}

/// The files a dependency list names: `cl.exe`'s `/sourceDependencies` JSON, its source and
/// every header it included. `None` if `text` is not that.
pub fn json_dependencies(text: &str) -> Option<Vec<PathBuf>> {
    let value: serde_json::Value = serde_json::from_str(text).ok()?;
    let data = value.get("Data")?;
    let mut out = vec![PathBuf::from(data.get("Source")?.as_str()?)];
    for include in data.get("Includes")?.as_array()? {
        out.push(PathBuf::from(include.as_str()?));
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_toolsets_that_lose_a_pointer_are_cured() {
        let cl = |v: &str| format!("C:/VS/VC/Tools/MSVC/{v}/bin/Hostx64/x64/cl.exe");
        assert_eq!(msvc_cure(&cl("14.50.35717")), Some("/d2SSAOptimizer-"));
        assert_eq!(msvc_cure(&cl("14.44.35207")), None);
        assert_eq!(msvc_cure(&cl("14.52.37025")), None);
        assert_eq!(msvc_toolset(Path::new("cl")), None);
    }

    #[test]
    fn a_build_runs_in_the_environment_of_cl_where_either_compiler_is_it() {
        assert_eq!(environment(Some("C:/VC/bin/cl.exe"), "clang++"), "C:/VC/bin/cl.exe");
        assert_eq!(environment(Some("clang"), "cl"), "cl");
        assert_eq!(environment(Some("clang"), "clang++"), "clang++");
        assert_eq!(environment(None, "cl"), "cl");
    }

    #[test]
    fn cl_is_told_by_its_name() {
        assert_eq!(family("cl"), Family::Msvc);
        assert_eq!(family("CL.EXE"), Family::Msvc);
        #[cfg(windows)]
        assert_eq!(family(r"C:\VS\bin\Hostx64\x64\cl.exe"), Family::Msvc);
        for gnu in ["clang++", "g++", "c++", "/usr/bin/clang++-18", "clang-cl"] {
            assert_eq!(family(gnu), Family::Gnu, "{gnu}");
        }
    }

    /// Visual Studio's own clang is found from its `cl.exe`, and only where it is installed
    /// (T-0768).
    #[test]
    fn visual_studio_s_clang_is_found_beside_its_cl() {
        let dir = std::env::temp_dir().join(format!("dz_vs_clang_{}", std::process::id()));
        let tools = dir.join("VC").join("Tools");
        let cl = tools.join("MSVC/14.50.1/bin/Hostx64/x64/cl.exe");
        assert_eq!(clang_beside(&cl), None);
        let host = if cfg!(target_arch = "aarch64") { "ARM64" } else { "x64" };
        let clang = tools.join("Llvm").join(host).join("bin").join("clang.exe");
        std::fs::create_dir_all(clang.parent().unwrap()).unwrap();
        std::fs::write(&clang, "").unwrap();
        assert_eq!(clang_beside(&cl), Some(clang));
        assert_eq!(clang_beside(Path::new("cl.exe")), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_line_naming_the_file_cl_compiles_is_not_a_complaint() {
        assert!(names_a_source("main.cpp"));
        assert!(names_a_source("dz_runtime.cpp "));
        assert!(!names_a_source(r"C:\x\main.dz(3): error C2065: 'y': undeclared identifier"));
        assert!(!names_a_source("main.obj : error LNK2019: unresolved external symbol"));
    }

    #[test]
    fn msvc_dependencies_are_read_from_json() {
        let json = r#"{"Version":"1.2","Data":{"Source":"c:\\p\\a.cpp","ProvidedModule":"",
            "Includes":["c:\\p\\a.h","c:\\vs\\include\\new"],"ImportedModules":[],
            "ImportedHeaderUnits":[]}}"#;
        let deps = json_dependencies(json).unwrap();
        let deps: Vec<String> = deps.iter().map(|p| p.display().to_string()).collect();
        assert_eq!(deps, [r"c:\p\a.cpp", r"c:\p\a.h", r"c:\vs\include\new"]);
        assert!(json_dependencies("a.o: a.cpp a.h").is_none());
    }

    #[test]
    fn each_family_spells_the_same_flags_its_own_way() {
        assert_eq!(standard("g++", "c++17"), "-std=c++17");
        assert_eq!(standard("cl", "c++17"), "/std:c++17");
        assert_eq!(standard("cl", "c++23"), "/std:c++latest");
        assert_eq!(define("cl", "X=1"), "/DX=1");
        assert_eq!(
            libraries("cl", &[PathBuf::from("lib")], &["user32".into()]),
            ["/LIBPATH:lib", "user32.lib"]
        );
        assert_eq!(libraries("clang++", &[PathBuf::from("lib")], &["m".into()]), ["-Llib", "-lm"]);
    }

    #[test]
    fn a_recipes_gcc_flags_are_translated_for_cl() {
        let flags: Vec<String> =
            ["-std=c17", "-include", "sokol_gfx.h", "-DX=1", "-Iinc", "-w", "-x", "objective-c"]
                .map(str::to_owned)
                .to_vec();
        assert_eq!(
            recipe_flags("cl", &flags),
            ["/std:c17", "/FIsokol_gfx.h", "/DX=1", "/Iinc", "/w", "-x", "objective-c"]
        );
        assert_eq!(recipe_flags("g++", &flags), flags);
    }

    /// A response file reads back as the arguments it was written from, each family by its
    /// own rules (T-0748): a Windows path, a path ending in a backslash, a quote.
    #[test]
    fn a_response_file_holds_each_argument_as_its_compiler_reads_it() {
        let args = [r"C:\cache\wrap\a.obj", r"-LC:\lib\", "say \"hi\"", "plain"];
        assert_eq!(
            response_file(Family::Gnu, &args),
            "\"C:\\\\cache\\\\wrap\\\\a.obj\"\n\"-LC:\\\\lib\\\\\"\n\"say \\\"hi\\\"\"\n\"plain\"\n"
        );
        assert_eq!(
            response_file(Family::Msvc, &args),
            "\"C:\\cache\\wrap\\a.obj\"\n\"-LC:\\lib\\\\\"\n\"say \\\"hi\\\"\"\n\"plain\"\n"
        );
    }

    /// A short line is left as it is, and a long one is handed `@file` holding its arguments,
    /// with the environment it was given (T-0748).
    #[test]
    fn a_line_too_long_for_windows_goes_in_a_response_file() {
        let dir = std::env::temp_dir().join(format!("dz_fit_line_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let rsp = dir.join("link.rsp");
        let mut short = Command::new("cc");
        short.args(["a.o", "-o", "a"]);
        let short = fit_line(short, "cc", &rsp).unwrap();
        assert_eq!(short.get_args().count(), 3);
        assert!(!rsp.exists());
        let objects: Vec<String> =
            (0..2000).map(|i| format!("/cache/wrap/unit-{i:04}.o")).collect();
        let mut long = Command::new("cc");
        long.args(&objects).env("DZ_FIT", "1");
        let long = fit_line(long, "cc", &rsp).unwrap();
        let args: Vec<_> = long.get_args().collect();
        assert_eq!(args, [format!("@{}", rsp.display()).as_str()]);
        assert!(long.get_envs().any(|(k, v)| k == "DZ_FIT" && v == Some("1".as_ref())));
        let text = std::fs::read_to_string(&rsp).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(text.lines().count(), 2000);
        assert_eq!(text.lines().next(), Some("\"/cache/wrap/unit-0000.o\""));
    }

    /// In `cl.exe`'s response file, `/link` and the linker's options share the last line, and
    /// the files after `/link` stand one to a line before it (T-0752): `/link` passes on only
    /// the rest of its line, and written one to a line, the `/LIBPATH:` of SDL 2 built by CMake
    /// went back to `cl.exe`, which ignored it: "LNK1104: cannot open file
    /// 'SDL2-static.lib'". GCC's has no `/link`, and is written one to a line.
    #[test]
    fn cl_s_link_options_share_link_s_line() {
        let objects: Vec<String> = (0..3).map(|i| format!(r"C:\cache\wrap\unit-{i}.obj")).collect();
        let mut args = vec!["/Fea.exe", "main.obj", "/link", "/DEBUG"];
        args.extend(objects.iter().map(String::as_str));
        args.extend([r"/LIBPATH:C:\sdl2\lib", "SDL2-static.lib"]);
        assert_eq!(
            response_file(Family::Msvc, &args),
            [
                r#""/Fea.exe""#,
                r#""main.obj""#,
                r#""C:\cache\wrap\unit-0.obj""#,
                r#""C:\cache\wrap\unit-1.obj""#,
                r#""C:\cache\wrap\unit-2.obj""#,
                r#""SDL2-static.lib""#,
                r#"/link "/DEBUG" "/LIBPATH:C:\sdl2\lib""#,
                "",
            ]
            .join("\n")
        );
        assert_eq!(response_file(Family::Gnu, &["/link", "-o", "a"]).lines().count(), 3);
    }
}
