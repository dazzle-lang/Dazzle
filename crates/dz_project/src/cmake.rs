//! A library built by its own CMake (spec §15.1, D-0090): where its build lives, and what
//! its install says a program needs in order to use it.
//!
//! Running CMake is the CLI's job (`dz`'s `native.rs`): analysis is a pure function of
//! what is on disk, so it only *reads* an install here. The editor therefore sees a
//! library's headers once a build has installed them, and never builds anything itself.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use crate::Optimize;

/// `cmake = "vendor/SDL"` in a recipe.
#[derive(Debug, Clone)]
pub struct CmakeBuild {
    /// The folder holding the library's `CMakeLists.txt`.
    pub source: PathBuf,
    /// `options = { SDL_TEST_LIBRARY = false }`: `-D` settings for the configure step, with
    /// `true` and `false` already written as `ON` and `OFF`.
    pub options: Vec<(String, String)>,
    /// `build/cmake/<lib>/<config>/` under the root project. One tree per configuration,
    /// so switching between a debug and a release build does not rebuild the library.
    pub dir: PathBuf,
    /// CMake's name for the configuration the build mode picks: `Debug` or `Release`.
    pub config: &'static str,
    /// Whether an install was found when the workspace was loaded.
    pub installed: bool,
}

impl CmakeBuild {
    pub fn build_dir(&self) -> PathBuf {
        self.dir.join("build")
    }

    pub fn install_dir(&self) -> PathBuf {
        self.dir.join("install")
    }

    /// The file `dz` writes once a build has installed: a line saying what went into the
    /// build, a line saying what was built from, and the build's [`location`].
    pub fn stamp_path(&self) -> PathBuf {
        self.dir.join("dz-stamp")
    }

    /// Where this build lives; see [`location`].
    pub fn location(&self) -> String {
        location(&self.dir)
    }

    /// Whether the last install was made where this build lives. CMake writes absolute
    /// paths into its cache and into the install's pkg-config file, so one made in another
    /// folder, by a checkout moved or copied, names that folder throughout: `dz` builds it
    /// again, and until then it is not read.
    pub fn built_here(&self) -> bool {
        std::fs::read_to_string(self.stamp_path())
            .is_ok_and(|stamp| stamp.lines().nth(2) == Some(self.location().as_str()))
    }
}

/// Where a build in `dir` lives, written the same way however the project was named on the
/// command line (`examples/sdl3`, `./`, `src/..`): the nearest folder that exists, made
/// canonical, then the rest as written, since the build's own folder may not exist yet.
pub fn location(dir: &Path) -> String {
    let mut rest = Vec::new();
    let mut at = dir;
    loop {
        if let Ok(found) = std::fs::canonicalize(at) {
            let mut out = found;
            out.extend(rest.iter().rev());
            return out.to_string_lossy().into_owned();
        }
        match (at.file_name(), at.parent()) {
            // A relative path's last parent is empty, which names no folder; it means the
            // current one. Without this, `build/cmake/…` in a project with no `build/` yet
            // came back as written, and once the build made the folder, canonical: the stamp
            // a first `dz check .` wrote never matched again (T-0418).
            (Some(name), Some(parent)) => {
                rest.push(name.to_owned());
                at = if parent.as_os_str().is_empty() { Path::new(".") } else { parent };
            }
            _ => return dir.to_string_lossy().into_owned(),
        }
    }
}

/// The CMake configuration a build mode builds (D-0090). Release and shipping share one:
/// CMake's `Release` is already `-O3 -DNDEBUG`, which is what shipping asks for.
pub fn config_for(optimize: Optimize) -> &'static str {
    match optimize {
        Optimize::Debug => "Debug",
        Optimize::Release | Optimize::Shipping => "Release",
    }
}

/// What an install says a program needs to compile against it and link it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Usage {
    pub include_dirs: Vec<PathBuf>,
    /// For every translation unit that includes the library's headers, unlike a source
    /// recipe's `defines`, which build the library's own sources and nothing else.
    pub defines: Vec<String>,
    pub lib_dirs: Vec<PathBuf>,
    pub link_libs: Vec<String>,
    pub frameworks: Vec<String>,
    /// Everything else on the link line, in order: `-pthread`, a library named by its
    /// path, a `-Wl,` option.
    pub link_flags: Vec<String>,
    /// Each library the pkg-config file names that the install does not hold, with the
    /// file it does hold under that name and a Debug postfix, which is linked instead
    /// ([`debug_postfixed`], T-0408).
    pub renamed: Vec<(String, String)>,
}

/// Read what the library installed into `install`, or `None` when nothing is there yet.
///
/// The pkg-config file says how to use the library, and is what most CMake libraries
/// install (`lib/pkgconfig/sdl3.pc`). The build is static, so its private libraries are
/// linked too, and the packages it requires are followed when they were installed beside
/// it. One named after the recipe is preferred; otherwise there must be exactly one. With
/// none to go by, the install's `include/` is the include dir and every library it
/// installed is linked, in name order.
pub fn read_install(install: &Path, lib_name: &str) -> Option<Usage> {
    if !install.is_dir() {
        return None;
    }
    let pc_dirs: Vec<PathBuf> = ["lib/pkgconfig", "lib64/pkgconfig", "share/pkgconfig"]
        .iter()
        .map(|d| install.join(d))
        .filter(|d| d.is_dir())
        .collect();
    let mut pcs: Vec<PathBuf> = pc_dirs
        .iter()
        .flat_map(|d| std::fs::read_dir(d).into_iter().flatten().flatten())
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "pc"))
        .collect();
    pcs.sort();
    let stem = |p: &Path| p.file_stem().map(|s| s.to_string_lossy().to_lowercase());
    let chosen = pcs
        .iter()
        .find(|p| stem(p).as_deref() == Some(&lib_name.to_lowercase()))
        .or(if pcs.len() == 1 { pcs.first() } else { None });

    let mut usage = Usage::default();
    match chosen {
        Some(pc) => {
            let mut seen = HashSet::new();
            read_pc(pc, &pc_dirs, &mut seen, &mut usage);
            debug_postfixed(install, &mut usage);
        }
        None => installed_files(install, &mut usage),
    }
    Some(usage)
}

/// The postfixes a Debug build adds to a library's name, `CMAKE_DEBUG_POSTFIX` and its
/// like, that its pkg-config file may not: SDL2's Debug build installs `SDL2-staticd.lib`
/// while its `sdl2.pc` says `-lSDL2-static`.
const DEBUG_POSTFIXES: &[&str] = &["d", "_d", "-d"];

/// Each `-l` the pkg-config file names that no file in the install answers to, where one
/// of that name and a Debug postfix does, is linked by that one, and recorded in
/// [`Usage::renamed`] for `dz` to say (T-0408). `dz` chose the configuration, so the
/// mismatch is not the user's to find from a link error. A name the install holds nothing
/// like, `m` or `pthread`, is the system's and left alone.
fn debug_postfixed(install: &Path, usage: &mut Usage) {
    // Only the install's own folders: a system one may hold anything, `libmd.a` beside a
    // `-lm`. The pkg-config file writes them absolute, and the install may be named
    // relatively, so both are made canonical.
    let canonical = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    let root = canonical(install);
    let dirs: Vec<PathBuf> =
        usage.lib_dirs.iter().map(|d| canonical(d)).filter(|d| d.starts_with(&root)).collect();
    let holds = |name: &str| {
        dirs.iter().any(|d| {
            [format!("lib{name}.a"), format!("{name}.lib"), format!("{name}.a")]
                .iter()
                .any(|f| d.join(f).is_file())
        })
    };
    for lib in &mut usage.link_libs {
        if lib.starts_with(':') || holds(lib) {
            continue;
        }
        let found = DEBUG_POSTFIXES.iter().map(|p| format!("{lib}{p}")).find(|n| holds(n));
        if let Some(found) = found {
            usage.renamed.push((lib.clone(), found.clone()));
            *lib = found;
        }
    }
}

/// The file in a CMake install where `dz` writes the defines CMake gives the install's users,
/// one to a line, having asked it once the install was made (`dz`'s `native::write_usage`).
pub const USAGE_FILE: &str = "dz-usage-defines.txt";

/// The install of a library with no pkg-config file: its headers and every library in it,
/// and the defines CMake gives its users ([`USAGE_FILE`]).
fn installed_files(install: &Path, usage: &mut Usage) {
    if let Ok(text) = std::fs::read_to_string(install.join(USAGE_FILE)) {
        usage
            .defines
            .extend(text.lines().map(str::trim).filter(|d| !d.is_empty()).map(str::to_owned));
    }
    let include = install.join("include");
    if include.is_dir() {
        usage.include_dirs.push(include);
    }
    let lib = install.join("lib");
    let mut names: Vec<String> = std::fs::read_dir(&lib)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            if let Some(n) = name.strip_prefix("lib").and_then(|n| n.strip_suffix(".a")) {
                Some(n.to_owned())
            } else {
                name.strip_suffix(".lib").map(str::to_owned)
            }
        })
        .collect();
    names.sort();
    if !names.is_empty() {
        usage.lib_dirs.push(lib);
    }
    usage.link_libs.extend(names);
}

/// One pkg-config file into `usage`, then the packages it requires that were installed
/// beside it. One that was not is the machine's, and D-0090 says a vendored build does not
/// link whatever the machine happens to have, so it is passed over.
fn read_pc(path: &Path, dirs: &[PathBuf], seen: &mut HashSet<PathBuf>, usage: &mut Usage) {
    if !seen.insert(path.to_path_buf()) {
        return;
    }
    let Ok(text) = std::fs::read_to_string(path) else { return };
    let pc = parse_pc(&text, path.parent().unwrap_or(Path::new(".")));
    apply_cflags(&pc.cflags, usage);
    apply_libs(&pc.libs, usage);
    for name in pc.requires {
        if let Some(found) = dirs.iter().map(|d| d.join(format!("{name}.pc"))).find(|p| p.is_file())
        {
            read_pc(&found, dirs, seen, usage);
        }
    }
}

/// The fields of a pkg-config file that matter for a static build, variables expanded and
/// split into arguments.
#[derive(Debug, Default, PartialEq, Eq)]
struct Pc {
    cflags: Vec<String>,
    /// `Libs`, then `Libs.private`.
    libs: Vec<String>,
    /// `Requires` and `Requires.private`, without their version constraints.
    requires: Vec<String>,
}

fn parse_pc(text: &str, pc_dir: &Path) -> Pc {
    // Both prefix (the install directory) and pcfiledir can contain spaces.
    // Keep their paths together when splitting flags, including in -I"${prefix}".
    let mut vars = vec![("pcfiledir".to_owned(), "${pcfiledir}".to_owned())];
    let mut prefix = String::new();
    let (mut cflags, mut libs, mut private, mut requires) =
        (String::new(), String::new(), String::new(), String::new());
    for raw in text.lines() {
        let line = raw.split('#').next().unwrap_or("").trim();
        // `name=value` is a variable and `Name: value` a field; whichever of `=` and `:`
        // comes first says which, since a value may hold the other (`prefix=C:/sdk`).
        let eq = line.find('=');
        let colon = line.find(':');
        match (eq, colon) {
            (Some(e), c) if c.map_or(true, |c| e < c) => {
                let name = line[..e].trim();
                let mut value = expand(line[e + 1..].trim(), &vars);
                if name == "prefix" && !value.contains(['"', '\'']) && !value.contains("\\ ") {
                    prefix = value;
                    value = "${prefix}".to_owned();
                }
                vars.push((name.to_owned(), value));
            }
            (_, Some(c)) => {
                let value = expand(line[c + 1..].trim(), &vars);
                match line[..c].trim() {
                    "Cflags" | "Cflags.private" => push_words(&mut cflags, &value),
                    "Libs" => push_words(&mut libs, &value),
                    "Libs.private" => push_words(&mut private, &value),
                    "Requires" | "Requires.private" => {
                        requires.push(' ');
                        requires.push_str(&value);
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }
    push_words(&mut libs, &private);
    let args = |text: &str| {
        split_args(text)
            .into_iter()
            .map(|a| {
                a.replace("${prefix}", &prefix).replace("${pcfiledir}", &pc_dir.to_string_lossy())
            })
            .collect()
    };
    Pc { cflags: args(&cflags), libs: args(&libs), requires: package_names(&requires) }
}

fn push_words(into: &mut String, value: &str) {
    if !value.is_empty() {
        into.push(' ');
        into.push_str(value);
    }
}

/// `${name}` replaced by the variable's value, as far as the variables before it define.
fn expand(value: &str, vars: &[(String, String)]) -> String {
    let mut out = String::new();
    let mut rest = value;
    while let Some(start) = rest.find("${") {
        out.push_str(&rest[..start]);
        let after = &rest[start + 2..];
        let Some(end) = after.find('}') else {
            out.push_str(&rest[start..]);
            return out;
        };
        let name = &after[..end];
        if let Some((_, v)) = vars.iter().rev().find(|(n, _)| n == name) {
            out.push_str(v);
        }
        rest = &after[end + 1..];
    }
    out.push_str(rest);
    out
}

/// Arguments as a shell would split them: on whitespace, with quotes and backslashes
/// keeping a path that has a space in it together.
fn split_args(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quote: Option<char> = None;
    let mut started = false;
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (Some(_), c) => cur.push(c),
            (None, '"' | '\'') => {
                quote = Some(c);
                started = true;
            }
            (None, '\\') => {
                if let Some(next) = chars.next() {
                    cur.push(next);
                }
                started = true;
            }
            (None, c) if c.is_whitespace() => {
                if started || !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
                started = false;
            }
            (None, c) => cur.push(c),
        }
    }
    if started || !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// `foo >= 1.2, bar baz` → `foo`, `bar`, `baz`.
fn package_names(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut skip_version = false;
    for word in text.split(|c: char| c == ',' || c.is_whitespace()).filter(|w| !w.is_empty()) {
        if matches!(word, "=" | "<" | ">" | "<=" | ">=" | "!=") {
            skip_version = true;
            continue;
        }
        if std::mem::take(&mut skip_version) {
            continue;
        }
        out.push(word.to_owned());
    }
    out
}

fn apply_cflags(args: &[String], usage: &mut Usage) {
    let mut it = args.iter();
    while let Some(a) = it.next() {
        let dir = if a == "-I" || a == "-isystem" {
            it.next().cloned()
        } else {
            a.strip_prefix("-I").or_else(|| a.strip_prefix("-isystem")).map(str::to_owned)
        };
        if let Some(d) = dir {
            push_unique(&mut usage.include_dirs, PathBuf::from(d));
        } else if let Some(d) = a.strip_prefix("-D") {
            let d = if d.is_empty() { it.next().cloned().unwrap_or_default() } else { d.into() };
            push_unique(&mut usage.defines, d);
        }
        // Anything else is a compile option for the library's own build, such as
        // `-pthread`, which the link line carries where it matters.
    }
}

fn apply_libs(args: &[String], usage: &mut Usage) {
    let mut it = args.iter();
    while let Some(a) = it.next() {
        if a == "-L" {
            if let Some(d) = it.next() {
                push_unique(&mut usage.lib_dirs, PathBuf::from(d));
            }
        } else if let Some(d) = a.strip_prefix("-L") {
            push_unique(&mut usage.lib_dirs, PathBuf::from(d));
        } else if a == "-l" {
            if let Some(l) = it.next() {
                push_unique(&mut usage.link_libs, l.clone());
            }
        } else if let Some(l) = a.strip_prefix("-l") {
            push_unique(&mut usage.link_libs, l.to_owned());
        } else if a == "-framework" {
            if let Some(f) = it.next() {
                push_unique(&mut usage.frameworks, f.clone());
            }
        } else if let Some(f) = a.strip_prefix("-Wl,-framework,") {
            push_unique(&mut usage.frameworks, f.to_owned());
        } else {
            push_unique(&mut usage.link_flags, a.clone());
        }
    }
}

fn push_unique<T: PartialEq>(list: &mut Vec<T>, item: T) {
    if !list.contains(&item) {
        list.push(item);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pc_file_gives_the_static_link_line() {
        let pc = parse_pc(
            "prefix=/opt/sdl\n\
             libdir=${prefix}/lib\n\
             includedir=${prefix}/include # where the headers are\n\
             \n\
             Name: sdl3\n\
             Requires.private: zlib >= 1.2, png\n\
             Libs: -L${libdir}  -lSDL3\n\
             Libs.private: -pthread -lm -Wl,-framework,Cocoa\n\
             Cflags: -I${includedir} -DSDL_STATIC \"-I/opt/with space\"\n",
            Path::new("/opt/sdl/lib/pkgconfig"),
        );
        assert_eq!(pc.requires, ["zlib", "png"]);
        let mut usage = Usage::default();
        apply_cflags(&pc.cflags, &mut usage);
        apply_libs(&pc.libs, &mut usage);
        assert_eq!(
            usage,
            Usage {
                include_dirs: vec!["/opt/sdl/include".into(), "/opt/with space".into()],
                defines: vec!["SDL_STATIC".into()],
                lib_dirs: vec!["/opt/sdl/lib".into()],
                link_libs: vec!["SDL3".into(), "m".into()],
                frameworks: vec!["Cocoa".into()],
                link_flags: vec!["-pthread".into()],
                renamed: vec![],
            }
        );
    }

    #[test]
    fn a_variable_may_hold_a_colon_and_a_field_an_equals_sign() {
        let pc = parse_pc("prefix=C:/sdk\nCflags: -I${prefix}/include -DLEVEL=2\n", Path::new("."));
        assert_eq!(pc.cflags, ["-IC:/sdk/include", "-DLEVEL=2"]);
    }

    #[test]
    fn relocatable_pkg_config_paths_can_contain_spaces() {
        let pc = parse_pc(
            "prefix=${pcfiledir}/../..\nCflags: -I${prefix}/include\nLibs: -L${prefix}/lib -lbox2d",
            Path::new("my install/lib/pkgconfig"),
        );
        assert_eq!(pc.cflags, ["-Imy install/lib/pkgconfig/../../include"]);
        assert_eq!(pc.libs, ["-Lmy install/lib/pkgconfig/../../lib", "-lbox2d"]);
        let pc = parse_pc("prefix=C:/my install\nCflags: -I${prefix}/include", Path::new("."));
        assert_eq!(pc.cflags, ["-IC:/my install/include"]);
    }

    #[test]
    fn a_location_is_the_same_however_the_folder_is_named() {
        let base = std::env::temp_dir().join(format!("dz-cmake-location-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(base.join("src")).unwrap();
        let build = base.join("build").join("cmake").join("tally").join("Debug");
        // Before the build folder exists, and after: one location.
        let before = location(&build);
        std::fs::create_dir_all(&build).unwrap();
        assert_eq!(location(&build), before);
        let dotted = base.join("src").join("..").join("build/cmake/tally/Debug");
        assert_eq!(location(&dotted), before);
        assert_ne!(location(&base.join("elsewhere")), before);
        let _ = std::fs::remove_dir_all(&base);
    }

    /// `dz check .` in a project with no `build/` yet names the build folder relatively,
    /// and none of it exists: the location is still the canonical one, the current folder
    /// with the rest after it, which the build's own folder will have once it exists.
    #[test]
    fn a_relative_location_whose_folders_do_not_exist_is_made_canonical() {
        let rest = PathBuf::from(format!("dz-no-build-{}", std::process::id()))
            .join("cmake")
            .join("Debug");
        let expected = std::fs::canonicalize(".").unwrap().join(&rest);
        assert_eq!(location(&rest), expected.to_string_lossy());
    }

    #[test]
    fn an_install_with_no_pc_file_links_every_library_it_installed() {
        let dir = std::env::temp_dir().join(format!("dz-cmake-nopc-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("include")).unwrap();
        std::fs::create_dir_all(dir.join("lib")).unwrap();
        for f in ["libzeta.a", "libalpha.a", "beta.lib", "notes.txt"] {
            std::fs::write(dir.join("lib").join(f), "").unwrap();
        }
        let usage = read_install(&dir, "anything").unwrap();
        assert_eq!(usage.include_dirs, [dir.join("include")]);
        assert_eq!(usage.link_libs, ["alpha", "beta", "zeta"]);
        assert!(usage.defines.is_empty());
        // The defines CMake gives the install's users, as `dz` asked it after the install
        // (T-0010): Jolt's Debug install wants `JPH_DEBUG` of everything including it.
        std::fs::write(dir.join(USAGE_FILE), "JPH_OBJECT_LAYER_BITS=16\nJPH_DEBUG\n\n").unwrap();
        let usage = read_install(&dir, "anything").unwrap();
        assert_eq!(usage.defines, ["JPH_OBJECT_LAYER_BITS=16", "JPH_DEBUG"]);
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(read_install(&dir, "anything"), None);
    }

    /// T-0408: SDL2's Debug install holds `libSDL2-staticd.a` (`SDL2-staticd.lib` with
    /// MSVC) while its `sdl2.pc` says `-lSDL2-static`; the file that is there is linked, and
    /// the rename recorded. A library the install holds as named, and one it holds nothing
    /// like, are left as they are.
    #[test]
    fn a_debug_postfix_the_pc_file_leaves_out_is_found() {
        let dir = std::env::temp_dir().join(format!("dz-cmake-postfix-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("lib/pkgconfig")).unwrap();
        std::fs::write(
            dir.join("lib/pkgconfig/sdl2.pc"),
            "prefix=${pcfiledir}/../..\nlibdir=${prefix}/lib\n\
             Libs: -L${libdir} -lSDL2-static -lSDL2main\nLibs.private: -lm\n",
        )
        .unwrap();
        for f in ["libSDL2-staticd.a", "SDL2-staticd.lib", "libSDL2main.a", "libSDL2maind.a"] {
            std::fs::write(dir.join("lib").join(f), "").unwrap();
        }
        let usage = read_install(&dir, "sdl2").unwrap();
        assert_eq!(usage.link_libs, ["SDL2-staticd", "SDL2main", "m"]);
        assert_eq!(usage.renamed, [("SDL2-static".to_owned(), "SDL2-staticd".to_owned())]);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
