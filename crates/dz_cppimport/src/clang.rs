//! Importing through libclang, loaded at run time (spec §15.1).

use std::collections::{HashMap, HashSet};
use std::ffi::{CStr, CString};
use std::fmt::Write as _;
use std::os::raw::{c_char, c_int, c_uint, c_ulong};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::SystemTime;

use clang_sys::*;

use crate::*;

// ---------------------------------------------------------------------------
// the entry point, and its cache
// ---------------------------------------------------------------------------

/// A file an import read, as it was when it was read.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Stamp {
    pub(crate) path: PathBuf,
    pub(crate) len: u64,
    pub(crate) modified: Option<SystemTime>,
}

impl Stamp {
    pub(crate) fn of(path: &Path) -> Stamp {
        let meta = std::fs::metadata(path).ok();
        Stamp {
            path: path.to_path_buf(),
            len: meta.as_ref().map_or(0, |m| m.len()),
            modified: meta.and_then(|m| m.modified().ok()),
        }
    }
}

/// Whether every file is as it was stamped.
///
/// On Windows, asking a file for its size and time opens it, about 60 µs each, and an
/// import of SDL3 reads 259 files, most of them the toolchain's own: 15 ms of every analysis
/// the editor made (T-0023). Listing a folder gives every file's size and time in one call,
/// without opening any, and the files are in a handful of folders. A file the listing does
/// not settle (a link, a name spelt another way) is asked directly, as everywhere else.
pub(crate) fn unchanged(stamps: &[Stamp]) -> bool {
    if !cfg!(windows) {
        return stamps.iter().all(|s| *s == Stamp::of(&s.path));
    }
    let mut by_dir: HashMap<&Path, Vec<&Stamp>> = HashMap::new();
    for s in stamps {
        by_dir.entry(s.path.parent().unwrap_or(Path::new(""))).or_default().push(s);
    }
    for (dir, wanted) in by_dir {
        let mut listed: HashMap<std::ffi::OsString, (u64, Option<SystemTime>)> = HashMap::new();
        if let Ok(entries) = std::fs::read_dir(dir) {
            for e in entries.flatten() {
                let Ok(meta) = e.metadata() else { continue };
                if meta.is_file() {
                    listed.insert(e.file_name(), (meta.len(), meta.modified().ok()));
                }
            }
        }
        for s in wanted {
            let seen = s.path.file_name().and_then(|n| listed.get(n));
            let same = match seen {
                Some(&(len, modified)) => len == s.len && modified == s.modified,
                None => *s == Stamp::of(&s.path),
            };
            if !same {
                return false;
            }
        }
    }
    true
}

type Cache = Mutex<HashMap<String, (Arc<Header>, Vec<Stamp>)>>;

/// One process, one cache: the language server re-analyses on every keystroke, and a
/// header nobody touched must not be parsed again. An entry holds while every file the
/// header pulled in — its own includes, system headers too — is unchanged on disk.
fn cache() -> &'static Cache {
    static CACHE: OnceLock<Cache> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Every file an import in this process read, each header's own includes and the system
/// headers under them, sorted and without repeats: what a build that imported them must
/// be built again for when one changes (`dz build`'s stamp). Each with its size and time as
/// it was read, which it no longer has when it was edited since.
pub fn files_read() -> Vec<(PathBuf, u64, Option<SystemTime>)> {
    let Ok(map) = cache().lock() else { return Vec::new() };
    let mut out: Vec<_> = map
        .values()
        .flat_map(|(_, stamps)| stamps.iter().map(|s| (s.path.clone(), s.len, s.modified)))
        .collect();
    out.sort();
    out.dedup();
    out
}

/// Import one header.
pub fn import(req: &Request<'_>) -> Result<Arc<Header>, ImportError> {
    let args = arguments(req);
    // The instantiations belong in the key: they change what the header imports, and two
    // modules asking for different ones must not share an entry (spec §15.4).
    let wanted =
        req.instantiate.iter().map(|(c, n)| format!("{c}={n}")).collect::<Vec<_>>().join("\0");
    let key = format!(
        "{}\0{}\0{}\0{wanted}",
        req.headers.join("\u{1}"),
        req.from_dir.display(),
        args.join("\0")
    );
    if let Ok(map) = cache().lock() {
        if let Some((header, stamps)) = map.get(&key) {
            if unchanged(stamps) {
                return Ok(header.clone());
            }
        }
    }
    // Then what an earlier process kept, which spares loading libclang at all (T-0101).
    let disk = req.cache.map(|dir| {
        let full = crate::disk::full_key(&key);
        (crate::disk::path_of(dir, &full), full)
    });
    if let Some((path, full)) = &disk {
        if let Some((header, stamps)) = crate::disk::load(path, full) {
            return Ok(remember(key, Arc::new(header), stamps));
        }
    }
    let reader = Reader::of(req);
    let lib = ensure_loaded(reader).map_err(ImportError::Unavailable)?;
    let began = SystemTime::now();
    let (header, inputs) = match parse_with(&lib, req, &args) {
        // Microsoft's headers say this libclang is older than they accept: the one that comes
        // with them reads them, now and for the rest of the process (T-0774).
        Err(ImportError::Failed(errors)) if reader == Reader::Host && by_hand().is_none() => {
            match visual_studio_clang(&errors) {
                Some(dir) if lib.path().parent() != Some(&dir) => {
                    // Another thread may have set it first, to the same one.
                    let _ = VISUAL_STUDIO.set(dir);
                    let lib = ensure_loaded(reader).map_err(ImportError::Unavailable)?;
                    parse_with(&lib, req, &args)?
                }
                _ => return Err(ImportError::Failed(errors)),
            }
        }
        read => read?,
    };
    let mut stamps: Vec<Stamp> = inputs.iter().map(|p| Stamp::of(p)).collect();
    // One edited while it was read may not be what was read, so nothing keeps this answer: its
    // stamp is of no file there is, and the next to ask reads the header again (T-0851). A
    // time still to come is no edit.
    let now = SystemTime::now();
    let during = |s: &Stamp| s.modified.is_some_and(|m| m > began && m <= now);
    if stamps.iter().any(during) {
        stamps.iter_mut().filter(|s| during(s)).for_each(|s| s.len = u64::MAX);
    } else if let Some((path, full)) = &disk {
        crate::disk::store(path, full, &header, &inputs, began);
    }
    Ok(remember(key, Arc::new(header), stamps))
}

/// `parse` with the libclang `lib`, which is this thread's.
fn parse_with(
    lib: &clang_sys::SharedLibrary,
    req: &Request<'_>,
    args: &[String],
) -> Result<(Header, Vec<PathBuf>), ImportError> {
    // Not part of the cache's key: which libclang reads the host's headers is settled for the
    // process, and the key's arguments already say which of the two `Reader`s it is.
    let mut args = args.to_vec();
    if let Some(dir) = resource_dir(lib) {
        args.push("-resource-dir".to_owned());
        args.push(dir.display().to_string());
    }
    // SAFETY: libclang is loaded on this thread, and everything handed to it outlives the
    // calls; `parse` disposes of what it creates on every path out.
    unsafe { parse(req, &args) }
}

/// Keep `header`, read from the files of `stamps`, in this process's cache under `key`, and return the
/// one to use.
fn remember(key: String, header: Arc<Header>, stamps: Vec<Stamp>) -> Arc<Header> {
    if let Ok(mut map) = cache().lock() {
        // Another thread may have parsed the same header meanwhile. Its entry stands, so an
        // unchanged header is one `Arc` for the whole process: a module is shared by
        // `Arc::ptr_eq`, and the driver reuses a checked standard library only for the
        // very headers it was checked against.
        if let Some((existing, held)) = map.get(&key) {
            if *held == stamps {
                return existing.clone();
            }
        }
        map.insert(key, (header.clone(), stamps));
    }
    header
}

fn arguments(req: &Request<'_>) -> Vec<String> {
    // Parsed as C++ first: a C++ header needs it, its wrappers being C++ (D-0146), and a C
    // header's `extern "C"` guard is only visible this way. One C++ refuses is read again
    // as C, which is what includes it (`parse`, T-0405).
    let mut args = vec!["-x".to_owned(), "c++".to_owned(), format!("-std={}", req.cpp_standard)];
    // Another machine's headers (T-0020): its triple and C library, as its compiler reads
    // them, in place of the host's SDK or the bundled TCC's headers below.
    if !req.target.is_empty() {
        args.extend(req.target.iter().cloned());
        args.extend(req.include_dirs.iter().map(|d| format!("-I{}", d.display())));
        args.extend(req.defines.iter().map(|d| format!("-D{d}")));
        return args;
    }
    if let Some(sdk) = macos_sysroot() {
        // On macOS the C and C++ standard headers live inside the active SDK rather than
        // in `/usr/include`, and libclang does not run `xcrun` to find it the way the
        // `clang` driver does. Without this, importing any header that includes a system
        // one fails with "'assert.h' file not found" — which names the wrong problem
        // entirely (spec §15.1).
        args.push("-isysroot".to_owned());
        args.push(sdk);
    }
    if let Some(tcc) = tcc_headers() {
        // No Visual Studio to read the C library's headers from, so the bundled TCC's are
        // read, the headers it compiles the program against: its C library's and the Windows
        // API's, which are mingw-w64's, as a mingw target reads them (T-0347). Clang's own
        // `stddef.h` and the rest still come first, as they do for that target.
        args.push("--target=x86_64-w64-windows-gnu".to_owned());
        args.push("-nostdlibinc".to_owned());
        for dir in [tcc.to_path_buf(), tcc.join("winapi")] {
            args.push("-isystem".to_owned());
            args.push(dir.display().to_string());
        }
        // TCC's `stdlib.h` declares `_Exit` and then defines it `static`, which TCC lets
        // through and Clang refuses, so no import of it would read. The macro leaves out
        // that and the few other C99 additions mingw-w64 keeps in `libmingwex` (`strtold`,
        // `wcstof`), which the import then does not see; TCC still compiles with them.
        args.push("-D__NO_ISOCEXT".to_owned());
    }
    args.extend(req.include_dirs.iter().map(|d| format!("-I{}", d.display())));
    args.extend(req.defines.iter().map(|d| format!("-D{d}")));
    args
}

/// The `include/` of the TCC a release carries, on a Windows machine with no Visual Studio to
/// read the C library's headers from (T-0347, the user's call, 2026-12-07). `None` elsewhere,
/// where Visual Studio is, and with no bundled TCC. `std` is then checked against mingw-w64's
/// headers, not Microsoft's: there is no other set on that machine, and they are the ones
/// TCC compiles it with.
fn tcc_headers() -> Option<&'static Path> {
    if !cfg!(windows) {
        return None;
    }
    static DIR: OnceLock<Option<PathBuf>> = OnceLock::new();
    DIR.get_or_init(|| {
        if msvc_headers() {
            return None;
        }
        let exe = std::env::current_exe().ok()?;
        let dir = exe.parent()?;
        // Where `dz` finds the bundled TCC itself (`toolchain::bundled_tcc`).
        [Some(dir.join("lib")), dir.parent().map(|p| p.join("lib"))]
            .into_iter()
            .flatten()
            .map(|lib| lib.join("tcc").join("include"))
            .find(|inc| inc.join("stdlib.h").is_file())
    })
    .as_deref()
}

/// Whether a header of this machine's is read with Microsoft's C library headers, as `cl`
/// and a clang for MSVC compile it, rather than with MinGW's, as MinGW's GCC does (T-0755).
pub fn reads_microsoft_headers() -> bool {
    cfg!(windows) && msvc_headers()
}

/// Whether libclang can find Microsoft's C library headers: a developer prompt's `INCLUDE`,
/// or the Windows SDK's Universal CRT where its installer puts it. libclang needs that and
/// Visual Studio's own headers both, which come together: the SDK is part of the C++
/// workload.
fn msvc_headers() -> bool {
    if std::env::var_os("INCLUDE").is_some_and(|i| !i.is_empty()) {
        return true;
    }
    let root = std::env::var_os("ProgramFiles(x86)")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Program Files (x86)"));
    let Ok(versions) = std::fs::read_dir(root.join("Windows Kits").join("10").join("Include"))
    else {
        return false;
    };
    versions.flatten().any(|v| v.path().join("ucrt").join("stdlib.h").is_file())
}

/// The active macOS SDK, asked for once. `None` everywhere else, and on a macOS without
/// the command line tools — where there is nothing to point at anyway.
fn macos_sysroot() -> Option<String> {
    if !cfg!(target_os = "macos") {
        return None;
    }
    static SDK: OnceLock<Option<String>> = OnceLock::new();
    SDK.get_or_init(|| {
        // `SDKROOT` is what Xcode itself sets, so honour it before shelling out.
        if let Some(root) = std::env::var_os("SDKROOT") {
            let root = root.to_string_lossy().into_owned();
            if !root.is_empty() && Path::new(&root).is_dir() {
                return Some(root);
            }
        }
        let out = std::process::Command::new("xcrun").args(["--show-sdk-path"]).output().ok()?;
        if !out.status.success() {
            return None;
        }
        let path = String::from_utf8_lossy(&out.stdout).trim().to_owned();
        (!path.is_empty() && Path::new(&path).is_dir()).then_some(path)
    })
    .clone()
}

// ---------------------------------------------------------------------------
// loading libclang
// ---------------------------------------------------------------------------

/// What a libclang is loaded to read: the machine `dz` runs on's headers, or another
/// machine's (`Request::target`, a web build's among them).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Reader {
    Host,
    Cross,
}

impl Reader {
    fn of(req: &Request<'_>) -> Reader {
        if req.target.is_empty() {
            Reader::Host
        } else {
            Reader::Cross
        }
    }

    /// Where its libclang is looked for, nearest first, when `LIBCLANG_PATH` is not set by
    /// hand (which wins for both): **the one shipped with `dz`**, so a release that carries
    /// its own copy needs nothing installed on the machine; on macOS, the toolchain `xcrun`
    /// picks; then an LLVM install, which anyone who can build a Dazzle program with clang
    /// already has.
    ///
    /// On macOS the host's headers are read by the toolchain `xcrun` picks before the
    /// bundled one: they are its SDK's, passed as `-isysroot`, which Apple writes for the
    /// clang it ships with them, and that clang is the one that compiles the program, so
    /// parser, headers and compiler stay one (`xcode_toolchain`). Another machine's are not
    /// the SDK's, and a web build's are Emscripten's libc++, which Apple's clang, older than
    /// [`crate::WEB_LIBCLANG`], cannot read (T-0661): those are read by the bundled LLVM's.
    fn search(self) -> Option<PathBuf> {
        self.order(cfg!(target_os = "macos")).into_iter().find_map(|source| match source {
            Source::Bundled => bundled(),
            Source::Xcode => xcode_toolchain(),
            Source::BesideClang => beside_clang(),
        })
    }

    /// The places `search` looks, in order, on macOS or elsewhere.
    fn order(self, macos: bool) -> [Source; 3] {
        if macos && self == Reader::Host {
            [Source::Xcode, Source::Bundled, Source::BesideClang]
        } else {
            [Source::Bundled, Source::Xcode, Source::BesideClang]
        }
    }
}

/// Where a libclang is found: shipped with `dz` (`bundled`), the toolchain `xcrun` picks on
/// macOS (`xcode_toolchain`), or beside a `clang` on PATH (`beside_clang`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Source {
    Bundled,
    Xcode,
    BesideClang,
}

type Loaded = Result<Arc<clang_sys::SharedLibrary>, String>;

/// Loads the libclang that reads for `reader`, once, and makes it this thread's. A library
/// is loaded once and shared: clang-sys keeps it per thread, and the language server
/// analyses on more than one. Where both readers find the same one, as everywhere but on a
/// Mac with a release's libclang, it is loaded once for both.
fn ensure_loaded(reader: Reader) -> Loaded {
    static CHOSEN: [OnceLock<Loaded>; 2] = [OnceLock::new(), OnceLock::new()];
    let slot = &CHOSEN[reader as usize];
    let lib = match VISUAL_STUDIO.get().filter(|_| reader == Reader::Host) {
        Some(dir) => load_from(Some(dir.clone()))?,
        None => slot
            .get_or_init(|| load_from(by_hand().is_none().then(|| reader.search()).flatten()))
            .clone()?,
    };
    let current = clang_sys::get_library();
    if !current.is_some_and(|c| Arc::ptr_eq(&c, &lib)) {
        clang_sys::set_library(Some(lib.clone()));
    }
    Ok(lib)
}

/// Where Visual Studio's own libclang is, once its headers have refused the one found first
/// (T-0774). It reads the host's headers from then on.
static VISUAL_STUDIO: OnceLock<PathBuf> = OnceLock::new();

/// The folder of the libclang that comes with the Visual Studio whose headers refused this one:
/// `yvals_core.h`, which every C++ header of Microsoft's includes, stops an older clang with
/// `STL1000`. The error starts with that header's path, `VC/Tools/MSVC/<version>/include/`, and
/// the "C++ Clang tools" component is in `VC/Tools/Llvm`. `None` where it is not installed.
fn visual_studio_clang(errors: &[String]) -> Option<PathBuf> {
    let refusal = errors.iter().find(|e| e.contains("STL1000"))?;
    let header = Path::new(&refusal[..refusal.find("yvals_core.h")?]);
    let tools = header.ancestors().find(|d| d.ends_with("VC/Tools"))?;
    let host = if cfg!(target_arch = "aarch64") { "ARM64" } else { "x64" };
    Some(tools.join("Llvm").join(host).join("bin")).filter(|d| d.join(lib_name()).is_file())
}

/// `LIBCLANG_PATH` as the process started, before `load_from` set it: the user's own.
pub(crate) fn by_hand() -> Option<&'static std::ffi::OsString> {
    static BY_HAND: OnceLock<Option<std::ffi::OsString>> = OnceLock::new();
    BY_HAND.get_or_init(|| std::env::var_os("LIBCLANG_PATH").filter(|p| !p.is_empty())).as_ref()
}

/// The libclang in `dir`, or the one clang-sys finds when `None` (`LIBCLANG_PATH`, then its
/// own search), loaded once per directory for the process.
fn load_from(dir: Option<PathBuf>) -> Loaded {
    static LOADED: Mutex<Vec<(Option<PathBuf>, Loaded)>> = Mutex::new(Vec::new());
    let mut loaded = LOADED.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((_, lib)) = loaded.iter().find(|(d, _)| *d == dir) {
        return lib.clone();
    }
    // clang-sys finds the library by `LIBCLANG_PATH` alone, so it is set for the call, as it
    // always was; `by_hand` has kept the user's own apart from it. With no directory found,
    // clang-sys searches by itself, not in the one the other `Reader` set.
    match &dir {
        Some(dir) => std::env::set_var("LIBCLANG_PATH", dir),
        None if by_hand().is_none() => std::env::remove_var("LIBCLANG_PATH"),
        None => {}
    }
    let lib = clang_sys::load_manually().map(Arc::new);
    loaded.push((dir, lib.clone()));
    lib
}

/// The platform's file name for libclang.
fn lib_name() -> &'static str {
    if cfg!(windows) {
        "libclang.dll"
    } else if cfg!(target_os = "macos") {
        "libclang.dylib"
    } else {
        "libclang.so"
    }
}

/// A libclang shipped **with `dz` itself**, beside the executable or in a `lib/` next to
/// it — the layout a release archive unpacks to:
///
/// ```text
/// dz/
///   bin/dz            (or dz.exe)
///   lib/libclang.so   (or .dll / .dylib)
/// ```
///
/// This is what lets a distributed compiler read C headers on a machine with no LLVM
/// installed: the only thing `dz` then asks of the system is a C++ compiler to hand its
/// generated code to, which is a tool the user chooses anyway (spec §15.1, §16.5).
///
/// Nothing is bundled by the `cargo build` used during development, so this finds nothing
/// and the search falls through to an installed LLVM.
fn bundled() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let dir = exe.parent()?;
    let candidates = [dir.to_path_buf(), dir.join("lib"), dir.parent().map(|p| p.join("lib"))?];
    candidates.into_iter().find(|d| d.join(lib_name()).is_file())
}

/// The loaded libclang's **resource directory**, the one holding clang's own `stddef.h`,
/// `stdarg.h` and the rest, which glibc's headers include and do not ship.
///
/// libclang is meant to find it by itself, next to the library file, but that can fail: a
/// libclang that cannot work out its own location (as on Arch's LLVM 23, which reports an
/// empty install directory) looks in a relative `lib/clang/23` instead, and then every
/// import that touches `stdlib.h` fails with "'stddef.h' file not found", the standard
/// library's included. So the directory is found here, by LLVM's own layout rule, and
/// passed as `-resource-dir`. `None` leaves libclang to its own guess, as before.
fn resource_dir(lib: &clang_sys::SharedLibrary) -> Option<PathBuf> {
    static DIRS: Mutex<Vec<(PathBuf, Option<PathBuf>)>> = Mutex::new(Vec::new());
    let mut dirs = DIRS.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((_, dir)) = dirs.iter().find(|(l, _)| l == lib.path()) {
        return dir.clone();
    }
    let dir = loaded_version().and_then(|version| find_resource_dir(lib.path(), &version));
    dirs.push((lib.path().to_path_buf(), dir.clone()));
    dir
}

/// What this thread's libclang says it is, "clang version 23.1.5" and the like.
fn loaded_version() -> Option<String> {
    // SAFETY: called after `ensure_loaded`, and the string is disposed of once copied.
    unsafe {
        let s = clang_getClangVersion();
        let text = clang_getCString(s);
        let version =
            (!text.is_null()).then(|| CStr::from_ptr(text).to_string_lossy().into_owned());
        clang_disposeString(s);
        version
    }
}

/// Where a libclang at `lib`, reporting `version`, keeps its resource directory:
/// `clang/<major>` beside the library (Linux, and Xcode's tools on macOS), or under the
/// sibling `lib/` when the library sits in `bin/` (LLVM's Windows installer). A symlinked
/// library is also tried where it really lives, since a versioned LLVM is often linked into
/// `/usr/lib` from its own prefix. Only a directory that actually holds `stddef.h` counts,
/// and only one of the same major version: another version's headers would not match the
/// parser reading them.
pub(crate) fn find_resource_dir(lib: &Path, version: &str) -> Option<PathBuf> {
    let major = clang_major(version)?;
    let mut libs = vec![lib.to_path_buf()];
    if let Ok(real) = std::fs::canonicalize(lib) {
        if real != lib {
            libs.push(real);
        }
    }
    let has_headers = |d: &Path| d.join("include").join("stddef.h").is_file();
    for lib in &libs {
        let Some(dir) = lib.parent() else { continue };
        let bases = [Some(dir.join("clang")), dir.parent().map(|p| p.join("lib").join("clang"))];
        for base in bases.into_iter().flatten() {
            let exact = base.join(&major);
            if has_headers(&exact) {
                return Some(exact);
            }
            // Apple's clang has named it by the full version, `clang/15.0.0`.
            let Ok(entries) = std::fs::read_dir(&base) else { continue };
            let mut named: Vec<PathBuf> = entries
                .filter_map(|e| e.ok())
                .filter(|e| e.file_name().to_string_lossy().starts_with(&format!("{major}.")))
                .map(|e| e.path())
                .filter(|d| has_headers(d))
                .collect();
            named.sort();
            if let Some(d) = named.pop() {
                return Some(d);
            }
        }
    }
    None
}

/// The major version of the libclang that reads another machine's headers when `cross` (a
/// web build's), or the host's, loading it if need be; `None` when none loads.
pub fn libclang_major(cross: bool) -> Option<u32> {
    ensure_loaded(if cross { Reader::Cross } else { Reader::Host }).ok()?;
    clang_major(&loaded_version()?)?.parse().ok()
}

/// The major version in what `clang_getClangVersion` reports, whichever vendor built it:
/// "clang version 23.1.3", "Ubuntu clang version 18.1.3 (1ubuntu1)", "Apple clang version
/// 17.0.0 (clang-1700.0.13.3)".
pub(crate) fn clang_major(version: &str) -> Option<String> {
    let rest = &version[version.find("version ")? + "version ".len()..];
    let major: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
    (!major.is_empty()).then_some(major)
}

/// On macOS, the libclang of the toolchain `xcrun` picks: the one beside its `clang`, which is
/// also what `clang++` runs and where the SDK passed as `-isysroot` comes from.
///
/// A Mac often has more than one libclang (the command line tools, one or more Xcodes), and
/// left to itself clang-sys takes whichever it ranks first, which need not be the one whose
/// SDK `-isysroot` names. Taking the toolchain `xcrun` picks keeps the parser, the headers
/// and the compiler that builds the result one and the same.
fn xcode_toolchain() -> Option<PathBuf> {
    if !cfg!(target_os = "macos") {
        return None;
    }
    let out = std::process::Command::new("xcrun").args(["--find", "clang"]).output().ok()?;
    if !out.status.success() {
        return None;
    }
    let clang = PathBuf::from(String::from_utf8_lossy(&out.stdout).trim());
    // `<toolchain>/usr/bin/clang` beside `<toolchain>/usr/lib/libclang.dylib`.
    let lib = clang.parent()?.parent()?.join("lib");
    lib.join(lib_name()).is_file().then_some(lib)
}

fn beside_clang() -> Option<PathBuf> {
    let lib = lib_name();
    let exe = if cfg!(windows) { "clang.exe" } else { "clang" };
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path).find(|d| d.join(exe).is_file() && d.join(lib).is_file())
}

// ---------------------------------------------------------------------------
// parsing
// ---------------------------------------------------------------------------

unsafe fn parse(req: &Request<'_>, args: &[String]) -> Result<(Header, Vec<PathBuf>), ImportError> {
    let index = clang_createIndex(0, 0);
    // The header is reached through an `#include` in a file that does not exist, placed
    // where the generated C++ will be, so the search is the C++ compiler's search.
    let mut c_main = cstring(&req.from_dir.join("__dz_import__.cpp").to_string_lossy());
    // Angle brackets, for the reason `dz_cpp` emits them: the generated C++ lives in
    // `from_dir`, and a quoted include is searched from there first — so a module named
    // after the library it imports (`raylib`) would have the importer read the *generated*
    // `raylib.h` instead of the real one, and only once a previous build had left it there.
    // The two sides must name the same file or the compiler would check one header and
    // compile against another (spec §15.1).
    let contents = cstring(&includes(req.headers.iter().map(|h| format!("<{h}>"))));
    let mut c_args: Vec<CString> = args.iter().map(|a| cstring(a)).collect();
    let flags =
        CXTranslationUnit_DetailedPreprocessingRecord | CXTranslationUnit_SkipFunctionBodies;
    let mut tu = match parse_unit(index, &c_main, &contents, &c_args, flags) {
        Ok(tu) => tu,
        Err(code) => {
            clang_disposeIndex(index);
            return Err(ImportError::Failed(vec![format!(
                "libclang could not parse `{}` (error {code})",
                req.headers.join("`, `")
            )]));
        }
    };

    let mut errors = diagnostics(tu);
    // A header C++ refuses may be C that C accepts, which is all that includes it now that
    // the output is C (T-0405): SDL2's `SDL_endian.h` defines the builtin `_m_prefetch` on
    // an MSVC target, an error to C++ alone, and C lets `int *p = malloc(n);` through. So
    // C reads it, and what C reads is imported. The C++ errors stand when C fails too. A
    // header both read stays C++'s reading, as before: C's is the same header with
    // `__cplusplus` unset, which the walk below already accounts for.
    let mut as_c = false;
    if !errors.is_empty() {
        let main = cstring(&req.from_dir.join("__dz_import__.c").to_string_lossy());
        let args = c_arguments(args);
        if let Ok(c_tu) = parse_unit(index, &main, &contents, &args, flags) {
            if diagnostics(c_tu).is_empty() {
                clang_disposeTranslationUnit(tu);
                (tu, c_main, c_args, as_c) = (c_tu, main, args, true);
                errors.clear();
            } else {
                clang_disposeTranslationUnit(c_tu);
            }
        }
    }
    let result = if errors.is_empty() {
        NESTED_IS_CPP.set(false);
        let mut w = Walker { asked_system: asked_system_files(tu), ..Walker::default() };
        w.walk(tu);
        let c_reads = w.cpp && !as_c && parses_as_c(index, &contents, req, args);
        if w.cpp && w.c_nested && !c_reads {
            NESTED_IS_CPP.set(true);
            w = Walker { asked_system: asked_system_files(tu), ..Walker::default() };
            w.walk(tu);
        }
        let (inputs, direct) = inclusions(tu);
        // Each requested header by where it was found: the files the unsaved main file
        // includes itself, matched by the name the include wrote.
        let paths: Vec<PathBuf> = req
            .headers
            .iter()
            .map(|h| {
                let written = h.replace('\\', "/");
                direct
                    .iter()
                    .find(|p| p.to_string_lossy().replace('\\', "/").ends_with(&written))
                    .cloned()
                    .unwrap_or_else(|| PathBuf::from(h))
            })
            .collect();
        w.direct = paths.iter().map(|p| absolute(p)).collect();
        type_macros(&mut w, index, &c_main, &c_args, as_c);
        instantiate(&mut w, index, &c_main, &c_args, req.instantiate);
        base_offsets(&mut w, index, &c_main, &c_args);
        w.finish();
        let path = paths.first().cloned().unwrap_or_default();
        // An anonymous struct a field holds has a name Dazzle made, not a typedef's.
        let mut typedef_named: Vec<String> = w
            .anon_names
            .iter()
            .filter(|(k, _)| !w.anon_fields.contains_key(*k))
            .map(|(_, n)| n.clone())
            .collect();
        typedef_named.sort();
        typedef_named.dedup();
        // Read as C++, a C header can show C++ of its own — libstdc++'s configuration puts
        // `std::` functions beside `<stdlib.h>`'s — so one that looks C++ is asked of C
        // itself: if C reads it, C includes it (T-0352).
        if w.cpp && !as_c && parses_as_c(index, &contents, req, args) {
            w.cpp = false;
            // What it shows C++ alone is not C's: Box2D's `b2Vec2` has `operator+` and
            // the rest under `#ifdef __cplusplus`, and C, which includes the header, has
            // no operator to call.
            for d in &mut w.decls {
                if let DeclKind::Struct { methods, .. } = &mut d.kind {
                    methods.retain(|m| m.op.is_none());
                }
            }
        }
        if w.cpp {
            unpackable(&mut w);
        }
        let header = Header {
            requested: req.headers.to_vec(),
            paths,
            path,
            files: w.files,
            decls: w.decls,
            skipped: w.skipped,
            typedef_named,
            cpp: w.cpp,
            layouts: w.layouts,
            forwarders: w.forwarders,
            defines: mentioned(req.defines, &inputs),
        };
        Ok((header, inputs))
    } else {
        Err(ImportError::Failed(errors))
    };
    clang_disposeTranslationUnit(tu);
    clang_disposeIndex(index);
    result
}

/// A C++ class packed other than to one byte, or packed with bit-fields, is a handle: the C
/// struct the C output holds it as is packed by `#pragma pack(1)` (T-0383), and no other
/// packing is said alike by every C compiler. Why is listed with what was left out.
fn unpackable(w: &mut Walker) {
    for d in &mut w.decls {
        let DeclKind::Struct { fields, opaque, methods, consts, bases, .. } = &mut d.kind else {
            continue;
        };
        let Some(l) = w.layouts.get(&d.cpp) else { continue };
        if *opaque || !l.packed || (l.align == 1 && !fields.iter().any(|f| f.bitfield)) {
            continue;
        }
        let reason = if l.align == 1 {
            "a packed class with bit-fields, which C compilers place differently".to_owned()
        } else {
            format!("a class packed to {} bytes: the C struct says only a packing to one", l.align)
        };
        w.skipped.push(Skipped {
            name: d.name.clone(),
            scope: d.scope.clone(),
            loc: d.loc,
            reason,
            help: Some(
                "it is a handle, used behind a pointer; reach its members through functions \
                 of your own in a C++ file the recipe's `sources` build (spec §15.6)"
                    .to_owned(),
            ),
        });
        w.layouts.remove(&d.cpp);
        fields.clear();
        methods.clear();
        consts.clear();
        bases.clear();
        *opaque = true;
    }
}

/// The unsaved file `main`, holding `contents`, parsed with `args`; libclang's error code
/// when it could not be.
unsafe fn parse_unit(
    index: CXIndex,
    main: &CString,
    contents: &CString,
    args: &[CString],
    flags: c_int,
) -> Result<CXTranslationUnit, CXErrorCode> {
    let mut unsaved = CXUnsavedFile {
        Filename: main.as_ptr(),
        Contents: contents.as_ptr(),
        Length: contents.as_bytes().len() as c_ulong,
    };
    let argv: Vec<*const c_char> = args.iter().map(|a| a.as_ptr()).collect();
    let mut tu: CXTranslationUnit = std::ptr::null_mut();
    let code = clang_parseTranslationUnit2(
        index,
        main.as_ptr(),
        argv.as_ptr(),
        argv.len() as c_int,
        &mut unsaved,
        1,
        flags,
        &mut tu,
    );
    if code != CXError_Success || tu.is_null() {
        return Err(code);
    }
    Ok(tu)
}

/// `args`, which read C++, made to read C11 with the same search and defines.
fn c_arguments(args: &[String]) -> Vec<CString> {
    args.iter()
        .map(|a| match a.as_str() {
            "c++" => cstring("c"),
            a if a.starts_with("-std=") => cstring("-std=c11"),
            a => cstring(a),
        })
        .collect()
}

/// Whether the headers `contents` includes compile as C: the same search and defines, the
/// language C11.
unsafe fn parses_as_c(
    index: CXIndex,
    contents: &CString,
    req: &Request<'_>,
    args: &[String],
) -> bool {
    let main = cstring(&req.from_dir.join("__dz_import__.c").to_string_lossy());
    let Ok(tu) = parse_unit(
        index,
        &main,
        contents,
        &c_arguments(args),
        CXTranslationUnit_SkipFunctionBodies,
    ) else {
        return false;
    };
    let clean = diagnostics(tu).is_empty();
    clang_disposeTranslationUnit(tu);
    clean
}

/// What a macro that is not a plain number expands to, if clang can say.
///
/// Each candidate is written out as `auto __dz_macro_X = (X);` beside the header and the
/// lot parsed once more. A macro whose expansion is a constant keeps its value — so
/// `(1 << 3)` is an untyped integer like any other (§18.38) — and one that is merely
/// well-typed, raylib's `RAYWHITE`, keeps its type and is emitted by name. Whatever does
/// not compile leaves no variable behind and is recorded as skipped (spec §15.2).
///
/// Every candidate goes into the one parse, however many there are: a loader such as glad
/// is a thousand `#define glClear glad_glClear`, and a cap on them once dropped every GL
/// function past the 512th without a word.
unsafe fn type_macros(w: &mut Walker, index: CXIndex, main: &CString, args: &[CString], c: bool) {
    let asked = std::mem::take(&mut w.macro_candidates);
    let open = unpaired(&asked);
    let mut candidates: Vec<(String, Loc)> = Vec::with_capacity(asked.len());
    for (name, loc, _) in asked {
        if open.contains(&name) {
            w.skip(name, loc, "a macro whose brackets do not pair");
        } else {
            candidates.push((name, loc));
        }
    }
    if candidates.is_empty() {
        return;
    }
    let Some(mut source) = w.header_includes() else { return };
    // A header read as C (T-0405) is asked in C, where `auto` deduces nothing and GNU's
    // `__auto_type`, which clang has, does.
    let auto = if c { "__auto_type" } else { "auto" };
    for (name, _) in &candidates {
        source.push_str(&format!("{auto} __dz_macro_{name} = ({name});\n"));
    }

    let contents = cstring(&source);
    let mut unsaved = CXUnsavedFile {
        Filename: main.as_ptr(),
        Contents: contents.as_ptr(),
        Length: contents.as_bytes().len() as c_ulong,
    };
    let argv: Vec<*const c_char> = args.iter().map(|a| a.as_ptr()).collect();
    let mut tu: CXTranslationUnit = std::ptr::null_mut();
    let code = clang_parseTranslationUnit2(
        index,
        main.as_ptr(),
        argv.as_ptr(),
        argv.len() as c_int,
        &mut unsaved,
        1,
        CXTranslationUnit_SkipFunctionBodies,
        &mut tu,
    );
    if code != CXError_Success || tu.is_null() {
        for (name, loc) in candidates {
            w.skip(name, loc, "a macro whose value is not a number");
        }
        return;
    }

    let mut typed: HashMap<String, ConstValue> = HashMap::new();
    for c in children(clang_getTranslationUnitCursor(tu)) {
        if clang_getCursorKind(c) != CXCursor_VarDecl {
            continue;
        }
        let spelling = string(clang_getCursorSpelling(c));
        let Some(name) = spelling.strip_prefix("__dz_macro_") else { continue };
        // The variable is declared `auto`, whose declared type is the placeholder; the
        // canonical type is what it was deduced to.
        let ty = clang_getCanonicalType(clang_getCursorType(c));
        let mapped = w.map_type(ty);
        let value = match evaluate(c) {
            Some(v) => v,
            None => match mapped {
                CType::Unsupported(_) => continue,
                other => ConstValue::Typed(other),
            },
        };
        typed.insert(name.to_owned(), value);
    }
    clang_disposeTranslationUnit(tu);

    for (name, loc) in candidates {
        match typed.remove(&name) {
            Some(value) if w.claim(&name) => {
                let kind = DeclKind::Const { value, from_macro: true, ty: None };
                w.push(name, loc, kind);
            }
            Some(_) => {}
            None => w.skip(name, loc, "a macro whose value Dazzle cannot name"),
        }
    }
}

/// The macros whose brackets do not pair, in their own text or in that of a macro they name:
/// glibc writes `#define __BEGIN_DECLS extern "C" {`. Asked about beside the others, one would
/// take every macro after it in with it, `LC_ALL` of `<locale.h>` among them (T-0935).
fn unpaired(asked: &[(String, Loc, Vec<String>)]) -> HashSet<String> {
    let mut open: HashSet<String> = HashSet::new();
    for (name, _, body) in asked {
        let mut held = Vec::new();
        let pairs = body.iter().all(|t| match t.as_str() {
            "(" | "[" | "{" => {
                held.push(t.as_str());
                true
            }
            ")" => held.pop() == Some("("),
            "]" => held.pop() == Some("["),
            "}" => held.pop() == Some("{"),
            _ => true,
        });
        if !pairs || !held.is_empty() {
            open.insert(name.clone());
        }
    }
    // One that names such a macro is as unpaired, however many names away it is.
    let mut found = !open.is_empty();
    while found {
        let more: Vec<String> = asked
            .iter()
            .filter(|(name, _, body)| !open.contains(name) && body.iter().any(|t| open.contains(t)))
            .map(|(name, _, _)| name.clone())
            .collect();
        found = !more.is_empty();
        open.extend(more);
    }
    open
}

/// The template instantiations `[cpp.instantiate]` asked for (spec §15.4).
///
/// Templates are not mapped onto Dazzle generics. Each wanted instantiation is written out
/// beside the header as `using __dz_inst_<Name> = <C++ type>;`, parsed, and the concrete
/// class it names imported as an ordinary type under the Dazzle name — which is why one
/// instantiation is one type, with the members it actually has for those arguments.
unsafe fn instantiate(
    w: &mut Walker,
    index: CXIndex,
    main: &CString,
    args: &[CString],
    wanted: &[(String, String)],
) {
    if wanted.is_empty() {
        return;
    }
    let Some(mut source) = w.header_includes() else { return };
    // `pr::biggest<int>` names a function template's instance when what is before its
    // arguments is one the walk saw. Its address is taken, which has clang instantiate it,
    // and the function it refers to has the parameters and result for those arguments.
    let is_fn = |cpp: &str| {
        let base = cpp.split('<').next().unwrap_or(cpp).trim();
        w.fn_templates.contains(&format!("::{}", base.trim_start_matches("::")))
    };
    let functions: HashSet<&str> =
        wanted.iter().filter(|(cpp, _)| is_fn(cpp)).map(|(_, n)| n.as_str()).collect();
    // `pr::Bag::get<int>`, a member function template's instance (T-0365): its address is
    // taken too, a pointer to member, or to a function when the template is `static`.
    let is_member = |cpp: &str| {
        split_member(cpp).is_some_and(|(_, template, _)| w.member_templates.contains_key(&template))
    };
    let members: Vec<usize> = (0..wanted.len()).filter(|&k| is_member(&wanted[k].0)).collect();
    for (k, (cpp, name)) in wanted.iter().enumerate() {
        if members.contains(&k) {
            source.push_str(&format!("static auto const __dz_mfn_{k} = &{cpp};\n"));
            continue;
        }
        if functions.contains(name.as_str()) {
            source.push_str(&format!("static auto* const __dz_fn_{name} = &{cpp};\n"));
            continue;
        }
        source.push_str(&format!("using __dz_inst_{name} = {cpp};\n"));
        // An **explicit** instantiation definition, which is what puts the members in the
        // AST: libclang exposes no children for an implicit specialization, so merely
        // naming the type — or asking for its size — yields a class with nothing in it.
        source.push_str(&format!("template class {cpp};\n"));
    }

    let contents = cstring(&source);
    let mut unsaved = CXUnsavedFile {
        Filename: main.as_ptr(),
        Contents: contents.as_ptr(),
        Length: contents.as_bytes().len() as c_ulong,
    };
    let argv: Vec<*const c_char> = args.iter().map(|a| a.as_ptr()).collect();
    let mut tu: CXTranslationUnit = std::ptr::null_mut();
    let code = clang_parseTranslationUnit2(
        index,
        main.as_ptr(),
        argv.as_ptr(),
        argv.len() as c_int,
        &mut unsaved,
        1,
        CXTranslationUnit_None,
        &mut tu,
    );
    // The instantiation is named in `dazzle.toml`, not written in the header, so a
    // declaration made from it points at the header's first byte rather than nowhere.
    let anchor = Loc { file: 0, start: 0, end: 0 };
    if code != CXError_Success || tu.is_null() {
        for (cpp, name) in wanted {
            w.skip(name.clone(), anchor, format!("`{cpp}` could not be instantiated"));
        }
        return;
    }

    let mut found: HashSet<String> = HashSet::new();
    let mut found_members: HashSet<usize> = HashSet::new();
    for c in children(clang_getTranslationUnitCursor(tu)) {
        if clang_getCursorKind(c) == CXCursor_VarDecl {
            let var = string(clang_getCursorSpelling(c));
            if let Some(k) = var.strip_prefix("__dz_mfn_").and_then(|k| k.parse::<usize>().ok()) {
                let Some(f) = referenced_function(c, CXCursor_CXXMethod) else { continue };
                let (cpp, name) = &wanted[k];
                found_members.insert(k);
                w.member_instance(f, cpp, name, anchor);
                continue;
            }
            let Some(name) = var.strip_prefix("__dz_fn_") else { continue };
            let Some(f) = referenced_function(c, CXCursor_FunctionDecl) else { continue };
            found.insert(name.to_owned());
            if !w.seen.insert(name.to_owned()) {
                continue;
            }
            let cpp = wanted.iter().find(|(_, n)| n == name).map_or("", |(c, _)| c.as_str());
            w.anchor = Some(anchor);
            let kind = w.function_kind(f, name, anchor);
            w.anchor = None;
            if let Some(kind) = kind {
                w.cpp = true;
                let cpp = format!("::{}", cpp.trim().trim_start_matches("::"));
                w.pending_docs = doc_comment(clang_getSpecializedCursorTemplate(f));
                w.push_cpp(name.to_owned(), cpp, Vec::new(), anchor, kind);
            }
            continue;
        }
        if !matches!(clang_getCursorKind(c), CXCursor_TypeAliasDecl | CXCursor_TypedefDecl) {
            continue;
        }
        let alias = string(clang_getCursorSpelling(c));
        let Some(name) = alias.strip_prefix("__dz_inst_") else { continue };
        let under = clang_getCanonicalType(clang_getTypedefDeclUnderlyingType(c));
        let decl = clang_getTypeDeclaration(under);
        if !matches!(
            clang_getCursorKind(decl),
            CXCursor_StructDecl | CXCursor_ClassDecl | CXCursor_UnionDecl | CXCursor_ClassTemplate
        ) {
            continue;
        }
        found.insert(name.to_owned());
        if !w.seen.insert(name.to_owned()) {
            continue;
        }
        // libclang exposes no children for an *implicit* specialization — `Pair<int>` is a
        // class with nothing in it — so the members are read from the template it came
        // from, with its parameters bound to this instantiation's arguments. A member whose
        // type does not follow from that binding (`typename T::value_type`) maps to nothing
        // and is skipped, which is the same honest degradation as anywhere else (§15.4).
        let pattern = clang_getSpecializedCursorTemplate(decl);
        let source = if clang_Cursor_isNull(pattern) == 0 { pattern } else { decl };
        w.template_args = bind_template_args(source, under);
        // The class lives in a header of its own — a system one for `std::vector` — which
        // the main walk passes over. Here it is exactly what was asked for, so every
        // member it has is read against this anchor instead of its own position.
        w.anchor = Some(anchor);
        let mut fields = Vec::new();
        // No C++ spelling for the owner: a template instance's unnamed member structs stay
        // unnamed, and fields of them are left out as before.
        w.collect_fields(source, name, None, &mut fields);
        let (methods, move_only) = w.collect_methods(source, name);
        let consts = w.collect_consts(source, name);
        w.anchor = None;
        w.template_args.clear();
        // `::std::vector<float>` — the spelling the generated C++ writes, which is the
        // instantiation itself and not the Dazzle name it was given.
        let cpp = format!("::{}", spelling(under).trim_start_matches("::"));
        if let Some(layout) = w.layout(source, under) {
            w.layouts.insert(cpp.clone(), layout);
        }
        w.cpp = true;
        let kind = DeclKind::Struct {
            fields,
            opaque: false,
            is_union: clang_getCursorKind(decl) == CXCursor_UnionDecl,
            methods,
            move_only,
            consts,
            bases: Vec::new(),
            type_params: 0,
        };
        w.push_cpp(name.to_owned(), cpp, Vec::new(), anchor, kind);
    }
    clang_disposeTranslationUnit(tu);

    for (k, (cpp, name)) in wanted.iter().enumerate() {
        if members.contains(&k) {
            if !found_members.contains(&k) {
                let what = "an instance of the member function template, or names more than one";
                w.skip(name.clone(), anchor, format!("`{cpp}` does not name {what}"));
            }
            continue;
        }
        if !found.contains(name) {
            let what = match functions.contains(name.as_str()) {
                true => "an instance of the function template, or names more than one",
                false => "a class",
            };
            w.skip(name.clone(), anchor, format!("`{cpp}` does not name {what}"));
        }
    }
}

/// A field a class inherits, with its type as clang has it, for its size.
struct Inherited {
    field: Field,
    cursor_ty: CXType,
}

/// The type of `c`'s field `name`, as clang has it.
unsafe fn field_type(c: CXCursor, name: &str) -> CXType {
    let found = children(c).into_iter().find(|f| {
        clang_getCursorKind(*f) == CXCursor_FieldDecl && string(clang_getCursorSpelling(*f)) == name
    });
    match found {
        Some(f) => clang_getCursorType(f),
        None => clang_getCursorType(c),
    }
}

/// Where each inherited field is in the class inheriting it (T-0018). libclang gives a
/// field's offset only in the class declaring it, and a base's offset in a derived class
/// only from version 20, so C++ is asked: `__builtin_offsetof(Square, tag)`, written beside
/// the header and evaluated as a constant. A field it cannot place, a bit-field, is left
/// out of the class, saying so.
unsafe fn base_offsets(w: &mut Walker, index: CXIndex, main: &CString, args: &[CString]) {
    if w.base_fields.is_empty() {
        return;
    }
    let Some(mut source) = w.header_includes() else { return };
    for (k, (cpp, field, _)) in w.base_fields.iter().enumerate() {
        source.push_str(&format!(
            "constexpr unsigned long long __dz_off_{k} = __builtin_offsetof({cpp}, {field});\n"
        ));
    }
    let contents = cstring(&source);
    let mut unsaved = CXUnsavedFile {
        Filename: main.as_ptr(),
        Contents: contents.as_ptr(),
        Length: contents.as_bytes().len() as c_ulong,
    };
    let argv: Vec<*const c_char> = args.iter().map(|a| a.as_ptr()).collect();
    let mut tu: CXTranslationUnit = std::ptr::null_mut();
    let code = clang_parseTranslationUnit2(
        index,
        main.as_ptr(),
        argv.as_ptr(),
        argv.len() as c_int,
        &mut unsaved,
        1,
        CXTranslationUnit_SkipFunctionBodies,
        &mut tu,
    );
    let mut offsets: HashMap<usize, u64> = HashMap::new();
    if code == CXError_Success && !tu.is_null() {
        for c in children(clang_getTranslationUnitCursor(tu)) {
            if clang_getCursorKind(c) != CXCursor_VarDecl {
                continue;
            }
            let var = string(clang_getCursorSpelling(c));
            let Some(k) = var.strip_prefix("__dz_off_").and_then(|k| k.parse().ok()) else {
                continue;
            };
            if let Some(ConstValue::Int(v)) = evaluate(c) {
                offsets.insert(k, v as u64);
            }
        }
        clang_disposeTranslationUnit(tu);
    }
    for (k, (cpp, field, size)) in std::mem::take(&mut w.base_fields).into_iter().enumerate() {
        match offsets.get(&k) {
            Some(&at) => {
                if let Some(layout) = w.layouts.get_mut(&cpp) {
                    let at = FieldAt { name: field, offset_bits: at * 8, size, bits: 0 };
                    layout.fields.push(at);
                }
            }
            None => {
                let Some(d) = w.decls.iter_mut().find(|d| d.cpp == cpp) else { continue };
                let DeclKind::Struct { fields, .. } = &mut d.kind else { continue };
                let Some(i) = fields.iter().position(|f| f.name == field) else { continue };
                let f = fields.remove(i);
                w.skipped.push(Skipped {
                    name: format!("{}.{field}", d.name),
                    scope: d.scope.clone(),
                    loc: f.loc,
                    reason: "a field of a base whose place in the class the import cannot read"
                        .to_owned(),
                    help: None,
                });
            }
        }
    }
}

/// Why a member function template is left out until `[cpp.instantiate]` names an instance.
const MEMBER_TEMPLATE: &str = "a member function template; `[cpp.instantiate]` imports an \
                               instance of it as a method, `\"pr::Bag::get<int>\" = \"get_i32\"` \
                               (spec §15.4)";

/// The function of kind `kind` a variable's initialiser takes the address of:
/// `&pr::biggest<int>`, a `CXCursor_FunctionDecl`, or `&pr::Bag::get<int>`, a
/// `CXCursor_CXXMethod`.
unsafe fn referenced_function(c: CXCursor, kind: CXCursorKind) -> Option<CXCursor> {
    for e in children(c) {
        if clang_getCursorKind(e) == CXCursor_DeclRefExpr {
            let f = clang_getCursorReferenced(e);
            if clang_getCursorKind(f) == kind {
                return Some(f);
            }
        }
        if let Some(f) = referenced_function(e, kind) {
            return Some(f);
        }
    }
    None
}

/// `pr::Bag::get<int>` as its class's C++ path, `::pr::Bag`, the template's, `::pr::Bag::get`,
/// and the instance's spelling inside the class, `get<int>`.
fn split_member(cpp: &str) -> Option<(String, String, String)> {
    let cpp = cpp.trim().trim_start_matches("::");
    let open = cpp.find('<')?;
    let (class, name) = cpp[..open].trim().rsplit_once("::")?;
    let template = format!("::{class}::{name}");
    Some((format!("::{class}"), template, format!("{name}{}", &cpp[open..])))
}

/// A constant expression's value, as clang folds it.
unsafe fn evaluate(c: CXCursor) -> Option<ConstValue> {
    let result = clang_Cursor_Evaluate(c);
    if result.is_null() {
        return None;
    }
    let kind = clang_EvalResult_getKind(result);
    let single = matches!(clang_getCanonicalType(clang_getCursorType(c)).kind, CXType_Float);
    let value = match kind {
        // An unsigned one past an `i64`'s range, `1ULL << 63`, is not its bits read as signed.
        CXEval_Int if clang_EvalResult_isUnsignedInt(result) != 0 => {
            Some(ConstValue::Int(i128::from(clang_EvalResult_getAsUnsigned(result))))
        }
        CXEval_Int => Some(ConstValue::Int(i128::from(clang_EvalResult_getAsLongLong(result)))),
        CXEval_Float => {
            Some(ConstValue::Float { value: clang_EvalResult_getAsDouble(result), single })
        }
        _ => None,
    };
    clang_EvalResult_dispose(result);
    value
}

/// clang's errors, formatted as clang prints them. Warnings are the header's business.
unsafe fn diagnostics(tu: CXTranslationUnit) -> Vec<String> {
    let mut out = Vec::new();
    for i in 0..clang_getNumDiagnostics(tu) {
        let d = clang_getDiagnostic(tu, i);
        if clang_getDiagnosticSeverity(d) >= CXDiagnostic_Error {
            out.push(string(clang_formatDiagnostic(d, clang_defaultDiagnosticDisplayOptions())));
        }
        clang_disposeDiagnostic(d);
    }
    out
}

/// Those of `defines`, `NAME` or `NAME=value`, whose name is in the text of one of `files`,
/// sorted. A file that cannot be read may mention any of them.
fn mentioned(defines: &[String], files: &[PathBuf]) -> Vec<String> {
    let mut left: Vec<&String> = defines.iter().collect();
    let mut out: Vec<String> = Vec::new();
    for file in files {
        if left.is_empty() {
            break;
        }
        let bytes = std::fs::read(file).ok();
        let text = bytes.as_deref().map(String::from_utf8_lossy);
        left.retain(|define| {
            let name = define.split('=').next().unwrap_or_default().trim();
            let there = text.as_ref().is_none_or(|t| t.contains(name));
            if there {
                out.push((*define).clone());
            }
            !there
        });
    }
    out.sort();
    out.dedup();
    out
}

/// Every file the unit read, and — separately — the ones the unsaved main file includes
/// itself, which are the requested headers as the include search found them.
unsafe fn inclusions(tu: CXTranslationUnit) -> (Vec<PathBuf>, Vec<PathBuf>) {
    extern "C" fn visit(
        file: CXFile,
        _stack: *mut CXSourceLocation,
        len: c_uint,
        data: CXClientData,
    ) {
        // SAFETY: `data` is the pair passed below, alive for the whole visit.
        let out = unsafe { &mut *(data as *mut (Vec<PathBuf>, Vec<PathBuf>)) };
        let name = unsafe { string(clang_getFileName(file)) };
        if !name.is_empty() {
            // The stack holds one location per include on the way: one means the main
            // file included it directly.
            if len == 1 {
                out.1.push(PathBuf::from(&name));
            }
            out.0.push(PathBuf::from(name));
        }
    }
    let mut out: (Vec<PathBuf>, Vec<PathBuf>) = (Vec::new(), Vec::new());
    clang_getInclusions(tu, visit, &mut out as *mut (Vec<PathBuf>, Vec<PathBuf>) as CXClientData);
    // The unsaved main file is not on disk and cannot change under the cache.
    out.0.retain(|p| {
        p.file_name().is_none_or(|n| n != "__dz_import__.cpp" && n != "__dz_import__.c")
    });
    out
}

/// The system headers whose declarations this import is for: a requested header that is
/// itself a system header — `stdlib.h` — and every system header it brings in, since a C
/// library spreads its declarations over those (`malloc` is in `corecrt_malloc.h` on
/// Windows). A system header reached through a library's own header is still passed over,
/// so importing `raylib.h` does not import the C library with it (spec §15.1).
///
/// A file belongs to the requested header that first included it. One a library's header
/// included before a requested system header did is the library's, so a system header is
/// best requested in a recipe of its own.
unsafe fn asked_system_files(tu: CXTranslationUnit) -> HashSet<String> {
    struct Visit {
        tu: CXTranslationUnit,
        /// Each file, with the requested header it was reached through.
        roots: Vec<(String, String)>,
        asked: HashSet<String>,
    }
    extern "C" fn visit(
        file: CXFile,
        stack: *mut CXSourceLocation,
        len: c_uint,
        data: CXClientData,
    ) {
        // SAFETY: `data` is the `Visit` passed below, alive for the whole visit, and `stack`
        // holds `len` locations, innermost include first.
        let v = unsafe { &mut *(data as *mut Visit) };
        let name = unsafe { string(clang_getFileName(file)) };
        if name.is_empty() || len == 0 {
            return;
        }
        if len == 1 {
            let start = unsafe { clang_getLocationForOffset(v.tu, file, 0) };
            if unsafe { clang_Location_isInSystemHeader(start) } != 0 {
                v.asked.insert(name.clone());
            }
            v.roots.push((name.clone(), name));
            return;
        }
        // The outermost entry is the `#include` in the unsaved main file; the one inside it
        // is in the requested header that started this chain.
        let at = unsafe { *stack.add(len as usize - 2) };
        if let Some((root, _)) = unsafe { file_location(at) } {
            v.roots.push((name, root));
        }
    }
    let mut v = Visit { tu, roots: Vec::new(), asked: HashSet::new() };
    clang_getInclusions(tu, visit, &mut v as *mut Visit as CXClientData);
    v.roots.into_iter().filter(|(_, root)| v.asked.contains(root)).map(|(file, _)| file).collect()
}

/// `#include` lines for `targets`, each already bracketed or quoted.
fn includes(targets: impl Iterator<Item = String>) -> String {
    targets.map(|t| format!("#include {t}\n")).collect()
}

/// A path clang can be handed from anywhere.
///
/// **Absolute**, and deliberately so: the second unit stands where the generated C++
/// will, and a quoted include is searched from *its* directory first. clang reports a
/// header by whatever path the include search found it under, which is relative whenever
/// the `-I` was — and a relative path resolved from the wrong directory finds nothing,
/// which is how the macro pass silently imported nothing for a while.
fn absolute(path: &Path) -> PathBuf {
    match std::fs::canonicalize(path) {
        // Windows' canonical form is a `\\?\` path, which clang does not take.
        Ok(p) => PathBuf::from(p.to_string_lossy().trim_start_matches(r"\\?\").to_owned()),
        Err(_) => std::env::current_dir().map(|d| d.join(path)).unwrap_or_else(|_| path.to_owned()),
    }
}

#[derive(Default)]
struct Walker {
    files: Vec<PathBuf>,
    file_index: HashMap<String, u32>,
    decls: Vec<Decl>,
    skipped: Vec<Skipped>,
    seen: HashSet<String>,
    /// Each function declaration by clang's USR, which a redeclaration shares and an
    /// overload does not (spec §15.3).
    fn_usrs: HashSet<String>,
    /// The names, qualified, that functions hold, so a later overload joins its set.
    fn_names: HashSet<String>,
    /// Function templates, qualified: what a `[cpp.instantiate]` key names when it is not
    /// a class (spec §15.4, T-0361).
    fn_templates: HashSet<String>,
    /// A class's public member function templates, by their C++ path, `::pr::Bag::get`,
    /// each with the name it is left out under, `Bag::get`, until an instance is named
    /// (T-0365).
    member_templates: HashMap<String, String>,
    /// Each field a class inherits, by the class's C++ path, with its size: placed in the
    /// class's layout once [`base_offsets`] has read where it is (T-0018).
    base_fields: Vec<(String, String, u64)>,
    /// A C struct declares a named type inside it, which C++ names through the struct and C
    /// does not (T-0965): see [`NESTED_IS_CPP`].
    c_nested: bool,
    /// Records the header defines somewhere, so a forward declaration of one of them is
    /// passed over rather than imported as a handle.
    defined: HashSet<String>,
    /// The C++ paths of the private and protected types classes nest, which are not
    /// imported: what uses one is left out saying so (T-0360).
    hidden: HashSet<String>,
    /// Standard library instances that would share a Dazzle name with another the header
    /// uses, `std::vector<long long>` beside `std::vector<long>`, by [`clash_key`], with
    /// what the reason says of each (D-0150).
    std_clash: HashMap<String, String>,
    /// The operators met so far, which `finish_operators` puts onto their classes once
    /// every class is read (T-0358).
    operators: Vec<PendingOp>,
    /// `typedef struct { … } Vector2`: an anonymous struct or enum takes the name of the
    /// typedef that names it, keyed by where it is declared.
    anon_names: HashMap<(String, u32), String>,
    /// `struct { … } playback;` inside `ma_device_config`: a field whose struct has no name
    /// at all. C++ can still name the type, as `decltype(::ma_device_config::playback)`, and
    /// that spelling is kept here, keyed like [`Walker::anon_names`], which holds the name
    /// Dazzle gives it.
    anon_fields: HashMap<(String, u32), String>,
    /// Object-like macros whose value is not a plain number. A second parse asks clang what
    /// each one's expansion *is* — raylib's `RAYWHITE` is a `Color` (spec §15.2).
    macro_candidates: Vec<(String, Loc, Vec<String>)>,
    /// Where a declaration read outside the header itself is recorded as being — the
    /// template instantiation pass, whose class lives in a header the main walk passes
    /// over (spec §15.4).
    anchor: Option<Loc>,
    /// The requested headers, absolute, for the passes that parse them again.
    direct: Vec<PathBuf>,
    /// System headers whose declarations are imported all the same, because the recipe
    /// asked for one of them (see [`asked_system_files`]).
    asked_system: HashSet<String>,
    /// A class template's parameters bound to the instantiation being imported, by name:
    /// `T` to `int` while reading `Pair<int>` (spec §15.4). Empty everywhere else.
    template_args: HashMap<String, CXType>,
    /// The comment belonging to the declaration being recorded, taken by the next push.
    pending_docs: String,
    /// The C++ namespaces being walked, outermost first (spec §15.2).
    ns: Vec<String>,
    /// Whether anything read so far is C++'s alone (see [`Header::cpp`]).
    cpp: bool,
    /// Each class read, by its C++ path (see [`Header::layouts`]).
    layouts: std::collections::BTreeMap<String, Layout>,
    /// See [`Header::forwarders`].
    forwarders: std::collections::BTreeMap<String, String>,
    /// Each record type's `(destructs, boxed)`, by its canonical spelling, as worked out:
    /// one class is a member of many.
    lives: HashMap<String, (bool, bool)>,
}

impl Walker {
    unsafe fn walk(&mut self, tu: CXTranslationUnit) {
        let top = flatten(children(clang_getTranslationUnitCursor(tu)));
        self.note_definitions(&top);
        self.scope(tu, top);
        self.finish_operators();
    }

    /// Which records the headers define, by their C++ paths, so a forward declaration of
    /// one is passed over rather than taken for a handle. The whole unit is read first: the
    /// definition may come later, and in another block of the same namespace, as a library
    /// that opens `namespace JPH` in every header declares `class Vec3;` in one and defines
    /// it in another. Only a definition the walk will read counts, so a forward declaration
    /// of a type a system header defines stays a handle.
    unsafe fn note_definitions(&mut self, top: &[CXCursor]) {
        for &c in top {
            match clang_getCursorKind(c) {
                CXCursor_Namespace => {
                    let name = string(clang_getCursorSpelling(c));
                    if name.is_empty() {
                        continue;
                    }
                    self.ns.push(name);
                    self.note_definitions(&flatten(children(c)));
                    self.ns.pop();
                }
                CXCursor_StructDecl | CXCursor_UnionDecl | CXCursor_ClassDecl
                    if clang_isCursorDefinition(c) != 0 && !is_anonymous(c) && self.walked(c) =>
                {
                    let name = string(clang_getCursorSpelling(c));
                    self.defined.insert(self.qualified(&name));
                    if !is_cpp_record(c) {
                        self.note_definitions(&children(c));
                    }
                }
                _ => {}
            }
        }
    }

    /// Whether the walk reads declaration `c`, as [`Walker::place`] decides, without
    /// recording its file.
    unsafe fn walked(&self, c: CXCursor) -> bool {
        let loc = clang_getCursorLocation(c);
        if clang_Location_isFromMainFile(loc) != 0 {
            return false;
        }
        let Some((file, _)) = file_location(loc) else { return false };
        clang_Location_isInSystemHeader(loc) == 0 || self.asked_system.contains(&file)
    }

    /// Member function template `cpp`'s instance `f`, named `name`, as a method of its class
    /// (T-0365): the wrapper calls it by its C++ spelling, `get<int>`, as it calls any
    /// method, and the template is no longer listed as left out.
    unsafe fn member_instance(&mut self, f: CXCursor, cpp: &str, name: &str, anchor: Loc) {
        let Some((class, template, spelling)) = split_member(cpp) else { return };
        let Some(i) = self.decls.iter().position(|d| {
            d.cpp == class && matches!(d.kind, DeclKind::Struct { opaque: false, .. })
        }) else {
            return self.skip(
                name.to_owned(),
                anchor,
                format!("`{class}` is not an imported class"),
            );
        };
        let full = format!("{}::{name}", self.decls[i].name);
        self.anchor = Some(anchor);
        let method = self.method(f, name.to_owned(), &full, anchor, false);
        self.anchor = None;
        let Some(mut method) = method else { return };
        method.cpp_name = Some(spelling);
        method.docs = doc_comment(clang_getSpecializedCursorTemplate(f));
        let DeclKind::Struct { methods, .. } = &mut self.decls[i].kind else { return };
        methods.push(method);
        self.cpp = true;
        if let Some(left) = self.member_templates.get(&template) {
            let left = left.clone();
            self.skipped.retain(|s| !(s.name == left && s.reason == MEMBER_TEMPLATE));
        }
    }

    /// After the walk and the instantiations: a type only an instantiation brings,
    /// `Pair<int>`, is known by then to the members using it (spec §15.4).
    fn finish(&mut self) {
        self.adopt_handles();
        self.drop_dangling();
    }

    /// One namespace's worth of declarations — the whole header at the outermost level, and
    /// then each `namespace` inside it, which Dazzle reaches as a nested scope (spec §15.2).
    unsafe fn scope(&mut self, tu: CXTranslationUnit, top: Vec<CXCursor>) {
        for &c in &top {
            if clang_getCursorKind(c) != CXCursor_TypedefDecl {
                continue;
            }
            let under = clang_getCanonicalType(clang_getTypedefDeclUnderlyingType(c));
            let decl = clang_getTypeDeclaration(under);
            if matches!(
                clang_getCursorKind(decl),
                CXCursor_StructDecl | CXCursor_EnumDecl | CXCursor_ClassDecl | CXCursor_UnionDecl
            ) && (is_anonymous(decl) || untagged(decl))
            {
                if let Some(key) = position(decl) {
                    self.anon_names.insert(key, string(clang_getCursorSpelling(c)));
                }
            }
        }

        for c in top {
            // A namespace is walked in place: what it holds is named through it, and an
            // anonymous one has no name to reach it by, so it is left alone.
            if clang_getCursorKind(c) == CXCursor_Namespace {
                let name = string(clang_getCursorSpelling(c));
                if name.is_empty() {
                    continue;
                }
                // `namespace A { … }` written twice is one namespace, so the walk simply
                // re-enters it and the second block's declarations join the first's.
                self.ns.push(name);
                let inner = flatten(children(c));
                self.scope(tu, inner);
                self.ns.pop();
                continue;
            }
            let Some(loc) = self.place(c) else { continue };
            match clang_getCursorKind(c) {
                CXCursor_FunctionDecl => self.function(c, loc),
                CXCursor_StructDecl | CXCursor_ClassDecl => self.record(c, loc),
                CXCursor_EnumDecl => self.enumeration(c, loc),
                CXCursor_TypedefDecl | CXCursor_TypeAliasDecl => self.typedef(c, loc),
                CXCursor_MacroDefinition => self.macro_def(tu, c, loc),
                CXCursor_UnionDecl => self.record(c, loc),
                CXCursor_VarDecl => self.variable(c, loc),
                CXCursor_FunctionTemplate => {
                    let name = self.qualified(&string(clang_getCursorSpelling(c)));
                    self.fn_templates.insert(name);
                }
                _ => {}
            }
        }
    }

    /// Where a declaration is, or `None` for what is not the header's own: a system
    /// header's, the compiler's built-ins, and the unsaved file doing the including.
    unsafe fn place(&mut self, c: CXCursor) -> Option<Loc> {
        // A template instantiation's class is somewhere the main walk would pass over — a
        // system header for `std::vector` — but it is exactly what `[cpp.instantiate]`
        // asked for, so its members are placed at the anchor instead (spec §15.4).
        if let Some(anchor) = self.anchor {
            return Some(anchor);
        }
        let loc = clang_getCursorLocation(c);
        if clang_Location_isFromMainFile(loc) != 0 {
            return None;
        }
        let (file, offset) = file_location(loc)?;
        if clang_Location_isInSystemHeader(loc) != 0 && !self.asked_system.contains(&file) {
            return None;
        }
        let index = match self.file_index.get(&file) {
            Some(i) => *i,
            None => {
                let i = self.files.len() as u32;
                self.files.push(PathBuf::from(&file));
                self.file_index.insert(file, i);
                i
            }
        };
        let len = string(clang_getCursorSpelling(c)).len() as u32;
        Some(Loc { file: index, start: offset, end: offset + len })
    }

    fn skip(&mut self, name: String, loc: Loc, reason: impl Into<String>) {
        self.skip_with(name, loc, reason.into(), None);
    }

    fn skip_with(&mut self, name: String, loc: Loc, reason: String, help: Option<String>) {
        let scope = self.ns.clone();
        self.skipped.push(Skipped { name, scope, loc, reason, help });
    }

    /// A struct's or enum's name, or the name its typedef gives it when it has none.
    unsafe fn decl_name(&self, c: CXCursor) -> Option<String> {
        if is_anonymous(c) {
            position(c).and_then(|k| self.anon_names.get(&k).cloned())
        } else {
            Some(string(clang_getCursorSpelling(c)))
        }
    }

    fn claim(&mut self, name: &str) -> bool {
        self.seen.insert(self.qualified(name))
    }

    /// Where a declaration actually is, as C++ spells it — read from the declaration rather
    /// than from the walk, so a type referred to from elsewhere gets the same answer.
    ///
    /// This is what [`CType::Named`] carries: two namespaces may each declare a `Body`, and
    /// an unqualified name could not tell them apart (spec §15.2).
    unsafe fn cpp_path(&self, c: CXCursor) -> Option<String> {
        if let Some(cpp) = position(c).and_then(|k| self.anon_fields.get(&k)) {
            return Some(cpp.clone());
        }
        let name = self.decl_name(c)?;
        let mut scope = Vec::new();
        let mut parent = clang_getCursorSemanticParent(c);
        loop {
            match clang_getCursorKind(parent) {
                CXCursor_Namespace if clang_Cursor_isInlineNamespace(parent) == 0 => {
                    let n = string(clang_getCursorSpelling(parent));
                    if n.is_empty() {
                        return None; // an anonymous namespace has no name to reach it by
                    }
                    scope.push(n);
                }
                CXCursor_TranslationUnit => break,
                // A type nested in a C++ class is named through it, `::pr::Buffer::Stats`
                // (T-0360). One nested in a template's class has no spelling without the
                // template's arguments, so it names nothing here.
                CXCursor_ClassTemplate | CXCursor_ClassTemplatePartialSpecialization => {
                    return None;
                }
                CXCursor_StructDecl | CXCursor_ClassDecl | CXCursor_UnionDecl
                    if is_cpp_record(parent) =>
                {
                    if clang_Cursor_isNull(clang_getSpecializedCursorTemplate(parent)) == 0 {
                        return None;
                    }
                    scope.push(self.decl_name(parent)?);
                }
                // An inline namespace, `extern "C"`, and a C struct enclosing one, which C
                // keeps at file scope: none of them adds a segment Dazzle writes, so the
                // walk carries on outward.
                _ => {}
            }
            let next = clang_getCursorSemanticParent(parent);
            if clang_equalCursors(next, parent) != 0 {
                break;
            }
            parent = next;
        }
        scope.reverse();
        let mut out = String::from("::");
        for n in &scope {
            out.push_str(n);
            out.push_str("::");
        }
        out.push_str(&name);
        Some(out)
    }

    /// A name as C++ spells it here: the enclosing namespaces, then the name. Leading `::`
    /// so the generated code names the global one whatever it is nested in (spec §15.2).
    fn qualified(&self, name: &str) -> String {
        let mut out = String::from("::");
        for n in &self.ns {
            out.push_str(n);
            out.push_str("::");
        }
        out.push_str(name);
        out
    }

    /// The header as a second translation unit must `#include` it.
    ///
    /// The requested headers as `#include` lines a second unit can use, by absolute path
    /// (see [`absolute`]). `None` when nothing was found to include.
    fn header_includes(&self) -> Option<String> {
        if self.direct.is_empty() {
            return None;
        }
        let quoted = self
            .direct
            .iter()
            .map(|p| format!("\"{}\"", p.display().to_string().replace('\\', "/")));
        Some(includes(quoted))
    }

    /// [`Walker::push`] for a declaration read from a cursor, whose comment travels with it.
    unsafe fn push_at(&mut self, c: CXCursor, name: String, loc: Loc, kind: DeclKind) {
        self.pending_docs = doc_comment(c);
        self.push(name, loc, kind);
        self.pending_docs.clear();
    }

    /// Record a declaration under the namespace being walked.
    fn push(&mut self, name: String, loc: Loc, kind: DeclKind) {
        // A macro is the preprocessor's, not C++'s: it has no namespace and `::WHITE` would
        // not compile, so it is emitted by the bare name it was written with (spec §15.2).
        let cpp = match kind {
            DeclKind::Const { from_macro: true, .. } => name.clone(),
            _ => self.qualified(&name),
        };
        let scope = self.ns.clone();
        self.push_cpp(name, cpp, scope, loc, kind);
    }

    /// Record a declaration whose C++ spelling is not simply its name under the current
    /// namespace: a handle adopted from a type the header never shows, or the concrete type
    /// `[cpp.instantiate]` asked for (spec §15.4).
    fn push_cpp(
        &mut self,
        name: String,
        cpp: String,
        scope: Vec<String>,
        loc: Loc,
        kind: DeclKind,
    ) {
        let docs = std::mem::take(&mut self.pending_docs);
        // A namespace, a member function, a scoped enum, a reference or a default argument
        // is C++'s alone: C cannot include a header holding one (T-0352).
        self.cpp |= !scope.is_empty()
            || match &kind {
                DeclKind::Struct { methods, .. } => !methods.is_empty(),
                DeclKind::Enum { scoped, .. } => *scoped,
                DeclKind::Fn { params, .. } => {
                    params.iter().any(|p| p.has_default || matches!(p.ty, CType::Ref { .. }))
                }
                _ => false,
            };
        self.decls.push(Decl { name, scope, cpp, loc, docs, kind });
    }

    /// How `ty` is laid out, and how one lives (see [`Layout`]). `decl` is where its
    /// constructors are read: the template a class was instantiated from, whose members
    /// libclang shows where the instance's it does not. `None` for a type with no size.
    unsafe fn layout(&mut self, decl: CXCursor, ty: CXType) -> Option<Layout> {
        let (size, align) = (clang_Type_getSizeOf(ty), clang_Type_getAlignOf(ty));
        if size < 0 || align <= 0 {
            return None;
        }
        let mut fields = Vec::new();
        record_fields(ty, 0, &mut fields);
        let (destructs, boxed) = self.life(ty);
        // A class that declares no constructor has the one C++ gives it only where each
        // member and base can be made with none: not with a reference or `const` member,
        // nor one that has no default of its own (T-0368).
        let default_ctor = default_constructible(decl)
            && (declares_ctor(decl) || implicit_default(decl, ty, false, 0));
        let ctor_only = ctor_only(decl, ty, 0);
        Some(Layout {
            size: size as u64,
            align: align as u64,
            fields,
            destructs,
            boxed,
            default_ctor,
            ctor_only,
            constructs: ctor_only || clang_isPODType(ty) == 0,
            packed: packed(ty, align as u64),
        })
    }

    /// Whether C++ runs code when a `ty` dies, and whether it is kept on the heap: whether
    /// it is not trivially copyable, which is when C++ says its bytes may be copied to make
    /// another (see [`Layout`], T-0377). libclang has no query for it, so it is read from
    /// the class: a virtual function or base, a destructor, copy or move constructor or
    /// assignment it writes itself, a destructor that is deleted, copy and move
    /// constructors that are all deleted, and the same of every base and member.
    unsafe fn life(&mut self, ty: CXType) -> (bool, bool) {
        let mut ty = clang_getCanonicalType(ty);
        while ty.kind == CXType_ConstantArray {
            ty = clang_getCanonicalType(clang_getArrayElementType(ty));
        }
        if ty.kind != CXType_Record {
            return (false, false);
        }
        let key = spelling(ty);
        if let Some(&known) = self.lives.get(&key) {
            return known;
        }
        // Begun before its members are looked at, so a class that holds itself through a
        // pointer — never by value — does not recurse.
        self.lives.insert(key.clone(), (false, false));
        let decl = clang_getTypeDeclaration(ty);
        let own = members_cursor(decl);
        let (mut destructs, mut boxed) = (false, false);
        // Its copy and move constructors: whether it declares any, and any not deleted.
        let (mut declared, mut usable) = (false, false);
        for m in children(own) {
            let available = clang_getCursorAvailability(m) != CXAvailability_NotAvailable;
            let written = available && clang_CXXMethod_isDefaulted(m) == 0;
            match clang_getCursorKind(m) {
                CXCursor_Destructor => {
                    destructs |= written;
                    boxed |= written || !available || clang_CXXMethod_isVirtual(m) != 0;
                }
                CXCursor_Constructor
                    if clang_CXXConstructor_isCopyConstructor(m) != 0
                        || clang_CXXConstructor_isMoveConstructor(m) != 0 =>
                {
                    declared = true;
                    usable |= available;
                    boxed |= written;
                }
                CXCursor_CXXMethod => {
                    boxed |= clang_CXXMethod_isVirtual(m) != 0;
                    // A copy or move assignment it writes is code C++ runs to copy one.
                    if written
                        && string(clang_getCursorSpelling(m)) == "operator="
                        && clang_Cursor_getNumArguments(m) == 1
                        && names_class(clang_getCursorType(clang_Cursor_getArgument(m, 0)), own)
                    {
                        boxed = true;
                    }
                }
                CXCursor_CXXBaseSpecifier => {
                    boxed |= clang_isVirtualBase(m) != 0;
                    let (d, b) = self.life(clang_getCursorType(m));
                    destructs |= d;
                    boxed |= b;
                }
                _ => {}
            }
        }
        // Copy and move constructors that are all deleted: C++ never makes one from another,
        // and the one there is stays where it was made (`Pinned`, Jolt's `NonCopyable`).
        boxed |= declared && !usable;
        for f in fields_of(ty) {
            let (d, b) = self.life(clang_getCursorType(f));
            destructs |= d;
            boxed |= b;
        }
        self.lives.insert(key, (destructs, boxed));
        (destructs, boxed)
    }

    /// Whether `ty` holds a class kept on the heap by value, or points to one, or is a
    /// function taking or giving one: what C would read as the object where Dazzle holds a
    /// box (T-0377).
    unsafe fn reaches_box(&mut self, ty: CXType) -> bool {
        let ty = clang_getCanonicalType(ty);
        match ty.kind {
            CXType_ConstantArray | CXType_IncompleteArray => {
                self.reaches_box(clang_getArrayElementType(ty))
            }
            CXType_Record => self.life(ty).1,
            CXType_Pointer | CXType_LValueReference | CXType_RValueReference => {
                self.reaches_box(clang_getPointeeType(ty))
            }
            CXType_FunctionProto | CXType_FunctionNoProto => {
                let n = clang_getNumArgTypes(ty).max(0) as u32;
                self.reaches_box(clang_getResultType(ty))
                    || (0..n).any(|i| self.reaches_box(clang_getArgType(ty, i)))
            }
            _ => false,
        }
    }

    unsafe fn function(&mut self, c: CXCursor, loc: Loc) {
        let name = string(clang_getCursorSpelling(c));
        if is_operator(&name) {
            return self.free_operator(c, name, loc);
        }
        // A second declaration of a name is a redeclaration when clang gives it the same
        // USR, and an overload when it does not; every overload is imported, and the call
        // chooses among them (spec §15.3). A name a type has already taken stays the type's.
        let usr = string(clang_getCursorUSR(c));
        if !self.fn_usrs.insert(usr) {
            return; // a redeclaration
        }
        let qualified = self.qualified(&name);
        if !self.fn_names.contains(&qualified) && !self.claim(&name) {
            return;
        }
        self.fn_names.insert(qualified);
        if let Some(kind) = self.function_kind(c, &name, loc) {
            self.push_at(c, name, loc, kind);
        }
    }

    /// A function's parameters and result, or `None`, its reason recorded, when the import
    /// cannot take it: what a declaration and a function template's instance share.
    unsafe fn function_kind(&mut self, c: CXCursor, name: &str, loc: Loc) -> Option<DeclKind> {
        let name = name.to_owned();
        // A variadic function is imported only when it is `printf`'s kind, its last fixed
        // parameter the format: Dazzle then passes one text argument there and the call
        // writes `"%s"` in its place, so no text is read as specifiers and nothing unchecked
        // crosses (spec §15.2, T-0008, D-0111). Any other is left out.
        let printf = clang_isFunctionTypeVariadic(clang_getCursorType(c)) != 0;
        if printf && !printf_format(c) {
            self.skip(
                name,
                loc,
                "a variadic function that is not printf-style; spec §15.2 imports those and \
                 fixed-arity ones",
            );
            return None;
        }
        let params = self.parameters(c, &name, loc)?;
        if printf && !params.last().is_some_and(|p| p.ty == CType::CStr) {
            self.skip(name, loc, "a printf-style function whose format is not a `const char*`");
            return None;
        }
        let result = clang_getCursorResultType(c);
        let ret = self.map_type(result);
        if let Some(reason) = refused(&ret, Place::Result) {
            let help = (matches!(ret, CType::Std(_)) || ret.is_view()).then(|| self.shim_help(c));
            self.skip_with(name, loc, reason, help);
            return None;
        }
        let ret_cast = self.mismatched_spelling(result).is_some();
        // A function with C++ linkage has a mangled name, which only C++ can call: `_Z` by
        // the Itanium ABI (`__Z` where symbols take an underscore), `?` by Microsoft's.
        let mangled = string(clang_Cursor_getMangling(c));
        self.cpp |=
            mangled.starts_with("_Z") || mangled.starts_with("__Z") || mangled.starts_with('?');
        Some(DeclKind::Fn { params, ret, ret_cast, printf })
    }

    unsafe fn record(&mut self, c: CXCursor, loc: Loc) {
        let Some(name) = self.decl_name(c) else { return };
        // A struct the header declares and never defines is a handle it hands out —
        // `RGFW_window`, `GLFWwindow`, `FILE`. It imports as an opaque type so the
        // functions taking one keep working (spec §15.2, §18.40). A definition elsewhere
        // in the header wins, whichever came first.
        if clang_isCursorDefinition(c) == 0 {
            if !self.defined.contains(&self.qualified(&name)) && self.claim(&name) {
                let loc = Loc { end: loc.start + name.len() as u32, ..loc };
                // `union SDL_Event;` is a union's tag still, which C keeps apart from a
                // struct's.
                let kind = DeclKind::Struct {
                    fields: Vec::new(),
                    opaque: true,
                    is_union: clang_getCursorKind(c) == CXCursor_UnionDecl,
                    methods: Vec::new(),
                    move_only: false,
                    consts: Vec::new(),
                    bases: Vec::new(),
                    type_params: 0,
                };
                self.push_at(c, name, loc, kind);
            }
            return;
        }
        if !self.claim(&name) {
            return;
        }
        let loc = Loc { end: loc.start + name.len() as u32, ..loc };
        let mut fields = Vec::new();
        let cpp = self.qualified(&name);
        self.collect_fields(c, &name, Some(&cpp), &mut fields);
        let is_union = clang_getCursorKind(c) == CXCursor_UnionDecl;
        let (mut methods, move_only) = self.collect_methods(c, &name);
        let consts = self.collect_consts(c, &name);
        let bases = if is_cpp_record(c) {
            self.inherit(c, &name, &cpp, loc, &mut fields, &mut methods)
        } else {
            Vec::new()
        };
        // A class only a constructor makes, which declares none, is made by the one C++
        // gives it, where C++ gives one: what a program calls in place of the literal the
        // checker refuses, `pr::Poly()` (T-0367). So is one whose members have initialisers,
        // which that constructor runs (T-0981).
        if is_cpp_record(c)
            && (ctor_only(c, clang_getCursorType(c), 0)
                || children(c)
                    .into_iter()
                    .any(|f| clang_getCursorKind(f) == CXCursor_FieldDecl && initialised(f)))
            && !declares_ctor(c)
            && implicit_default(c, clang_getCursorType(c), false, 0)
        {
            let ctor = Method {
                name: name.clone(),
                loc,
                params: Vec::new(),
                ret: CType::Void,
                ret_cast: false,
                receiver: None,
                docs: String::new(),
                is_ctor: true,
                op: None,
                cpp_name: None,
            };
            methods.insert(0, ctor);
        }
        if is_cpp_record(c) {
            if let Some(text) = self.forwarder(c, &cpp) {
                self.forwarders.insert(cpp.clone(), text);
            }
        }
        if let Some(layout) = self.layout(c, clang_getCursorType(c)) {
            self.layouts.insert(cpp, layout);
        }
        let kind = DeclKind::Struct {
            fields,
            opaque: false,
            is_union,
            methods,
            move_only,
            consts,
            bases,
            type_params: 0,
        };
        self.push_at(c, name.clone(), loc, kind);
        if is_cpp_record(c) {
            self.nested(c, name);
        } else {
            self.file_scope_types(c);
        }
    }

    /// The types a C struct declares inside it, `struct Out { struct In { int k; } in_; }`:
    /// each is at the file's scope in C, whatever it is written in, so it is imported under
    /// its own name, `In`, and an `enum`'s enumerators under theirs (T-0956, T-0965, spec
    /// §15.2).
    unsafe fn file_scope_types(&mut self, c: CXCursor) {
        for n in children(c) {
            let kind = clang_getCursorKind(n);
            if clang_isCursorDefinition(n) == 0 {
                continue;
            }
            let record = matches!(kind, CXCursor_StructDecl | CXCursor_UnionDecl);
            if record && is_anonymous(n) {
                self.file_scope_types(n);
                continue;
            }
            if !record && kind != CXCursor_EnumDecl {
                continue;
            }
            self.c_nested |= !is_anonymous(n);
            let Some(loc) = self.place(n) else { continue };
            if record {
                self.record(n, loc);
            } else {
                self.enumeration(n, loc);
            }
        }
    }

    /// The public types a C++ class declares inside it, each a declaration of its own
    /// named through the class, `shapes::Buffer::Stats`, as a namespace's are (T-0360,
    /// spec §15.2). The class is a scope segment while they are read, so their C++ paths
    /// and the reasons for what they leave out are its. A private or protected one is not
    /// imported, and a public member using it is left out, naming it.
    unsafe fn nested(&mut self, c: CXCursor, class: String) {
        let types: Vec<CXCursor> = children(c)
            .into_iter()
            .filter(|n| {
                matches!(
                    clang_getCursorKind(*n),
                    CXCursor_StructDecl
                        | CXCursor_ClassDecl
                        | CXCursor_UnionDecl
                        | CXCursor_EnumDecl
                ) && (!is_anonymous(*n) || clang_getCursorKind(*n) == CXCursor_EnumDecl)
            })
            .collect();
        if types.is_empty() {
            return;
        }
        self.ns.push(class);
        let (inner, hidden): (Vec<CXCursor>, Vec<CXCursor>) =
            types.into_iter().partition(|n| clang_getCXXAccessSpecifier(*n) == CX_CXXPublic);
        for n in hidden {
            let name = string(clang_getCursorSpelling(n));
            self.hidden.insert(self.qualified(&name));
        }
        // Which of them the class defines, so a forward declaration of one defined further
        // down is not taken for a handle (as `scope` does for a namespace).
        for &n in &inner {
            if clang_getCursorKind(n) != CXCursor_EnumDecl && clang_isCursorDefinition(n) != 0 {
                let name = string(clang_getCursorSpelling(n));
                self.defined.insert(self.qualified(&name));
            }
        }
        for n in inner {
            let Some(loc) = self.place(n) else { continue };
            match clang_getCursorKind(n) {
                CXCursor_EnumDecl => self.enumeration(n, loc),
                _ => self.record(n, loc),
            }
        }
        self.ns.pop();
    }

    /// A C++ class's public member functions, and whether C++ destroys it itself.
    ///
    /// Only public ones: a private member is not Dazzle's to call, and §15.2 makes a private
    /// data member opaque padding for the same reason. A method Dazzle cannot yet name — a
    /// reference parameter, an overload on a type that did not map — is recorded as skipped
    /// and the class keeps everything else (spec §15.2).
    unsafe fn collect_methods(&mut self, c: CXCursor, owner: &str) -> (Vec<Method>, bool) {
        let mut out: Vec<Method> = Vec::new();
        let (mut destructs, mut copyable) = (false, false);
        for m in children(c) {
            let kind = clang_getCursorKind(m);
            // A destructor the class writes for itself is what makes it move-only: C++ runs
            // it, so Dazzle never emits a `drop` for one (spec §15.2).
            if kind == CXCursor_Destructor {
                destructs = clang_CXXMethod_isDefaulted(m) == 0;
                continue;
            }
            if kind == CXCursor_Constructor
                && clang_CXXConstructor_isCopyConstructor(m) != 0
                && clang_getCXXAccessSpecifier(m) == CX_CXXPublic
                && clang_getCursorAvailability(m) != CXAvailability_NotAvailable
            {
                // "unless it also has a copy constructor, which makes C++ RAII types obey
                // Dazzle's rules automatically" (spec §15.2).
                copyable = true;
            }
            // `operator bool()`: Dazzle converts only through an `As` or an `ImplicitAs`.
            if kind == CXCursor_ConversionFunction && clang_getCXXAccessSpecifier(m) == CX_CXXPublic
            {
                if let Some(mloc) = self.place(m) {
                    let name = string(clang_getCursorSpelling(m));
                    self.skip(
                        format!("{owner}::{name}"),
                        mloc,
                        "a conversion operator; Dazzle converts through an `As` or an \
                         `ImplicitAs` (spec §7.2, §10.6)",
                    );
                }
                continue;
            }
            // A member function template is imported only as the instances `[cpp.instantiate]`
            // names (spec §15.4, T-0365); until one is, it is left out saying so. An
            // instantiated class's own are not looked for: its key names the class.
            if kind == CXCursor_FunctionTemplate
                && clang_getCXXAccessSpecifier(m) == CX_CXXPublic
                && self.anchor.is_none()
            {
                if let Some(mloc) = self.place(m) {
                    let full = format!("{owner}::{}", string(clang_getCursorSpelling(m)));
                    self.member_templates.insert(self.qualified(&full), full.clone());
                    self.skip(full, mloc, MEMBER_TEMPLATE);
                }
                continue;
            }
            if !matches!(kind, CXCursor_CXXMethod | CXCursor_Constructor) {
                continue;
            }
            if clang_getCXXAccessSpecifier(m) != CX_CXXPublic {
                continue;
            }
            // A copy or move constructor is C++'s own business: Dazzle copies and moves by
            // the rules of §6.3, and calling one by hand is not how either is spelled.
            if kind == CXCursor_Constructor
                && (clang_CXXConstructor_isCopyConstructor(m) != 0
                    || clang_CXXConstructor_isMoveConstructor(m) != 0)
            {
                continue;
            }
            let Some(mloc) = self.place(m) else { continue };
            let is_ctor = kind == CXCursor_Constructor;
            let mname = if is_ctor { owner.to_owned() } else { string(clang_getCursorSpelling(m)) };
            let full = format!("{owner}::{mname}");
            // An operator is spelled `operator+` in C++ and is not a name Dazzle can write:
            // the class implements the operator trait it stands for (spec §11.2, T-0358).
            // One with no trait is recorded with why, so `dz api` shows it was seen (T-0015).
            // A class's own `operator new` and `delete` are how C++ allocates it, never a call
            // a program writes, so they are passed over without a word (T-0010).
            if !is_ctor && is_allocation(&mname) {
                continue;
            }
            let pending = if !is_ctor && is_operator(&mname) {
                let operands = clang_Cursor_getNumArguments(m).max(0) as usize + 1;
                match pending_operator(operator_symbol(&mname), operands) {
                    Ok(p) => Some(p),
                    Err(reason) => {
                        self.skip(full, mloc, reason);
                        continue;
                    }
                }
            } else {
                None
            };
            let Some(method) = self.method(m, mname, &full, mloc, is_ctor) else { continue };
            match pending {
                None => out.push(method),
                Some(kind) => {
                    let first = clang_getCursorType(clang_Cursor_getArgument(m, 0));
                    let same = clang_Cursor_getNumArguments(m) == 1 && names_class(first, c);
                    let class = OpClass::Named(self.ns.clone(), owner.to_owned());
                    let scope = self.ns.clone();
                    self.operators.push(PendingOp { class, kind, method, same, full, scope });
                }
            }
        }
        (out, destructs && !copyable)
    }

    /// A member function as Dazzle calls it, or `None`, its reason recorded, when a type in
    /// it does not cross.
    unsafe fn method(
        &mut self,
        m: CXCursor,
        name: String,
        full: &str,
        loc: Loc,
        is_ctor: bool,
    ) -> Option<Method> {
        if clang_isFunctionTypeVariadic(clang_getCursorType(m)) != 0 {
            self.skip(
                full.to_owned(),
                loc,
                "a variadic function; spec §15.2 imports a fixed-arity one",
            );
            return None;
        }
        let params = self.parameters(m, full, loc)?;
        let result = clang_getCursorResultType(m);
        let ret = if is_ctor { CType::Void } else { self.map_type(result) };
        if let Some(reason) = refused(&ret, Place::Result) {
            let help = (matches!(ret, CType::Std(_)) || ret.is_view()).then(|| self.shim_help(m));
            self.skip_with(full.to_owned(), loc, reason, help);
            return None;
        }
        // A `static` member function has no receiver: Dazzle calls it through the type,
        // `Buffer::make(8)`, as an associated function (spec §7.3, §15.2).
        let receiver = if is_ctor || clang_CXXMethod_isStatic(m) != 0 {
            None
        } else if clang_CXXMethod_isConst(m) != 0 {
            Some(Receiver::Ref)
        } else {
            Some(Receiver::MutRef)
        };
        Some(Method {
            name,
            loc,
            params,
            ret_cast: !is_ctor && self.mismatched_spelling(result).is_some(),
            ret,
            receiver,
            docs: doc_comment(m),
            is_ctor,
            op: None,
            cpp_name: None,
        })
    }

    /// What C++ class `c` inherits from its public bases (T-0018): their public fields and
    /// methods join its own, which hide any of the same name, as in C++. A name two bases
    /// both give is ambiguous to C++ and is not taken. The wrappers call an inherited
    /// method on the derived class, `static_cast<Square*>(p)->doubled()`, so C++ moves the
    /// pointer to the base itself. An inherited field is placed at its offset in the
    /// derived class, which [`base_offsets`] reads after the walk; one of a `virtual` base
    /// has no place C knows, and is left out saying so. Returns the class's bases.
    unsafe fn inherit(
        &mut self,
        c: CXCursor,
        owner: &str,
        owner_cpp: &str,
        loc: Loc,
        fields: &mut Vec<Field>,
        methods: &mut Vec<Method>,
    ) -> Vec<String> {
        let (from_fields, from_methods, bases) = self.inherited(c, owner, false, 0);
        let own: HashSet<String> = fields.iter().map(|f| f.name.clone()).collect();
        for (f, through_virtual) in from_fields {
            if own.contains(&f.field.name) {
                continue;
            }
            if through_virtual {
                self.skip(
                    format!("{owner}.{}", f.field.name),
                    loc,
                    "a field of a `virtual` base, whose place in the class C++ decides as the \
                     program runs",
                );
                continue;
            }
            let size = clang_Type_getSizeOf(f.cursor_ty);
            self.base_fields.push((owner_cpp.to_owned(), f.field.name.clone(), size.max(0) as u64));
            fields.push(f.field);
        }
        let own: HashSet<String> =
            methods.iter().filter(|m| !m.is_ctor).map(|m| m.name.clone()).collect();
        methods.extend(from_methods.into_iter().filter(|m| !own.contains(&m.name)));
        bases
    }

    /// The public fields and methods `c`'s public bases give it, each with whether it came
    /// through a `virtual` base, and the bases' C++ paths. `owner` names the class they
    /// are for, in what is recorded.
    unsafe fn inherited(
        &mut self,
        c: CXCursor,
        owner: &str,
        through_virtual: bool,
        depth: u32,
    ) -> (Vec<(Inherited, bool)>, Vec<Method>, Vec<String>) {
        let mut per_base = Vec::new();
        let mut bases: Vec<String> = Vec::new();
        if depth > 16 {
            return (Vec::new(), Vec::new(), bases);
        }
        for b in children(c) {
            if clang_getCursorKind(b) != CXCursor_CXXBaseSpecifier
                || clang_getCXXAccessSpecifier(b) != CX_CXXPublic
            {
                continue;
            }
            let ty = clang_getCanonicalType(clang_getCursorType(b));
            let def = clang_getCursorDefinition(clang_getTypeDeclaration(ty));
            if clang_Cursor_isNull(def) != 0 {
                continue;
            }
            let Some(path) = self.cpp_path(def) else { continue };
            let virt = through_virtual || clang_isVirtualBase(b) != 0;
            // A base that is a template's instance, `RefTarget<ShapeSettings>`, has no members
            // in libclang when it is implicit, so they are read from the template with its
            // parameters bound, as `[cpp.instantiate]` reads one (spec §15.4).
            let pattern = clang_getSpecializedCursorTemplate(def);
            let (def, bound, path) =
                if clang_Cursor_isNull(pattern) == 0 && children(def).is_empty() {
                    // Named as the instance, `::JPH::RefTarget<JPH::ShapeSettings>`, which is
                    // what C++ converts to.
                    let path = format!("::{}", spelling(ty).trim_start_matches("::"));
                    (pattern, bind_template_args(pattern, ty), path)
                } else {
                    (def, HashMap::new(), path)
                };
            let outer = std::mem::replace(&mut self.template_args, bound);
            // What a base would record about itself, it records where it is imported.
            let (skipped, operators) = (self.skipped.len(), self.operators.len());
            let mut own_fields = Vec::new();
            self.collect_fields(def, owner, None, &mut own_fields);
            let mut own_methods = Vec::new();
            for m in children(def) {
                if clang_getCursorKind(m) != CXCursor_CXXMethod
                    || clang_getCXXAccessSpecifier(m) != CX_CXXPublic
                {
                    continue;
                }
                let name = string(clang_getCursorSpelling(m));
                if is_operator(&name) {
                    continue;
                }
                let Some(mloc) = self.place(m) else { continue };
                let full = format!("{owner}::{name}");
                if let Some(method) = self.method(m, name, &full, mloc, false) {
                    own_methods.push(method);
                }
            }
            self.skipped.truncate(skipped);
            self.operators.truncate(operators);
            self.template_args = outer;
            let (up_fields, up_methods, up_bases) = self.inherited(def, owner, virt, depth + 1);
            let field_names: HashSet<String> = own_fields.iter().map(|f| f.name.clone()).collect();
            let method_names: HashSet<String> =
                own_methods.iter().map(|m| m.name.clone()).collect();
            let mut f: Vec<(Inherited, bool)> = own_fields
                .into_iter()
                .map(|field| {
                    let cursor_ty = field_type(def, &field.name);
                    (Inherited { field, cursor_ty }, virt)
                })
                .collect();
            f.extend(up_fields.into_iter().filter(|(x, _)| !field_names.contains(&x.field.name)));
            own_methods.extend(up_methods.into_iter().filter(|m| !method_names.contains(&m.name)));
            per_base.push((f, own_methods));
            bases.push(path);
            bases.extend(up_bases);
        }
        // A name given by two bases is ambiguous to C++, and so is a base reached twice.
        let mut count: HashMap<String, usize> = HashMap::new();
        for (f, m) in &per_base {
            let names: HashSet<&String> =
                f.iter().map(|(x, _)| &x.field.name).chain(m.iter().map(|m| &m.name)).collect();
            for n in names {
                *count.entry(n.clone()).or_default() += 1;
            }
        }
        let once = |n: &String| count.get(n) == Some(&1);
        let (mut fields, mut methods) = (Vec::new(), Vec::new());
        for (f, m) in per_base {
            fields.extend(f.into_iter().filter(|(x, _)| once(&x.field.name)));
            methods.extend(m.into_iter().filter(|m| once(&m.name)));
        }
        let mut seen: HashMap<String, usize> = HashMap::new();
        for b in &bases {
            *seen.entry(b.clone()).or_default() += 1;
        }
        bases.retain(|b| seen[b] == 1);
        (fields, methods, bases)
    }

    /// `Vec2 operator+(const Vec2& a, const Vec2& b)` outside the class: an operator of the
    /// class its first operand is, that operand its receiver, once the walk has met the
    /// class (spec §11.2, T-0358).
    unsafe fn free_operator(&mut self, c: CXCursor, name: String, loc: Loc) {
        let operands = clang_Cursor_getNumArguments(c).max(0) as usize;
        let kind = match pending_operator(operator_symbol(&name), operands) {
            Ok(kind) => kind,
            Err(reason) => return self.skip(name, loc, reason),
        };
        let first = clang_getCursorType(clang_Cursor_getArgument(c, 0));
        let (class_ty, mutable) = match first.kind {
            CXType_LValueReference => {
                let r = clang_getPointeeType(first);
                (r, clang_isConstQualifiedType(r) == 0)
            }
            CXType_RValueReference => (clang_getPointeeType(first), false),
            _ => (first, false),
        };
        let decl = clang_getTypeDeclaration(clang_getCanonicalType(class_ty));
        let class_cpp = match clang_getCursorKind(decl) {
            CXCursor_StructDecl | CXCursor_ClassDecl | CXCursor_UnionDecl => self.cpp_path(decl),
            _ => None,
        };
        let Some(class_cpp) = class_cpp else {
            return self.skip(name, loc, "an operator whose first operand is not a class");
        };
        let Some(mut params) = self.parameters(c, &name, loc) else { return };
        params.remove(0);
        let result = clang_getCursorResultType(c);
        let ret = self.map_type(result);
        if let Some(reason) = refused(&ret, Place::Result) {
            return self.skip(name, loc, reason);
        }
        let same =
            operands == 2 && names_class(clang_getCursorType(clang_Cursor_getArgument(c, 1)), decl);
        let method = Method {
            name: name.clone(),
            loc,
            params,
            ret_cast: self.mismatched_spelling(result).is_some(),
            ret,
            receiver: Some(if mutable { Receiver::MutRef } else { Receiver::Ref }),
            docs: doc_comment(c),
            is_ctor: false,
            op: None,
            cpp_name: None,
        };
        let scope = self.ns.clone();
        let class = OpClass::Cpp(class_cpp);
        self.operators.push(PendingOp { class, kind, method, same, full: name, scope });
    }

    /// Each operator the walk met, onto its class: as the trait it stands for, `Ord`
    /// from `<` and `==` together, and `!=`, `<=`, `>`, `>=` as nothing at all, since
    /// Dazzle makes them from `Eq` and `Ord` (spec §11.2). What does not fit its trait's
    /// shape is left out, saying why.
    fn finish_operators(&mut self) {
        let pending = std::mem::take(&mut self.operators);
        let find = |decls: &[Decl], class: &OpClass| {
            decls.iter().position(|d| {
                matches!(d.kind, DeclKind::Struct { .. })
                    && match class {
                        OpClass::Named(scope, name) => d.scope == *scope && d.name == *name,
                        OpClass::Cpp(cpp) => d.cpp == *cpp,
                    }
            })
        };
        let mut later = Vec::new();
        for p in pending {
            let Some(at) = find(&self.decls, &p.class) else {
                self.skipped.push(Skipped {
                    name: p.full,
                    scope: p.scope,
                    loc: p.method.loc,
                    reason: "an operator of a class the import does not have".into(),
                    help: None,
                });
                continue;
            };
            match p.kind {
                Pending::Op(op) => match shape_operator(op, p.method.clone(), p.same) {
                    Ok(m) => self.attach(at, m),
                    Err(reason) => self.skipped.push(Skipped {
                        name: p.full,
                        scope: p.scope,
                        loc: p.method.loc,
                        reason,
                        help: None,
                    }),
                },
                _ => later.push((at, p)),
            }
        }
        let has = |decls: &[Decl], at: usize, op: Operator| match &decls[at].kind {
            DeclKind::Struct { methods, .. } => methods.iter().any(|m| m.op == Some(op)),
            _ => false,
        };
        // `<` first, so `Ord` is there when `<=` asks for it.
        later.sort_by_key(|(_, p)| matches!(p.kind, Pending::Derived(_)));
        for (at, p) in later {
            let reason = match &p.kind {
                Pending::Lt if !p.same => Some(
                    "an `operator<` with another type; `Ord` compares a type with itself \
                          (spec §11.2)"
                        .to_owned(),
                ),
                Pending::Lt if !has(&self.decls, at, Operator::Eq) => Some(
                    "an `operator<` with no `operator==`; Dazzle's `Ord` is made from the two \
                     (spec §11.2)"
                        .to_owned(),
                ),
                Pending::Lt if has(&self.decls, at, Operator::Cmp) => None,
                Pending::Lt => {
                    let mut m = p.method.clone();
                    m.ret = CType::Int(CInt { bits: 8, signed: true, varies: false });
                    m.ret_cast = false;
                    m.receiver = Some(Receiver::Ref);
                    m.op = Some(Operator::Cmp);
                    self.attach(at, m);
                    None
                }
                Pending::Derived(symbol) => {
                    let (base, op) = match symbol.as_str() {
                        "!=" => ("==", Operator::Eq),
                        _ => ("<` and `==", Operator::Cmp),
                    };
                    (!has(&self.decls, at, op)).then(|| {
                        format!(
                            "Dazzle makes `{symbol}` from `{base}`, which the class does not \
                             have (spec §11.2)"
                        )
                    })
                }
                Pending::Op(_) => None,
            };
            if let Some(reason) = reason {
                let loc = p.method.loc;
                self.skipped.push(Skipped {
                    name: p.full,
                    scope: p.scope,
                    loc,
                    reason,
                    help: None,
                });
            }
        }
    }

    /// `m` onto the class at `at` in [`Walker::decls`].
    fn attach(&mut self, at: usize, m: Method) {
        if let DeclKind::Struct { methods, .. } = &mut self.decls[at].kind {
            methods.push(m);
            // Only C++ has an operator, so the header is C++'s.
            self.cpp = true;
        }
    }

    /// A class's public `static constexpr` and `static const` data members of a number,
    /// `bool` or enum type, with the value libclang folds them to. A static member that is
    /// not constant is a global variable, and is left out with the reason (spec §15.2).
    unsafe fn collect_consts(&mut self, c: CXCursor, owner: &str) -> Vec<StaticConst> {
        let mut out = Vec::new();
        for v in children(c) {
            if clang_getCursorKind(v) != CXCursor_VarDecl
                || clang_getCXXAccessSpecifier(v) != CX_CXXPublic
            {
                continue;
            }
            let Some(vloc) = self.place(v) else { continue };
            let name = string(clang_getCursorSpelling(v));
            let full = format!("{owner}::{name}");
            let t = clang_getCursorType(v);
            if !read_only(t) {
                self.skip(
                    full,
                    vloc,
                    "a static data member that is not constant; a class's variables are not \
                     imported, a namespace's are (spec §15.2)",
                );
                continue;
            }
            let Some((ty, value)) = self.constant(v) else {
                self.skip(
                    full,
                    vloc,
                    "a static constant whose value is not a number, `bool` or enumerator \
                     the import can read",
                );
                continue;
            };
            out.push(StaticConst { name, loc: vloc, ty, value, docs: doc_comment(v) });
        }
        out
    }

    /// A `const` variable's type and value, when its type is a number, `bool` or enum and
    /// libclang can evaluate it: what a class's `static constexpr` member and a namespace's
    /// `constexpr` both become (spec §15.2).
    unsafe fn constant(&mut self, v: CXCursor) -> Option<(CType, ConstValue)> {
        let t = clang_getCursorType(v);
        let canonical = clang_getCanonicalType(t).kind;
        let scalar = matches!(canonical, CXType_Bool | CXType_Enum)
            || (CXType_Char_U..=CXType_LongDouble).contains(&canonical);
        if !scalar {
            return None;
        }
        let ty = self.map_type(t);
        if ty.is_blocked() {
            return None;
        }
        Some((ty, evaluate(v)?))
    }

    /// A variable at a namespace's or the file's scope (T-0359, T-0364). A constant whose
    /// value the import can read is a Dazzle `const` of its declared type, `pr::LIMIT`; any
    /// other constant is left out with its reason, since a `static` may be written. A global
    /// variable is a Dazzle `static` of its type, `pr::counter`, when its type crosses. One a
    /// header keeps to itself, `static int n;`, is its own business and is passed over.
    unsafe fn variable(&mut self, c: CXCursor, loc: Loc) {
        let name = string(clang_getCursorSpelling(c));
        let t = clang_getCursorType(c);
        let constant = read_only(t);
        if constant {
            if let Some((ty, value)) = self.constant(c) {
                // `extern const int N;` and then `const int N = 4;`: one constant.
                if self.claim(&name) {
                    let kind = DeclKind::Const { value, from_macro: false, ty: Some(ty) };
                    self.push_at(c, name, loc, kind);
                }
                return;
            }
        }
        // A C++ constant at a namespace's scope is internal too, and is still the header's
        // offer: only a variable is passed over for it.
        if (!constant && clang_getCursorLinkage(c) != CXLinkage_External)
            || self.skipped.iter().any(|s| s.name == name && s.scope == self.ns)
        {
            return;
        }
        if constant {
            let reason =
                "a constant whose value is not a number, `bool` or enumerator the import can read";
            return self.skip(name, loc, reason);
        }
        let ty = self.map_type(t);
        let refusal = match &ty {
            // A static is a place of its own; a reference is another's.
            CType::Ref { .. } => Some(format!("its type is `{}`, a reference", spelling(t))),
            _ => refused(&ty, Place::Field),
        };
        if let Some(reason) = refusal {
            let help = (matches!(ty, CType::Std(_)) || ty.is_view()).then(|| {
                "reach it through functions of your own that read and write it, in a C++ file \
                 the recipe's `sources` build, declared in a header the recipe imports (spec \
                 §15.6)"
                    .to_owned()
            });
            return self.skip_with(name, loc, reason, help);
        }
        // `extern int counter;` and then `int counter = 0;`: one variable.
        if self.claim(&name) {
            self.push_at(c, name, loc, DeclKind::Static { ty });
        }
    }

    /// One function's parameters, or `None` when any of them is a type Dazzle cannot name —
    /// which takes the whole function out of the import, with the reason recorded.
    unsafe fn parameters(&mut self, c: CXCursor, what: &str, loc: Loc) -> Option<Vec<Param>> {
        let mut params = Vec::new();
        let count = clang_Cursor_getNumArguments(c).max(0) as usize;
        let nonnull = nonnull_params(c, count);
        for i in 0..count as c_uint {
            let p = clang_Cursor_getArgument(c, i);
            let mut pname = string(clang_getCursorSpelling(p));
            if pname.is_empty() {
                pname = format!("arg{i}");
            }
            let param_ty = clang_getCursorType(p);
            let array = self.array_parameter(param_ty);
            let (ty, c_cast) = match array {
                Some(found) => found,
                None => {
                    let cast = self.mismatched_spelling(param_ty);
                    (self.map_type(param_ty), cast.or_else(|| self.mismatched_reference(param_ty)))
                }
            };
            if let Some(reason) = refused(&ty, Place::Param(&pname)) {
                let help = matches!(ty, CType::Std(_)).then(|| self.shim_help(c));
                self.skip_with(what.to_owned(), loc, reason, help);
                return None;
            }
            // A default argument is an expression below the parameter; its type is not
            // (spec §15.2). Nor is an array's length, `float rgb[3]`, which is an expression
            // below it too, one for each dimension written.
            let exprs = children(p)
                .into_iter()
                .filter(|e| clang_isExpression(clang_getCursorKind(*e)) != 0)
                .count();
            let has_default = exprs > lengths_written(param_ty);
            let nonnull = matches!(ty, CType::Ptr { .. } | CType::CStr)
                && (nonnull[i as usize] || nonnull_param(p));
            params.push(Param { name: pname, ty, c_cast, has_default, nonnull });
        }
        Some(params)
    }

    /// `float col[3]` as a parameter: C++ passes a pointer to the first element, which the
    /// header says is the first of three. Dazzle takes the whole array by reference,
    /// `&mut [3]f32` (`&[3]f32` for `const float[3]`), so the length is checked where the
    /// argument is made, and the call casts it to the element pointer C++ expects
    /// (spec §15.2). `float v[]` says no length and stays a pointer.
    unsafe fn array_parameter(&self, t: CXType) -> Option<(CType, Option<String>)> {
        let t = match t.kind {
            CXType_ConstantArray => t,
            _ => {
                let c = clang_getCanonicalType(t);
                if c.kind != CXType_ConstantArray {
                    return None;
                }
                c
            }
        };
        let elem = clang_getArrayElementType(t);
        let mutable = !read_only(t);
        let ty = match self.map_type(t) {
            CType::Unsupported(w) => CType::Unsupported(w),
            array => CType::Ref { mutable, referent: Box::new(array) },
        };
        Some((ty, Some(pointer_to(elem))))
    }

    /// One record's members. An anonymous `union { … };` or `struct { … };` written inside
    /// it has no name of its own, and C makes what it holds a member of the enclosing
    /// struct — `event.key` — so its members are collected here too (spec §15.2).
    ///
    /// `owner_cpp` is how C++ spells the owner, which a field of an unnamed struct type
    /// needs to name that type (see [`Walker::unnamed_field_type`]).
    unsafe fn collect_fields(
        &mut self,
        c: CXCursor,
        owner: &str,
        owner_cpp: Option<&str>,
        out: &mut Vec<Field>,
    ) {
        for f in children(c) {
            match clang_getCursorKind(f) {
                CXCursor_FieldDecl => {}
                CXCursor_StructDecl | CXCursor_UnionDecl
                    if clang_Cursor_isAnonymousRecordDecl(f) != 0 =>
                {
                    self.collect_fields(f, owner, owner_cpp, out);
                    continue;
                }
                _ => continue,
            }
            if let Some(owner_cpp) = owner_cpp {
                self.unnamed_field_type(f, owner, owner_cpp);
            }
            // A private or protected C++ member is not Dazzle's to name. It stays in the
            // type — the layout is the header's, since Dazzle never redeclares it — so it
            // is opaque padding exactly as §15.2 says. A C struct's members come through
            // this as public, which is what they are.
            if matches!(clang_getCXXAccessSpecifier(f), CX_CXXPrivate | CX_CXXProtected) {
                continue;
            }
            let fname = string(clang_getCursorSpelling(f));
            // `unsigned : 3;` is room between two bit-fields, and no field.
            if fname.is_empty() && clang_Cursor_isBitField(f) != 0 {
                continue;
            }
            let Some(floc) = self.place(f) else { continue };
            // A field Dazzle cannot name is left out, not the struct: it is still there in
            // C++, zeroed with the rest, so the layout stays C's own (spec §15.2).
            let bitfield = clang_Cursor_isBitField(f) != 0;
            let width = if bitfield { clang_getFieldDeclBitWidth(f).max(0) as u32 } else { 0 };
            let fty = clang_getCanonicalType(clang_getCursorType(f));
            // A reference member is bound once, by a constructor, and is no object of its
            // own: as a field it would be a pointer Dazzle could write and C++ never reseats,
            // and its bytes are not the referent's size, which is what libclang gives as its
            // size. It stays in the class as bytes, as a private member does, and the class
            // is made only by a constructor (T-0376).
            if matches!(fty.kind, CXType_LValueReference | CXType_RValueReference) {
                self.skip_with(
                    format!("{owner}.{fname}"),
                    floc,
                    "a reference member is bound by a constructor, and is not a field to read \
                     or write"
                        .to_owned(),
                    Some(
                        "read it through a method of the class, or a function of your own in a \
                         C++ file the recipe's `sources` build (spec §15.6)"
                            .to_owned(),
                    ),
                );
                continue;
            }
            // A class kept on the heap is a box in C, a pointer to the object: a member that
            // holds one in place, or points at one, holds the object where Dazzle would read
            // a box (T-0377).
            if self.reaches_box(fty) {
                self.skip_with(
                    format!("{owner}.{fname}"),
                    floc,
                    "it holds or points to a C++ class Dazzle keeps on the heap, which C reaches \
                     only through a box (spec §15.6)"
                        .to_owned(),
                    Some(
                        "reach it through a method of the class, or functions of your own that \
                         read and write it, in a C++ file the recipe's `sources` build \
                         (spec §15.6)"
                            .to_owned(),
                    ),
                );
                continue;
            }
            let read_only = read_only(fty);
            match self.map_type(clang_getCursorType(f)) {
                ty if refused(&ty, Place::Field).is_some() => {
                    let reason = refused(&ty, Place::Field).unwrap_or_default();
                    // A field is reached through functions of the program's own, one that
                    // reads it and one that writes it.
                    let help = (matches!(ty, CType::Std(_)) || ty.is_view()).then(|| {
                        "reach it through functions of your own that read and write it, in \
                         a C++ file the recipe's `sources` build, declared in a header the \
                         recipe imports (spec §15.6)"
                            .to_owned()
                    });
                    self.skip_with(format!("{owner}.{fname}"), floc, reason, help)
                }
                ty => out.push(Field {
                    name: fname,
                    ty,
                    loc: floc,
                    docs: doc_comment(f),
                    bitfield,
                    width,
                    read_only,
                    // A number under another C type than Dazzle has for it, `char`, is the same
                    // value, and its address another pointer (T-0970). A bit-field has none.
                    c_cast: self
                        .mismatched_spelling(fty)
                        .or_else(|| (!bitfield && mismatched(fty)).then(|| spelling(fty))),
                    c_name: None,
                }),
            }
        }
    }

    /// A field declared with a struct that has no name — `struct { ma_format format; … }
    /// playback;` — would otherwise be left out, and with it the only way to set what it
    /// holds. The struct is imported under the owner's name and the field's,
    /// `ma_device_config_playback`, which C++ spells
    /// `decltype(::ma_device_config::playback)`, so the field maps like any other (spec
    /// §15.2). A struct nested in one of these is reached the same way, one level down.
    unsafe fn unnamed_field_type(&mut self, f: CXCursor, owner: &str, owner_cpp: &str) {
        let decl = clang_getTypeDeclaration(clang_getCanonicalType(clang_getCursorType(f)));
        if !matches!(clang_getCursorKind(decl), CXCursor_StructDecl | CXCursor_UnionDecl)
            || !is_anonymous(decl)
            || clang_isCursorDefinition(decl) == 0
        {
            return;
        }
        let Some(key) = position(decl) else { return };
        if self.anon_names.contains_key(&key) {
            return; // named by a typedef, or already imported through another field
        }
        let Some(loc) = self.place(f) else { return };
        let fname = string(clang_getCursorSpelling(f));
        let name = format!("{owner}_{fname}");
        if !self.claim(&name) {
            return;
        }
        let cpp = format!("decltype({owner_cpp}::{fname})");
        self.anon_names.insert(key.clone(), name.clone());
        self.anon_fields.insert(key, cpp.clone());
        let mut fields = Vec::new();
        self.collect_fields(decl, &name, Some(&cpp), &mut fields);
        let is_union = clang_getCursorKind(decl) == CXCursor_UnionDecl;
        let kind = DeclKind::Struct {
            fields,
            opaque: false,
            is_union,
            methods: Vec::new(),
            move_only: false,
            consts: Vec::new(),
            bases: Vec::new(),
            type_params: 0,
        };
        if let Some(layout) = self.layout(decl, clang_getCanonicalType(clang_getCursorType(f))) {
            self.layouts.insert(cpp.clone(), layout);
        }
        self.pending_docs = doc_comment(f);
        self.push_cpp(name, cpp, self.ns.clone(), loc, kind);
    }

    unsafe fn enumeration(&mut self, c: CXCursor, loc: Loc) {
        if clang_isCursorDefinition(c) == 0 {
            return;
        }
        // `enum { MAX = 4 };` names no type, and is there for its enumerators (T-0956).
        let name = self.decl_name(c);
        if name.as_ref().is_some_and(|name| !self.claim(name)) {
            return;
        }
        let backing = match self.map_type(clang_getEnumDeclIntegerType(c)) {
            CType::Int(i) => i,
            _ => CInt { bits: 32, signed: true, varies: false },
        };
        let scoped = clang_EnumDecl_isScoped(c) != 0;
        let mut variants = Vec::new();
        for v in children(c) {
            if clang_getCursorKind(v) != CXCursor_EnumConstantDecl {
                continue;
            }
            let Some(vloc) = self.place(v) else { continue };
            let value = if backing.signed {
                i128::from(clang_getEnumConstantDeclValue(v))
            } else {
                i128::from(clang_getEnumConstantDeclUnsignedValue(v))
            };
            variants.push(Enumerator {
                name: string(clang_getCursorSpelling(v)),
                value,
                loc: vloc,
            });
        }
        // C code uses an unscoped enum's enumerators as plain integers — raylib's
        // `IsKeyDown(int key)` takes a `KEY_A` — so each is also a constant of its own
        // (spec §15.2). An `enum class` keeps them behind its name.
        if !scoped {
            for v in &variants {
                if self.claim(&v.name) {
                    let value = ConstValue::Int(v.value);
                    let kind = DeclKind::Const { value, from_macro: false, ty: None };
                    self.push(v.name.clone(), v.loc, kind);
                }
            }
        }
        if let Some(name) = name {
            let loc = Loc { end: loc.start + name.len() as u32, ..loc };
            self.push_at(c, name, loc, DeclKind::Enum { scoped, backing, variants });
        }
    }

    /// A typedef naming a struct or enum under a second name becomes an alias. One naming
    /// anything else needs no symbol: every use of it is mapped through to the type itself.
    unsafe fn typedef(&mut self, c: CXCursor, loc: Loc) {
        let name = string(clang_getCursorSpelling(c));
        let under = clang_getCanonicalType(clang_getTypedefDeclUnderlyingType(c));
        // `typedef void (*GLADloadfunc)(const char*)`: the `fn` type it names (T-0094), its
        // parameters as written, so one taking a `va_list` is left out (T-0709).
        if under.kind == CXType_Pointer {
            if let ty @ CType::Fn { .. } = self.map_type(clang_getTypedefDeclUnderlyingType(c)) {
                if self.claim(&name) {
                    self.push_at(c, name, loc, DeclKind::FnType { ty });
                }
            }
            return;
        }
        let decl = clang_getTypeDeclaration(under);
        if !matches!(
            clang_getCursorKind(decl),
            CXCursor_StructDecl | CXCursor_EnumDecl | CXCursor_ClassDecl | CXCursor_UnionDecl
        ) {
            return;
        }
        let Some(target) = self.cpp_path(decl) else { return };
        if target == self.qualified(&name) || !self.claim(&name) {
            return;
        }
        self.push_at(c, name, loc, DeclKind::Alias { target });
    }

    unsafe fn macro_def(&mut self, tu: CXTranslationUnit, c: CXCursor, loc: Loc) {
        if clang_Cursor_isMacroFunctionLike(c) != 0 {
            return;
        }
        let name = string(clang_getCursorSpelling(c));
        let tokens = tokens(tu, clang_getCursorExtent(c));
        // The first token is the macro's own name; an empty body is an include guard.
        let body: Vec<&str> = tokens.iter().skip(1).map(String::as_str).collect();
        if body.is_empty() {
            return;
        }
        match number(&body) {
            Some(value) if self.claim(&name) => {
                self.push_at(c, name, loc, DeclKind::Const { value, from_macro: true, ty: None })
            }
            Some(_) => {}
            // Not a number: a second parse decides whether it is anything else Dazzle can
            // name, and records the skip if it is not.
            None => {
                let body = body.into_iter().map(str::to_owned).collect();
                self.macro_candidates.push((name, loc, body));
            }
        }
    }

    /// The C spelling of a pointer whose pointee Dazzle spells as a different C++ type:
    /// `char *` against `int8_t *`, `long *` against `int32_t *`. Only these need a cast at
    /// the boundary; `int *`, `float *` and a struct's are already the same type (§15.2). A
    /// pointer to one is mismatched too, `char **` against `int8_t **`: raygui's
    /// `GuiListViewEx` takes its entries so, and GCC refuses the call.
    unsafe fn mismatched_spelling(&self, t: CXType) -> Option<String> {
        // Through a typedef, `LoadFileTextCallback`, whose name is then what the cast spells.
        let canonical = clang_getCanonicalType(t);
        if canonical.kind != CXType_Pointer {
            return None;
        }
        let pointee = clang_getPointeeType(canonical);
        if clang_getCanonicalType(pointee).kind == CXType_Pointer
            && self.mismatched_spelling(clang_getCanonicalType(pointee)).is_some()
        {
            return Some(spelling(t));
        }
        // A function pointer whose result or parameters are such a pointer: a Dazzle function
        // given for it has the signature in Dazzle's types, which C counts another function
        // type, as raylib's `char *(*)(const char *)` is to `int8_t *(*)(const char *)` (T-0702).
        let signature = clang_getCanonicalType(pointee);
        if signature.kind == CXType_FunctionProto {
            let params = clang_getNumArgTypes(signature).max(0) as c_uint;
            if self.mismatched_spelling(clang_getResultType(signature)).is_some()
                || (0..params)
                    .any(|i| self.mismatched_spelling(clang_getArgType(signature, i)).is_some())
            {
                return Some(spelling(t));
            }
        }
        // `float (*m)[4]`: Dazzle's array is a struct in C, whose pointer is another (T-0955).
        if signature.kind == CXType_ConstantArray {
            return Some(spelling(t));
        }
        // `const char *` is `cstr`, which is that type already.
        if clang_isConstQualifiedType(pointee) != 0
            && matches!(clang_getCanonicalType(pointee).kind, CXType_Char_S | CXType_Char_U)
        {
            return None;
        }
        mismatched(pointee).then(|| spelling(t))
    }

    /// A reference whose referent is another C++ type than the one Dazzle has for it, spelled
    /// as the header spells it: `long &`, or `int (&)[4]`, since an array is a struct in C
    /// (T-0981).
    unsafe fn mismatched_reference(&self, t: CXType) -> Option<String> {
        let canonical = clang_getCanonicalType(t);
        if canonical.kind != CXType_LValueReference {
            return None;
        }
        let referent = clang_getCanonicalType(clang_getPointeeType(canonical));
        (referent.kind == CXType_ConstantArray
            || mismatched(referent)
            || self.mismatched_spelling(referent).is_some())
        .then(|| spelling(t))
    }

    /// `signature` is the function type a pointer points at; `whole` is the pointer, whose
    /// spelling names the type if any part of it cannot be mapped.
    unsafe fn function_pointer(&self, signature: CXType, whole: CXType) -> CType {
        if clang_isFunctionTypeVariadic(signature) != 0 {
            return CType::Unsupported(spelling(whole));
        }
        // A callback's parameters are values a C function pointer passes, which a view or
        // a standard library type is not (D-0147).
        let crosses = |ty: &CType| !ty.is_blocked() && !ty.is_view();
        let mut params = Vec::new();
        let canonical = clang_getCanonicalType(signature);
        for i in 0..clang_getNumArgTypes(signature).max(0) as c_uint {
            // A parameter is read as written, a `size_t` or a `va_list` by its name (T-0709),
            // but one written as an array, `char *argv[]`, is the pointer C makes of it,
            // which only the canonical signature has. A `va_list` is an array on x86-64
            // Linux, `__va_list_tag[1]`, so it is known by its name first.
            let written = clang_getArgType(signature, i);
            let as_written = self.map_type(written);
            let va_list = matches!(&as_written, CType::Unsupported(r) if r == "va_list");
            let mapped = match clang_getCanonicalType(written).kind {
                CXType_ConstantArray | CXType_IncompleteArray | CXType_VariableArray
                    if !va_list =>
                {
                    self.map_type(clang_getArgType(canonical, i))
                }
                _ => as_written,
            };
            match mapped {
                ty if crosses(&ty) => params.push(ty),
                _ => return CType::Unsupported(spelling(whole)),
            }
        }
        match self.map_type(clang_getResultType(signature)) {
            ret if crosses(&ret) => CType::Fn { params, ret: Box::new(ret) },
            _ => CType::Unsupported(spelling(whole)),
        }
    }

    /// A type of C++'s standard library as D-0147 lets it cross: `std::string_view` as
    /// [`CType::StrView`], a `std::span` of a type that crosses as [`CType::Span`], and any
    /// other as [`CType::Std`], named as the header wrote it. `None` for any other type.
    unsafe fn standard(&self, t: CXType) -> Option<CType> {
        let canonical = clang_getCanonicalType(t);
        if canonical.kind != CXType_Record {
            return None;
        }
        let decl = clang_getTypeDeclaration(canonical);
        if !in_std(decl) {
            return None;
        }
        let arg = |i: c_uint| clang_Type_getTemplateArgumentAsType(canonical, i);
        match string(clang_getCursorSpelling(decl)).as_str() {
            "basic_string_view"
                if matches!(clang_getCanonicalType(arg(0)).kind, CXType_Char_S | CXType_Char_U) =>
            {
                return Some(CType::StrView);
            }
            "span" => {
                let elem_t = arg(0);
                let elem = self.map_type(elem_t);
                // What a slice holds: a number, a `bool`, or a struct or enum the import has.
                if matches!(
                    elem,
                    CType::Bool
                        | CType::Int(_)
                        | CType::Size { .. }
                        | CType::Float { .. }
                        | CType::Named(_)
                ) {
                    let mutable = clang_isConstQualifiedType(elem_t) == 0;
                    return Some(CType::Span { mutable, elem: Box::new(elem) });
                }
            }
            _ => {}
        }
        Some(CType::Std(written(t)))
    }

    /// `t`, a standard library template's instance, as the handle D-0150 names it: the
    /// template's path and the arguments the header wrote, `std::vector<int>` as
    /// `::std::vector` of `int`. libclang gives the written arguments of the type as the
    /// header spells it, typedefs included, and the canonical type's would add the
    /// defaults, `std::allocator<int>`. `None` where an argument is not a type or is one
    /// Dazzle cannot name, or the template is a class's member.
    unsafe fn std_instance(&self, t: CXType) -> Option<CType> {
        let canonical = clang_getCanonicalType(t);
        if canonical.kind != CXType_Record {
            return None;
        }
        let decl = clang_getTypeDeclaration(canonical);
        if !in_std(decl) {
            return None;
        }
        let template = std_template_path(clang_getSpecializedCursorTemplate(decl))?;
        let n = clang_Type_getNumTemplateArguments(t);
        if n <= 0 {
            return None;
        }
        let mut args = Vec::new();
        for i in 0..n as c_uint {
            let a = clang_Type_getTemplateArgumentAsType(t, i);
            if a.kind == CXType_Invalid {
                return None;
            }
            args.push(self.std_arg(a)?);
        }
        // `const std::vector<int>` behind a pointer is the same instance: the pointer says
        // whether it is read only.
        let mut cpp = spelling(canonical);
        while let Some(rest) = cpp.strip_prefix("const ").or_else(|| cpp.strip_prefix("volatile "))
        {
            cpp = rest.to_owned();
        }
        Some(CType::Instance { template, args, cpp })
    }

    /// A standard library instance's argument as Dazzle writes it: a number, `bool`, an
    /// enum or a class the import has, a pointer, or another standard library type, which
    /// is named as a handle is (D-0150).
    unsafe fn std_arg(&self, a: CXType) -> Option<CType> {
        let canonical = clang_getCanonicalType(a);
        if canonical.kind == CXType_Record && in_std(clang_getTypeDeclaration(canonical)) {
            let x = written(a);
            if plain_std_name(&x) {
                return Some(CType::Named(format!("::{x}")));
            }
            return self.std_instance(a);
        }
        match self.map_type(a) {
            CType::Ptr { pointee, .. } if matches!(*pointee, CType::Fn { .. }) => None,
            t @ (CType::Bool
            | CType::Int(_)
            | CType::Size { .. }
            | CType::Float { .. }
            | CType::CStr
            | CType::Named(_)
            | CType::Ptr { .. }) => Some(t),
            _ => None,
        }
    }

    /// A C++ class implementing `c`'s virtual functions, its bases' too, each forwarding to
    /// a function pointer that takes the object's `self` first: what a program writes to
    /// give a C++ library its own listener, since a Dazzle struct does not inherit a C++
    /// class (D-0148). `None` for a class with no virtual function but its destructor.
    unsafe fn forwarder(&self, c: CXCursor, cpp: &str) -> Option<String> {
        let mut virtuals = Vec::new();
        collect_virtuals(c, &mut virtuals, &mut HashSet::new(), 0);
        if virtuals.is_empty() {
            return None;
        }
        let class = cpp.trim_start_matches("::");
        let short = class.rsplit("::").next().unwrap_or(class);
        let mut out = format!(
            "class Dz{short} final : public {class} {{\npublic:\n    void* state = nullptr;\n"
        );
        for v in &virtuals {
            let params: String = v.params.iter().map(|(t, _)| format!(", {t}")).collect();
            let _ = writeln!(out, "    {} (*{}_fn)(void* state{params}) = nullptr;", v.ret, v.name);
        }
        for v in &virtuals {
            let params: Vec<String> = v.params.iter().map(|(t, n)| format!("{t} {n}")).collect();
            let args: String = v.params.iter().map(|(_, n)| format!(", {n}")).collect();
            let _ = writeln!(
                out,
                "    {} {}({}){} override {{ return {}_fn(state{args}); }}",
                v.ret,
                v.name,
                params.join(", "),
                if v.read_only { " const" } else { "" },
                v.name,
            );
        }
        out.push_str("};");
        Some(out)
    }

    /// The help of a function, method or constructor left out because of a standard library
    /// type: a shim to put in front of it, declared with what crosses (D-0147, spec §15.6).
    /// A string goes in as a `std::string_view` and comes back as a handle with its text
    /// beside it; a vector goes in as a `std::span` and comes back as a handle of the shim's
    /// own with its count and elements; a `std::unique_ptr` comes back as what it owned.
    /// Something to start from: the conversion, and its copy, are the program's to write.
    unsafe fn shim_help(&self, c: CXCursor) -> String {
        let kind = clang_getCursorKind(c);
        let name = string(clang_getCursorSpelling(c));
        // The class by its namespaces, since the shim is in a namespace of its own.
        let parent = clang_getCursorSemanticParent(c);
        let class = || {
            let cpp = self.cpp_path(parent).unwrap_or_default();
            cpp.trim_start_matches("::").to_owned()
        };
        let (mut before, mut after) = (Vec::new(), Vec::new());
        let mut params = Vec::new();
        // A member function takes the object it is called on, as a pointer.
        if kind == CXCursor_CXXMethod && clang_CXXMethod_isStatic(c) == 0 {
            let read_only = if clang_CXXMethod_isConst(c) != 0 { "const " } else { "" };
            params.push(format!("{read_only}{}* self", class()));
        }
        for i in 0..clang_Cursor_getNumArguments(c).max(0) as c_uint {
            let p = clang_Cursor_getArgument(c, i);
            let mut pname = string(clang_getCursorSpelling(p));
            if pname.is_empty() {
                pname = format!("arg{i}");
            }
            params.push(format!("{} {pname}", self.shim_param(clang_getCursorType(p))));
        }
        let (ret, shim) = if kind == CXCursor_Constructor {
            let short = string(clang_getCursorSpelling(parent)).to_ascii_lowercase();
            (class(), format!("make_{short}"))
        } else {
            let ret = clang_getCursorResultType(c);
            (self.shim_result(ret, &name, &mut before, &mut after), name)
        };
        let mut out = String::from(
            "put a function of your own in front of it, in a C++ file the recipe's `sources` \
             build, declared in a header the recipe imports (spec §15.6); to start from:\n    \
             namespace shim {",
        );
        let declaration = format!("{ret} {shim}({});", params.join(", "));
        for line in before.iter().chain(std::iter::once(&declaration)).chain(&after) {
            out.push_str("\n    ");
            out.push_str(line);
        }
        out.push_str("\n    }");
        out
    }

    /// A shim's parameter for a C++ one of type `t`: a standard library string as a
    /// `std::string_view`, a vector as a `std::span`, any other standard library type by
    /// pointer, and the rest as it is.
    unsafe fn shim_param(&self, t: CXType) -> String {
        let (inner, read_only) = match t.kind {
            CXType_LValueReference => {
                let r = clang_getPointeeType(t);
                (r, clang_isConstQualifiedType(r) != 0)
            }
            CXType_RValueReference => (clang_getPointeeType(t), true),
            // By value: the callee's own copy, which the caller only reads from.
            _ => (t, true),
        };
        let canonical = clang_getCanonicalType(inner);
        let decl = clang_getTypeDeclaration(canonical);
        if canonical.kind != CXType_Record || !in_std(decl) {
            return shim_spelling(t);
        }
        let arg = written_arg(canonical, 0);
        match string(clang_getCursorSpelling(decl)).as_str() {
            "basic_string" | "basic_string_view" => "std::string_view".to_owned(),
            "vector" | "span" | "array" if read_only => format!("std::span<const {arg}>"),
            "vector" | "span" | "array" => format!("std::span<{arg}>"),
            _ => format!("{}{}*", if read_only { "const " } else { "" }, written(inner)),
        }
    }

    /// A shim's result for a C++ function `name` returning `t`, with the functions that go
    /// with it: a string as a `std::string*` with its text and its `destroy`, a vector or a
    /// span as a handle of the shim's own with its count and elements, a `std::unique_ptr`
    /// as what it owns, and anything else of the standard library as a handle of the shim's.
    unsafe fn shim_result(
        &self,
        t: CXType,
        name: &str,
        before: &mut Vec<String>,
        after: &mut Vec<String>,
    ) -> String {
        let (inner, by_ref) = match t.kind {
            CXType_LValueReference | CXType_RValueReference => (clang_getPointeeType(t), true),
            _ => (t, false),
        };
        let canonical = clang_getCanonicalType(inner);
        let decl = clang_getTypeDeclaration(canonical);
        if canonical.kind != CXType_Record || !in_std(decl) {
            return shim_spelling(t);
        }
        // A reference into something C++ keeps: the pointer to it, a handle.
        if by_ref && plain_std_name(&written(inner)) {
            let read_only = clang_isConstQualifiedType(inner) != 0;
            if string(clang_getCursorSpelling(decl)) == "basic_string" {
                after.push("const char* c_str(const std::string* s);".to_owned());
            }
            return format!("{}{}*", if read_only { "const " } else { "" }, written(inner));
        }
        let arg = written_arg(canonical, 0);
        match string(clang_getCursorSpelling(decl)).as_str() {
            "basic_string" | "basic_string_view" => {
                after.push("const char* c_str(const std::string* s);".to_owned());
                after.push("void destroy(std::string* s);".to_owned());
                "std::string*".to_owned()
            }
            "vector" | "span" | "array" => {
                let list = format!("{}List", capitalised(name));
                before.push(format!("struct {list};"));
                after.push(format!("size_t count(const {list}* list);"));
                after.push(format!("const {arg}* at(const {list}* list, size_t i);"));
                after.push(format!("void destroy({list}* list);"));
                format!("{list}*")
            }
            "unique_ptr" => {
                after.push(format!("void destroy({arg}* p);"));
                format!("{arg}*")
            }
            _ => {
                let handle = format!("{}Result", capitalised(name));
                before.push(format!("struct {handle};"));
                after.push(format!("void destroy({handle}* p);"));
                format!("{handle}*")
            }
        }
    }

    unsafe fn map_type(&self, t: CXType) -> CType {
        // Inside a template being instantiated, a parameter is whatever it was bound to:
        // `T` reached through `Pair<int>` is `int` (spec §15.4). Pointers and arrays get
        // here by recursion, so binding the leaf is enough for `T`, `T*` and `T[4]` alike.
        if !self.template_args.is_empty() {
            if let Some(arg) = self.template_args.get(&spelling(t)) {
                return self.map_type(*arg);
            }
        }
        // C++'s standard library (D-0147), taken before a typedef is seen through, so a
        // reason names the `std::string` the header wrote and not what it stands for.
        if let Some(std) = self.standard(t) {
            return std;
        }
        // A template's instance, `Pair<int>`, by the spelling `instantiate` gives the one
        // `[cpp.instantiate]` names: both canonical, so default arguments are written out
        // in each. Without that entry, `drop_dangling` takes what uses it away.
        if matches!(t.kind, CXType_Record | CXType_Unexposed) {
            let canonical = clang_getCanonicalType(t);
            if canonical.kind == CXType_Record && clang_Type_getNumTemplateArguments(canonical) > 0
            {
                return CType::Named(format!("::{}", spelling(canonical).trim_start_matches("::")));
            }
        }
        match t.kind {
            CXType_Elaborated => return self.map_type(clang_Type_getNamedType(t)),
            // Two sugars libclang does not expose. A typedef reached through a
            // using-declaration, as MSVC's `<cstddef>` gives `std::size_t` (`using
            // ::size_t;`), is a `UsingType`: its spelling still names it, where the canonical
            // type would make `size_t` a `u64` on Windows alone. A function template's
            // instance has its parameters as the template wrote them, `T` substituted by
            // `int`: the type they stand for is the canonical one (T-0361).
            CXType_Unexposed => {
                let spelled = spelling(t);
                let name = spelled.rsplit("::").next().unwrap_or_default();
                if let Some(size) = size_type(name.rsplit(' ').next().unwrap_or_default()) {
                    return size;
                }
                if clang_getCanonicalType(t).kind != CXType_Unexposed {
                    return self.map_type(clang_getCanonicalType(t));
                }
            }
            CXType_Typedef => {
                let name = string(clang_getCursorSpelling(clang_getTypeDeclaration(t)));
                // A `va_list` form is left out (D-0111): Dazzle cannot make one. Taken by its
                // name, since what it stands for differs: GCC's `__va_list_tag[1]` on x86-64
                // Linux, a `char *` on Apple's arm64 and with MSVC, which would import it as
                // a pointer any program could pass (T-0708).
                if matches!(
                    name.as_str(),
                    "va_list" | "__builtin_va_list" | "__gnuc_va_list" | "__darwin_va_list"
                ) {
                    return CType::Unsupported("va_list".to_owned());
                }
                // A callback type is mapped as it is written, so its parameters keep their
                // typedefs' names, a `va_list` among them, which its canonical type has lost
                // (T-0709).
                let canonical = clang_getCanonicalType(t);
                if canonical.kind == CXType_Pointer
                    && matches!(
                        clang_getCanonicalType(clang_getPointeeType(canonical)).kind,
                        CXType_FunctionProto | CXType_FunctionNoProto
                    )
                {
                    let written = clang_getTypedefDeclUnderlyingType(clang_getTypeDeclaration(t));
                    if written.kind != CXType_Invalid {
                        return self.map_type(written);
                    }
                }
                // A typedef of a typedef, `typedef size_t cgltf_size;`: its own name says
                // nothing, the one it names may, `size_t` or `int64_t` (T-0715).
                if size_type(&name).is_none() && !fixed_width(&name) {
                    let named = clang_getTypedefDeclUnderlyingType(clang_getTypeDeclaration(t));
                    let peeled = match named.kind {
                        CXType_Elaborated => clang_Type_getNamedType(named),
                        _ => named,
                    };
                    if peeled.kind == CXType_Typedef {
                        return self.map_type(peeled);
                    }
                }
                let mapped = size_type(&name).unwrap_or_else(|| self.map_type(canonical));
                // `int64_t` is a `long` on Linux, and 64 bits everywhere: its name fixes it.
                return match mapped {
                    CType::Int(int) if fixed_width(&name) => {
                        CType::Int(CInt { varies: false, ..int })
                    }
                    other => other,
                };
            }
            _ => {}
        }
        let varies = matches!(t.kind, CXType_Long | CXType_ULong);
        let int = |signed: bool| {
            CType::Int(CInt { bits: (clang_Type_getSizeOf(t) * 8) as u8, signed, varies })
        };
        match t.kind {
            CXType_Void => CType::Void,
            CXType_Bool => CType::Bool,
            CXType_Char_S | CXType_SChar | CXType_Short | CXType_Int | CXType_Long
            | CXType_LongLong => int(true),
            CXType_Char_U | CXType_UChar | CXType_UShort | CXType_UInt | CXType_ULong
            | CXType_ULongLong => int(false),
            CXType_Float => CType::Float { bits: 32 },
            CXType_Double => CType::Float { bits: 64 },
            CXType_Pointer => {
                let pointee = clang_getPointeeType(t);
                let mutable = !read_only(pointee);
                let canonical = clang_getCanonicalType(pointee);
                match canonical.kind {
                    CXType_Char_S | CXType_Char_U if !mutable => CType::CStr,
                    // `char *` and `long *`: Dazzle's `^mut i8` and `^mut i32` are the right
                    // types, but `int8_t` is `signed char` and `int32_t` is `int`, which are
                    // distinct C++ types that pointers do not convert between. The mapping
                    // stands and the crossing is cast — see `mismatched_spelling` (§15.2).
                    CXType_WChar => CType::Unsupported(spelling(t)),
                    // A callback: the pointer is the type, as it is in C (spec §15.2).
                    // Its parameters are read as written, through any parentheses or typedef
                    // the pointee is spelt with, so a `va_list` is seen as one (T-0709).
                    CXType_FunctionProto | CXType_FunctionNoProto => {
                        self.function_pointer(pointee, t)
                    }
                    _ => match self.map_type(pointee) {
                        // `std::string*`: a handle, which Dazzle holds and passes back and
                        // never looks inside (D-0147, §18.40), through the import's key,
                        // `lib::std::string`. A template's instance has no name Dazzle can
                        // write, so a pointer to one is left out.
                        CType::Std(x) if plain_std_name(&x) => CType::Ptr {
                            mutable,
                            pointee: Box::new(CType::Named(format!("::{x}"))),
                        },
                        // `std::vector<int>*`: a handle too, its type the template's with the
                        // arguments the header wrote, `^lib::std::vector<i32>` (D-0150).
                        CType::Std(_) => match self.std_instance(pointee) {
                            Some(instance) => CType::Ptr { mutable, pointee: Box::new(instance) },
                            None => CType::Unsupported(spelling(t)),
                        },
                        inner if inner.is_blocked() || inner.is_view() => {
                            CType::Unsupported(spelling(t))
                        }
                        inner => CType::Ptr { mutable, pointee: Box::new(inner) },
                    },
                }
            }
            // `const Vector3&` is a `&Vector3` and `Vector3&` a `&mut Vector3` (§15.2).
            // An rvalue reference is not a Dazzle type: `T&&` is C++'s way of spelling a
            // move, and §6.4 spells a move its own way, so it is left out.
            CXType_LValueReference => {
                let referent = clang_getPointeeType(t);
                let mutable = !read_only(referent);
                match self.map_type(referent) {
                    // A standard library type by reference is one by value (D-0147).
                    CType::Std(x) => CType::Std(x),
                    // `const std::string_view&` is the view; one C++ may write to is not.
                    view if view.is_view() && !mutable => view,
                    inner if inner.is_blocked() || inner.is_view() => {
                        CType::Unsupported(spelling(t))
                    }
                    inner => CType::Ref { mutable, referent: Box::new(inner) },
                }
            }
            CXType_RValueReference => match self.map_type(clang_getPointeeType(t)) {
                CType::Std(x) => CType::Std(x),
                _ => CType::Unsupported(spelling(t)),
            },
            // `float m[16]` in a struct. A parameter written as an array is a pointer in C,
            // and `array_parameter` takes it before it gets here (spec §15.2).
            CXType_ConstantArray => {
                let len = clang_getArraySize(t);
                let elem = self.map_type(clang_getArrayElementType(t));
                match (u64::try_from(len), elem) {
                    (Ok(len), elem) if !elem.is_blocked() && !elem.is_view() => {
                        CType::Array { len, elem: Box::new(elem) }
                    }
                    _ => CType::Unsupported(spelling(t)),
                }
            }
            CXType_Record | CXType_Enum => {
                let decl = clang_getTypeDeclaration(t);
                match self.cpp_path(decl) {
                    Some(n) => CType::Named(n),
                    None => CType::Unsupported(spelling(t)),
                }
            }
            _ => CType::Unsupported(spelling(t)),
        }
    }

    /// A type the header never shows — declared in a system header it includes, or nowhere
    /// at all — is a handle when every use of it is behind a pointer: `FILE *`, `HWND`.
    /// Imported as opaque, so the functions taking one keep working. Used by value its size
    /// is genuinely unknown, and `drop_dangling` takes those declarations away instead.
    fn adopt_handles(&mut self) {
        let known: HashSet<String> = self
            .decls
            .iter()
            .filter(|d| {
                matches!(
                    d.kind,
                    DeclKind::Struct { .. } | DeclKind::Enum { .. } | DeclKind::Alias { .. }
                )
            })
            .map(|d| d.cpp.clone())
            .collect();

        // Where each unknown name is used, and the declaration that first mentions it, so
        // the handle has somewhere in the header to point at.
        let (mut behind_pointer, mut by_value) = (Vec::new(), HashSet::new());
        fn scan(
            t: &CType,
            pointer: bool,
            at: Loc,
            known: &HashSet<String>,
            behind: &mut Vec<(String, Loc)>,
            value: &mut HashSet<String>,
        ) {
            match t {
                CType::Ptr { pointee, .. } => scan(pointee, true, at, known, behind, value),
                // A reference is a pointer for this purpose: a type only ever reached
                // through one is still a handle, never a value (spec §18.40).
                CType::Ref { referent, .. } => scan(referent, true, at, known, behind, value),
                CType::Array { elem, .. } => scan(elem, pointer, at, known, behind, value),
                // A callback's own parameters are values of their types, whatever the
                // pointer to the function is.
                CType::Fn { params, ret } => {
                    for p in params.iter().chain(std::iter::once(&**ret)) {
                        scan(p, false, at, known, behind, value);
                    }
                }
                CType::Named(n) if !known.contains(n) => {
                    if pointer {
                        behind.push((n.clone(), at));
                    } else {
                        value.insert(n.clone());
                    }
                }
                // An instance's arguments are named, never held: `std::string` in
                // `std::vector<std::string>*` is a handle as `std::string*` is (D-0150).
                CType::Instance { args, .. } => {
                    for a in args {
                        scan(a, true, at, known, behind, value);
                    }
                }
                _ => {}
            }
        }
        let walk =
            |t: &CType, at: Loc, behind: &mut Vec<(String, Loc)>, value: &mut HashSet<String>| {
                scan(t, false, at, &known, behind, value);
            };
        for d in &self.decls {
            match &d.kind {
                DeclKind::Fn { params, ret, .. } => {
                    for p in params {
                        walk(&p.ty, d.loc, &mut behind_pointer, &mut by_value);
                    }
                    walk(ret, d.loc, &mut behind_pointer, &mut by_value);
                }
                DeclKind::Struct { fields, methods, .. } => {
                    for f in fields {
                        walk(&f.ty, f.loc, &mut behind_pointer, &mut by_value);
                    }
                    for m in methods {
                        for p in &m.params {
                            walk(&p.ty, m.loc, &mut behind_pointer, &mut by_value);
                        }
                        walk(&m.ret, m.loc, &mut behind_pointer, &mut by_value);
                    }
                }
                _ => {}
            }
        }
        self.adopt_instances();

        for (cpp, loc) in behind_pointer {
            if cpp.contains('<') || by_value.contains(&cpp) || !self.seen.insert(cpp.clone()) {
                continue;
            }
            // The path is already qualified — it came from the type, not from the walk.
            let (scope, name) = split_path(&cpp);
            let kind = DeclKind::Struct {
                fields: Vec::new(),
                opaque: true,
                is_union: false,
                methods: Vec::new(),
                move_only: false,
                consts: Vec::new(),
                bases: Vec::new(),
                type_params: 0,
            };
            self.push_cpp(name, cpp, scope, loc, kind);
        }
    }

    /// A handle for each standard library template whose instances the header uses behind
    /// a pointer, `std::vector`, with as many parameters as they are written with (D-0150).
    /// Two instances that Dazzle would name alike, `std::vector<long>` and
    /// `std::vector<long long>` where both are `i64`, or one written with more arguments
    /// than another, cannot both be the type: the first met is, and what uses a later one
    /// is left out, saying why, by `drop_dangling`.
    fn adopt_instances(&mut self) {
        fn collect(t: &CType, at: Loc, out: &mut Vec<(String, Vec<CType>, String, Loc)>) {
            match t {
                CType::Ptr { pointee, .. } => collect(pointee, at, out),
                CType::Ref { referent, .. } => collect(referent, at, out),
                CType::Array { elem, .. } => collect(elem, at, out),
                CType::Fn { params, ret } => {
                    for p in params.iter().chain(std::iter::once(&**ret)) {
                        collect(p, at, out);
                    }
                }
                CType::Instance { template, args, cpp } => {
                    for a in args {
                        collect(a, at, out);
                    }
                    out.push((template.clone(), args.clone(), cpp.clone(), at));
                }
                _ => {}
            }
        }
        let mut found = Vec::new();
        for d in &self.decls {
            match &d.kind {
                DeclKind::Fn { params, ret, .. } => {
                    for t in params.iter().map(|p| &p.ty).chain(std::iter::once(ret)) {
                        collect(t, d.loc, &mut found);
                    }
                }
                DeclKind::Struct { fields, methods, .. } => {
                    for f in fields {
                        collect(&f.ty, f.loc, &mut found);
                    }
                    for m in methods {
                        for t in m.params.iter().map(|p| &p.ty).chain(std::iter::once(&m.ret)) {
                            collect(t, m.loc, &mut found);
                        }
                    }
                }
                DeclKind::Static { ty } | DeclKind::FnType { ty } => collect(ty, d.loc, &mut found),
                _ => {}
            }
        }
        // The first instance of each template sets its arity, and the first C++ type of
        // each Dazzle name is the one it names.
        let mut arity: HashMap<String, usize> = HashMap::new();
        let mut named: HashMap<(String, String), String> = HashMap::new();
        let mut order = Vec::new();
        for (template, args, cpp, loc) in found {
            let n = *arity.entry(template.clone()).or_insert(args.len());
            if n != args.len() {
                let reason = format!(
                    "`{}` written with {} type arguments, where its first use in the header \
                     has {n}: a handle takes one number of them (D-0150)",
                    template.trim_start_matches("::"),
                    args.len(),
                );
                self.std_clash.insert(clash_key(&cpp, &args), reason);
                continue;
            }
            let key = (template.clone(), format!("{args:?}"));
            match named.get(&key) {
                Some(other) if *other != cpp => {
                    let reason = format!(
                        "`{}`, which Dazzle would name as it names `{}` (D-0150)",
                        cpp.trim_start_matches("::"),
                        other.trim_start_matches("::"),
                    );
                    self.std_clash.insert(clash_key(&cpp, &args), reason);
                }
                Some(_) => {}
                None => {
                    named.insert(key, cpp);
                }
            }
            if !order.iter().any(|(t, _, _)| *t == template) {
                order.push((template, n, loc));
            }
        }
        for (template, n, loc) in order {
            if !self.seen.insert(template.clone()) {
                continue;
            }
            let (scope, name) = split_path(&template);
            let kind = DeclKind::Struct {
                fields: Vec::new(),
                opaque: true,
                is_union: false,
                methods: Vec::new(),
                move_only: false,
                consts: Vec::new(),
                bases: Vec::new(),
                type_params: n,
            };
            self.push_cpp(name, template, scope, loc, kind);
        }
    }

    /// A declaration naming a struct or enum that was not imported cannot be either:
    /// a function goes, a field is hidden. Repeated until nothing changes, since dropping
    /// one can strand another.
    fn drop_dangling(&mut self) {
        loop {
            let named: HashSet<String> = self
                .decls
                .iter()
                .filter(|d| {
                    matches!(
                        d.kind,
                        DeclKind::Struct { .. } | DeclKind::Enum { .. } | DeclKind::Alias { .. }
                    )
                })
                .map(|d| d.cpp.clone())
                .collect();
            fn first_missing(
                t: &CType,
                named: &HashSet<String>,
                clash: &HashMap<String, String>,
            ) -> Option<String> {
                match t {
                    CType::Ptr { pointee, .. } => first_missing(pointee, named, clash),
                    CType::Ref { referent, .. } => first_missing(referent, named, clash),
                    CType::Array { elem, .. } | CType::Span { elem, .. } => {
                        first_missing(elem, named, clash)
                    }
                    CType::Fn { params, ret } => params
                        .iter()
                        .chain(std::iter::once(&**ret))
                        .find_map(|p| first_missing(p, named, clash)),
                    CType::Named(x) if !named.contains(x) => Some(x.clone()),
                    CType::Instance { template, args, cpp } => {
                        let key = clash_key(cpp, args);
                        if clash.contains_key(&key) {
                            return Some(key);
                        }
                        if !named.contains(template) {
                            return Some(template.clone());
                        }
                        args.iter().find_map(|a| first_missing(a, named, clash))
                    }
                    _ => None,
                }
            }
            let clash = &self.std_clash;
            let missing = |t: &CType| first_missing(t, &named, clash);
            // Why the type it uses is not there: its class keeps it private, or nothing
            // imported it.
            let hidden = &self.hidden;
            let why = |x: &str| match hidden.contains(x) {
                _ if clash.contains_key(x) => clash[x].clone(),
                true => format!("`{x}`, which its class keeps private"),
                false if x.contains('<') => {
                    let x = x.trim_start_matches("::");
                    format!("`{x}`, a template's instance `[cpp.instantiate]` does not name")
                }
                false => format!("`{x}`, which was not imported"),
            };
            let mut changed = false;
            let mut skipped = Vec::new();
            self.decls.retain_mut(|d| match &mut d.kind {
                DeclKind::Fn { params, ret, .. } => {
                    let gone = params
                        .iter()
                        .map(|p| &p.ty)
                        .chain(std::iter::once(&*ret))
                        .find_map(missing);
                    match gone {
                        Some(x) => {
                            skipped.push(Skipped {
                                name: d.name.clone(),
                                scope: d.scope.clone(),
                                loc: d.loc,
                                reason: format!("it uses {}", why(&x)),
                                help: None,
                            });
                            changed = true;
                            false
                        }
                        None => true,
                    }
                }
                // A field goes from the names, and stays in the layout, which is C++'s; a
                // method goes. Each with its reason, under the name a program would write it
                // by, as `collect_methods` and `collect_fields` record theirs (T-0354): a
                // method kept with a type that names nothing reached the C output as DZ0801.
                DeclKind::Struct { fields, methods, .. } => {
                    let owner = &d.name;
                    let scope = &d.scope;
                    fields.retain(|f| match missing(&f.ty) {
                        Some(x) => {
                            skipped.push(Skipped {
                                name: format!("{owner}.{}", f.name),
                                scope: scope.clone(),
                                loc: f.loc,
                                reason: format!("its type uses {}", why(&x)),
                                help: None,
                            });
                            changed = true;
                            false
                        }
                        None => true,
                    });
                    methods.retain(|m| {
                        let gone = m
                            .params
                            .iter()
                            .map(|p| &p.ty)
                            .chain(std::iter::once(&m.ret))
                            .find_map(missing);
                        match gone {
                            Some(x) => {
                                skipped.push(Skipped {
                                    name: format!("{owner}::{}", m.name),
                                    scope: scope.clone(),
                                    loc: m.loc,
                                    reason: format!("it uses {}", why(&x)),
                                    help: None,
                                });
                                changed = true;
                                false
                            }
                            None => true,
                        }
                    });
                    true
                }
                DeclKind::Alias { target } if !named.contains(target.as_str()) => {
                    changed = true;
                    false
                }
                _ => true,
            });
            self.skipped.extend(skipped);
            if !changed {
                return;
            }
        }
    }
}

// ---------------------------------------------------------------------------
// helpers over the C API
// ---------------------------------------------------------------------------

fn cstring(s: &str) -> CString {
    CString::new(s.replace('\0', "")).unwrap_or_default()
}

unsafe fn string(s: CXString) -> String {
    let p = clang_getCString(s);
    let out =
        if p.is_null() { String::new() } else { CStr::from_ptr(p).to_string_lossy().into_owned() };
    clang_disposeString(s);
    out
}

/// `size_t` and `uintptr_t` (unsigned), `ptrdiff_t`, `intptr_t` and `ssize_t` (signed), by
/// the typedef's name: Dazzle's `usize` and `isize`, whatever width they have here.
/// `<stdint.h>`'s names of a width, which is the same on every target whatever C type they
/// are on this one.
fn fixed_width(name: &str) -> bool {
    let name = name.strip_prefix("__").unwrap_or(name);
    let digits = name
        .strip_prefix("uint")
        .or_else(|| name.strip_prefix("int"))
        .and_then(|rest| rest.strip_suffix("_t"))
        .map(|rest| rest.strip_prefix("_least").or(rest.strip_prefix("_fast")).unwrap_or(rest));
    matches!(digits, Some("8" | "16" | "32" | "64"))
}

fn size_type(name: &str) -> Option<CType> {
    match name {
        "size_t" | "uintptr_t" => Some(CType::Size { signed: false }),
        "ptrdiff_t" | "intptr_t" | "ssize_t" => Some(CType::Size { signed: true }),
        _ => None,
    }
}

unsafe fn spelling(t: CXType) -> String {
    string(clang_getTypeSpelling(t))
}

/// Whether `t` is a number C counts another type than the one Dazzle has for it, `int8_t` for
/// `char` and `int32_t` or `int64_t` for `long`, though it holds the same values.
unsafe fn mismatched(t: CXType) -> bool {
    matches!(
        clang_getCanonicalType(t).kind,
        CXType_Char_S
            | CXType_Char_U
            | CXType_Long
            | CXType_ULong
            | CXType_LongLong
            | CXType_ULongLong
    )
}

/// Whether C lets nothing be written through a `t`: it is `const`, or an array of what is. The
/// `const` of `const float m[4][4]` is its `float`'s, two arrays down (T-0968).
unsafe fn read_only(t: CXType) -> bool {
    let mut t = t;
    loop {
        let canonical = clang_getCanonicalType(t);
        if clang_isConstQualifiedType(t) != 0 || clang_isConstQualifiedType(canonical) != 0 {
            return true;
        }
        if !matches!(canonical.kind, CXType_ConstantArray | CXType_IncompleteArray) {
            return false;
        }
        t = clang_getArrayElementType(canonical);
    }
}

/// How many array lengths are written out in a parameter of type `t`: 2 in `float m[4][4]`, 1 in
/// `float (*m)[4]` and `int (&a)[4]`, and none in `mat4 m`.
unsafe fn lengths_written(t: CXType) -> usize {
    match t.kind {
        CXType_ConstantArray => 1 + lengths_written(clang_getArrayElementType(t)),
        CXType_IncompleteArray => lengths_written(clang_getArrayElementType(t)),
        CXType_Pointer | CXType_LValueReference | CXType_RValueReference => {
            let pointee = clang_getPointeeType(t);
            // The parentheses of `(*m)[4]` are a type libclang has no kind for.
            let inner = clang_getCanonicalType(pointee);
            let parens = pointee.kind == CXType_Unexposed && inner.kind == CXType_ConstantArray;
            lengths_written(if parens { inner } else { pointee })
        }
        _ => 0,
    }
}

/// A pointer to `t`, as C writes it.
unsafe fn pointer_to(t: CXType) -> String {
    pointer_spelling(&spelling(t))
}

/// A pointer to the type spelled `t`: the `*` goes where its declarator has the name, inside
/// what an array or a function pointer puts around it (T-0955).
fn pointer_spelling(t: &str) -> String {
    if let Some(mut at) = t.find("(*") {
        at += 2;
        // A function giving a function pointer: the name is in the innermost.
        while t[at..].starts_with("(*") {
            at += 2;
        }
        let star = if t[at..].starts_with('[') { "(*)" } else { "*" };
        return format!("{}{star}{}", &t[..at], &t[at..]);
    }
    match t.find('[') {
        // `std::array<int[2]>`'s is inside its arguments, and is no array of its own.
        Some(at) if t.ends_with(']') => format!("{} (*){}", t[..at].trim_end(), &t[at..]),
        _ => format!("{t} *"),
    }
}

/// The documentation comment above a declaration, with its markers taken off.
///
/// Every C and C++ comment style a header might use: `/** … */` and `/*! … */` with or
/// without leading `*` on each line, and runs of `///` or `//!`. What is left — Doxygen's
/// `@param`, `\brief` and the rest — is kept exactly as the header's author wrote it, since
/// it is their words that are worth showing and any rewriting would lose some of them.
unsafe fn doc_comment(c: CXCursor) -> String {
    let raw = string(clang_Cursor_getRawCommentText(c));
    if raw.is_empty() {
        return String::new();
    }
    let mut lines: Vec<String> = Vec::new();
    let block = raw.trim_start().starts_with("/*");
    if block {
        let inner = raw
            .trim()
            .trim_start_matches("/**")
            .trim_start_matches("/*!")
            .trim_start_matches("/*")
            .trim_end_matches("*/");
        for line in inner.lines() {
            let l = line.trim_start();
            lines.push(l.strip_prefix('*').unwrap_or(l).trim_end().to_owned());
        }
    } else {
        for line in raw.lines() {
            let l = line.trim_start();
            let l = l
                .strip_prefix("///")
                .or_else(|| l.strip_prefix("//!"))
                .unwrap_or_else(|| l.strip_prefix("//").unwrap_or(l));
            lines.push(l.trim_end().to_owned());
        }
    }
    // Headers indent the body of a block comment; a common indent is decoration, not
    // meaning, so it goes — but the relative indent of an example stays.
    let indent = lines
        .iter()
        .filter(|l| !l.trim().is_empty())
        .map(|l| l.len() - l.trim_start().len())
        .min()
        .unwrap_or(0);
    let text: Vec<&str> =
        lines.iter().map(|l| if l.len() >= indent { &l[indent..] } else { "" }).collect();
    text.join("\n").trim().to_owned()
}

/// `extern "C" { … }` is how a C header speaks to C++, and an inline namespace is a
/// namespace whose contents are also named through its parent: what either holds belongs to
/// the scope around it, so both are opened out in place (spec §15.2).
unsafe fn flatten(cs: Vec<CXCursor>) -> Vec<CXCursor> {
    let mut out = Vec::with_capacity(cs.len());
    for c in cs {
        let kind = clang_getCursorKind(c);
        let inline_ns = kind == CXCursor_Namespace && clang_Cursor_isInlineNamespace(c) != 0;
        // An `extern "C" { … }` block is a `LinkageSpec`, except from Apple's libclang 15
        // (Xcode 15), which reports the same block as an `UnexposedDecl`. Missing that hid
        // every C function on such a Mac, `malloc` first, so the standard library could not
        // be built there at all. What else comes through unexposed holds no declarations the
        // walk acts on, so looking inside is harmless.
        if kind == CXCursor_LinkageSpec || kind == CXCursor_UnexposedDecl || inline_ns {
            out.extend(flatten(children(c)));
        } else {
            out.push(c);
        }
    }
    out
}

/// A class template's parameters bound to one instantiation's arguments: `T` to `int` for
/// `Pair<int>` (spec §15.4).
///
/// By name, because that is what a member's type is written as in the template's own AST —
/// `map_type` looks a leaf up here before deciding it cannot name it.
unsafe fn bind_template_args(pattern: CXCursor, instance: CXType) -> HashMap<String, CXType> {
    let mut out = HashMap::new();
    let params: Vec<CXCursor> = children(pattern)
        .into_iter()
        .filter(|c| clang_getCursorKind(*c) == CXCursor_TemplateTypeParameter)
        .collect();
    for (i, p) in params.iter().enumerate() {
        let arg = clang_Type_getTemplateArgumentAsType(instance, i as c_uint);
        if arg.kind != CXType_Invalid {
            out.insert(string(clang_getCursorSpelling(*p)), arg);
        }
    }
    out
}

/// `::JPH::Body` into the namespaces around it and the name Dazzle knows it by.
fn split_path(cpp: &str) -> (Vec<String>, String) {
    let mut parts: Vec<String> =
        cpp.trim_start_matches("::").split("::").map(str::to_owned).collect();
    let name = parts.pop().unwrap_or_default();
    (parts, name)
}

/// The fields of a record type, the instantiated ones of a template's instance included,
/// which its cursor's children are not.
unsafe fn fields_of(ty: CXType) -> Vec<CXCursor> {
    extern "C" fn visit(c: CXCursor, data: CXClientData) -> CXVisitorResult {
        // SAFETY: `data` is the `Vec` below, alive for the whole visit.
        unsafe { (*(data as *mut Vec<CXCursor>)).push(c) };
        CXVisit_Continue
    }
    let mut out: Vec<CXCursor> = Vec::new();
    clang_Type_visitFields(ty, visit, &mut out as *mut Vec<CXCursor> as CXClientData);
    out
}

/// The public fields of `ty`, `base` bits into the class, into `out`; an anonymous struct's
/// or union's members are the class's own, as C names them (see [`Layout::fields`]).
unsafe fn record_fields(ty: CXType, base: u64, out: &mut Vec<FieldAt>) {
    for f in fields_of(ty) {
        let offset = clang_Cursor_getOffsetOfField(f);
        if offset < 0 {
            continue;
        }
        let at = base + offset as u64;
        let fty = clang_getCanonicalType(clang_getCursorType(f));
        let decl = clang_getTypeDeclaration(fty);
        if fty.kind == CXType_Record && clang_Cursor_isAnonymousRecordDecl(decl) != 0 {
            record_fields(fty, at, out);
            continue;
        }
        if matches!(clang_getCXXAccessSpecifier(f), CX_CXXPrivate | CX_CXXProtected)
            || matches!(fty.kind, CXType_LValueReference | CXType_RValueReference)
        {
            continue;
        }
        let size = clang_Type_getSizeOf(fty);
        let bits = if clang_Cursor_isBitField(f) != 0 { clang_getFieldDeclBitWidth(f) } else { 0 };
        if size < 0 || bits < 0 {
            continue;
        }
        let name = string(clang_getCursorSpelling(f));
        out.push(FieldAt { name, offset_bits: at, size: size as u64, bits: bits as u32 });
    }
}

/// Whether C++ packs record `ty`, of alignment `align` (see [`Layout::packed`]): a field,
/// public or not, at a byte its type's alignment would not put it, or the record aligned
/// less than a field's type is. A bit-field is placed by bits, so it says nothing either way.
unsafe fn packed(ty: CXType, align: u64) -> bool {
    fields_of(ty).into_iter().any(|f| {
        let offset = clang_Cursor_getOffsetOfField(f);
        let fty = clang_getCanonicalType(clang_getCursorType(f));
        let fa = clang_Type_getAlignOf(fty);
        // A reference's alignment is its referent's, not the pointer's the class holds.
        if offset < 0
            || fa <= 0
            || clang_Cursor_isBitField(f) != 0
            || matches!(fty.kind, CXType_LValueReference | CXType_RValueReference)
        {
            return false;
        }
        let fa = fa as u64;
        !(offset as u64).is_multiple_of(fa * 8) || align < fa
    })
}

/// Where a class's constructors and destructor are written: its definition, or for an
/// instance of a template, the template's.
unsafe fn members_cursor(decl: CXCursor) -> CXCursor {
    let pattern = clang_getSpecializedCursorTemplate(decl);
    let own = if clang_Cursor_isNull(pattern) == 0 { pattern } else { decl };
    let def = clang_getCursorDefinition(own);
    if clang_Cursor_isNull(def) == 0 {
        def
    } else {
        own
    }
}

/// Whether a class can be made with no arguments: a public constructor that takes none,
/// or none declared at all, which leaves C++ its implicit one.
unsafe fn default_constructible(decl: CXCursor) -> bool {
    // An abstract class is made only as a part of a class deriving from it (T-0018).
    if clang_CXXRecord_isAbstract(members_cursor(decl)) != 0 {
        return false;
    }
    let mut declared = false;
    for m in children(members_cursor(decl)) {
        if clang_getCursorKind(m) != CXCursor_Constructor {
            continue;
        }
        declared = true;
        if clang_CXXConstructor_isDefaultConstructor(m) != 0
            && clang_getCXXAccessSpecifier(m) == CX_CXXPublic
            && clang_getCursorAvailability(m) != CXAvailability_NotAvailable
        {
            return true;
        }
    }
    !declared
}

/// Whether `m`, a member of a class, is a constructor it declares: a plain one, or a
/// template of one.
unsafe fn is_declared_ctor(m: CXCursor) -> bool {
    match clang_getCursorKind(m) {
        CXCursor_Constructor => true,
        CXCursor_FunctionTemplate => clang_getTemplateCursorKind(m) == CXCursor_Constructor,
        _ => false,
    }
}

/// Whether class `decl` declares a constructor of its own, of any kind.
unsafe fn declares_ctor(decl: CXCursor) -> bool {
    children(members_cursor(decl)).into_iter().any(|m| is_declared_ctor(m))
}

/// The definition of the class a base specifier names, or `None` where the header has none.
unsafe fn base_definition(b: CXCursor) -> Option<CXCursor> {
    let ty = clang_getCanonicalType(clang_getCursorType(b));
    let def = clang_getCursorDefinition(clang_getTypeDeclaration(ty));
    (clang_Cursor_isNull(def) == 0).then_some(def)
}

/// Whether only a constructor makes a `decl` of type `ty` (see [`Layout::ctor_only`]): it is
/// no C++ aggregate, or is one a literal written as C would build wrong. A virtual function,
/// its own or a base's; a `virtual` base; a constructor it or a base declares; a private or
/// protected data member; or a member or base that is such a class itself, or has no
/// default constructor (T-0375). A class reached too deep to tell is taken to be one, since
/// refusing a literal is safe and a literal of such a class is not.
unsafe fn ctor_only(decl: CXCursor, ty: CXType, depth: u32) -> bool {
    if depth > 16 {
        return true;
    }
    for m in children(members_cursor(decl)) {
        if is_declared_ctor(m) {
            return true;
        }
        match clang_getCursorKind(m) {
            CXCursor_CXXMethod | CXCursor_Destructor if clang_CXXMethod_isVirtual(m) != 0 => {
                return true;
            }
            CXCursor_CXXBaseSpecifier => {
                if clang_isVirtualBase(m) != 0 {
                    return true;
                }
                let Some(def) = base_definition(m) else { return true };
                let base_ty = clang_getCanonicalType(clang_getCursorType(m));
                if ctor_only(def, base_ty, depth + 1)
                    || !default_reachable(def, base_ty, true, depth + 1)
                {
                    return true;
                }
            }
            _ => {}
        }
    }
    // The fields of `ty`, not of `decl`: a template's instance has its members' types bound.
    for f in fields_of(ty) {
        // A private or protected member makes it no aggregate: its initialiser, or what
        // its class's methods expect of it, is the constructor's (T-0375).
        if matches!(clang_getCXXAccessSpecifier(f), CX_CXXPrivate | CX_CXXProtected) {
            return true;
        }
        let mut fty = clang_getCanonicalType(clang_getCursorType(f));
        // A reference member is bound only by a constructor: a literal could not bind it,
        // and Dazzle does not see it (T-0376).
        if matches!(fty.kind, CXType_LValueReference | CXType_RValueReference) {
            return true;
        }
        while fty.kind == CXType_ConstantArray {
            fty = clang_getCanonicalType(clang_getArrayElementType(fty));
        }
        if fty.kind != CXType_Record {
            continue;
        }
        // A member a literal would leave zeroed where C++ runs its constructor: one with a
        // vtable, or that only a constructor makes, or that has no default (T-0375).
        let def = clang_getCursorDefinition(clang_getTypeDeclaration(fty));
        if clang_Cursor_isNull(def) != 0 {
            return true;
        }
        // An anonymous struct's or union's members are the class's own, each looked at
        // through it, as C names them.
        let anonymous = clang_Cursor_isAnonymousRecordDecl(def) != 0;
        if ctor_only(def, fty, depth + 1)
            || (!anonymous && !default_reachable(def, fty, false, depth + 1))
        {
            return true;
        }
    }
    false
}

/// Whether C++ gives class `decl` of type `ty`, which declares no constructor, a default
/// constructor that can be called: it is not abstract, unless it is made `as_base` of
/// another, and each base and member can be made with no arguments. Conservative where
/// libclang does not say: a reference or `const` member, or a union holding a class, is
/// taken to leave it without one, as is a class too deep to tell. Wrong the other way, the
/// wrapper would not compile.
unsafe fn implicit_default(decl: CXCursor, ty: CXType, as_base: bool, depth: u32) -> bool {
    let own = members_cursor(decl);
    if depth > 8 || (!as_base && clang_CXXRecord_isAbstract(own) != 0) {
        return false;
    }
    let union = clang_getCursorKind(own) == CXCursor_UnionDecl;
    for m in children(own) {
        if clang_getCursorKind(m) == CXCursor_CXXBaseSpecifier {
            // A base's default constructor may be protected: the derived class's calls it.
            let Some(def) = base_definition(m) else { return false };
            let base_ty = clang_getCanonicalType(clang_getCursorType(m));
            if !default_reachable(def, base_ty, true, depth + 1) {
                return false;
            }
        }
    }
    // The fields of `ty`, not of `own`: a template's instance has its members' types bound.
    for f in fields_of(ty) {
        let mut ty = clang_getCanonicalType(clang_getCursorType(f));
        // `const int ks[2]` is an array of `const int`, but the element type libclang gives
        // has lost its `const`: asked of every level, as it is unwrapped (T-0400).
        let mut konst = clang_isConstQualifiedType(ty) != 0;
        while ty.kind == CXType_ConstantArray {
            let elem = clang_getArrayElementType(ty);
            ty = clang_getCanonicalType(elem);
            konst |= clang_isConstQualifiedType(elem) != 0 || clang_isConstQualifiedType(ty) != 0;
        }
        // A member with a default member initialiser, `const int k = 1;`, is made by it, so
        // it does not stop C++ giving the class a default constructor, whatever its type
        // (T-0400).
        if initialised(f) {
            continue;
        }
        if matches!(ty.kind, CXType_LValueReference | CXType_RValueReference) || konst {
            return false;
        }
        if ty.kind == CXType_Record {
            if union {
                return false;
            }
            let def = clang_getCursorDefinition(clang_getTypeDeclaration(ty));
            if clang_Cursor_isNull(def) != 0 || !default_reachable(def, ty, false, depth + 1) {
                return false;
            }
        }
    }
    true
}

/// Whether a member or base of class `decl`, of type `ty`, can be made with no arguments:
/// by a default constructor it declares, public (or protected, for a base), or by the one
/// C++ gives a class that declares none.
unsafe fn default_reachable(decl: CXCursor, ty: CXType, base: bool, depth: u32) -> bool {
    let mut declared = false;
    for m in children(members_cursor(decl)) {
        if !is_declared_ctor(m) {
            continue;
        }
        declared = true;
        let access = clang_getCXXAccessSpecifier(m);
        if clang_getCursorKind(m) == CXCursor_Constructor
            && clang_CXXConstructor_isDefaultConstructor(m) != 0
            && (access == CX_CXXPublic || (base && access == CX_CXXProtected))
            && clang_getCursorAvailability(m) != CXAvailability_NotAvailable
        {
            return true;
        }
    }
    // A base may be abstract: it is made only as a part of the class deriving from it.
    !declared && implicit_default(decl, ty, base, depth)
}

/// Whether the field `f` has a default member initialiser, `float x = 1.0f;`: an expression below
/// it, after the array's lengths and the bit-field's width, which are expressions below it too.
unsafe fn initialised(f: CXCursor) -> bool {
    let exprs = children(f)
        .into_iter()
        .filter(|e| clang_isExpression(clang_getCursorKind(*e)) != 0)
        .count();
    let width = usize::from(clang_Cursor_isBitField(f) != 0);
    exprs > lengths_written(clang_getCursorType(f)) + width
}

unsafe fn children(c: CXCursor) -> Vec<CXCursor> {
    extern "C" fn visit(c: CXCursor, _parent: CXCursor, data: CXClientData) -> CXChildVisitResult {
        // SAFETY: `data` is the `Vec` passed below, alive for the whole visit.
        unsafe { (*(data as *mut Vec<CXCursor>)).push(c) };
        CXChildVisit_Continue
    }
    let mut out: Vec<CXCursor> = Vec::new();
    clang_visitChildren(c, visit, &mut out as *mut Vec<CXCursor> as CXClientData);
    out
}

unsafe fn file_location(loc: CXSourceLocation) -> Option<(String, u32)> {
    let mut file: CXFile = std::ptr::null_mut();
    let (mut line, mut column, mut offset) = (0, 0, 0);
    clang_getFileLocation(loc, &mut file, &mut line, &mut column, &mut offset);
    if file.is_null() {
        return None;
    }
    Some((string(clang_getFileName(file)), offset))
}

unsafe fn position(c: CXCursor) -> Option<(String, u32)> {
    file_location(clang_getCursorLocation(c))
}

thread_local! {
    /// Whether the header being walked is known to be C++'s alone. That is known once it has
    /// been walked, so a header with a struct inside a plain struct may be walked again.
    static NESTED_IS_CPP: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Is `c` a C++ class rather than a C struct, which decides whether a type declared inside
/// it is named through it (T-0360)? A header is read as C++ either way, so C++ nests a C
/// struct's inner struct too, but C keeps it at file scope, and the C output names it so.
/// A class is C++'s when it is written `class`, sits in a namespace or another C++ class,
/// or has a member only C++ has.
///
/// In a header only C++ reads, a struct with a named type inside it is C++'s too, whatever
/// else it has: `::Out::In` is what the wrappers must write (T-0965).
unsafe fn is_cpp_record(c: CXCursor) -> bool {
    if clang_getCursorKind(c) == CXCursor_ClassDecl {
        return true;
    }
    if NESTED_IS_CPP.get()
        && children(c).into_iter().any(|n| {
            matches!(
                clang_getCursorKind(n),
                CXCursor_StructDecl | CXCursor_UnionDecl | CXCursor_EnumDecl
            ) && !is_anonymous(n)
        })
    {
        return true;
    }
    let parent = clang_getCursorSemanticParent(c);
    match clang_getCursorKind(parent) {
        CXCursor_Namespace => return true,
        CXCursor_StructDecl | CXCursor_ClassDecl | CXCursor_UnionDecl if is_cpp_record(parent) => {
            return true
        }
        _ => {}
    }
    children(c).into_iter().any(|m| {
        matches!(
            clang_getCursorKind(m),
            CXCursor_CXXMethod
                | CXCursor_Constructor
                | CXCursor_Destructor
                | CXCursor_ConversionFunction
                | CXCursor_FunctionTemplate
                | CXCursor_CXXAccessSpecifier
                | CXCursor_CXXBaseSpecifier
                | CXCursor_VarDecl
        )
    })
}

/// Newer clangs spell an anonymous declaration `(unnamed struct at …)`, older ones not at
/// all.
unsafe fn is_anonymous(c: CXCursor) -> bool {
    let name = string(clang_getCursorSpelling(c));
    name.is_empty() || name.contains(' ') || clang_Cursor_isAnonymous(c) != 0
}

/// A struct written with no tag, `typedef struct { … } Event;`, which C can only name by
/// its typedef (T-0404). libclang 19 and 21 spell such a struct by the typedef's name,
/// in C as in C++, and do not call it anonymous, so [`is_anonymous`] misses it; but a tag
/// is where a declaration's location is, and without one the location is the `struct`
/// keyword that begins it.
unsafe fn untagged(c: CXCursor) -> bool {
    let at = position(c);
    at.is_some() && at == file_location(clang_getRangeStart(clang_getCursorExtent(c)))
}

/// Where a type stands in a declaration, which decides whether a view may stand there.
#[derive(Clone, Copy)]
enum Place<'a> {
    Param(&'a str),
    Result,
    Field,
}

/// Why a declaration with `ty` at `place` is left out of the import, if it is: a type
/// Dazzle cannot name yet, a C++ standard library type, or a view anywhere but a parameter,
/// since what it points at lives as long as C++ says (D-0147).
fn refused(ty: &CType, place: Place) -> Option<String> {
    let at = match place {
        Place::Param(name) => format!("its parameter `{name}` is"),
        Place::Result => "it returns".to_owned(),
        Place::Field => "its type is".to_owned(),
    };
    let param = matches!(place, Place::Param(_));
    match ty {
        CType::Unsupported(what) => Some(format!("{at} `{what}`")),
        CType::Std(what) => Some(format!("{at} a `{what}`, which Dazzle does not import (D-0147)")),
        CType::StrView if !param => {
            Some(format!("{at} a `std::string_view`, a view of memory C++ owns (D-0147)"))
        }
        CType::Span { .. } if !param => {
            Some(format!("{at} a `std::span`, a view of memory C++ owns (D-0147)"))
        }
        _ => None,
    }
}

/// `ramp` as a type's name: `Ramp`.
fn capitalised(name: &str) -> String {
    let mut out = String::new();
    for part in name.split('_').filter(|p| !p.is_empty()) {
        let mut chars = part.chars();
        out.extend(chars.next().map(|c| c.to_ascii_uppercase()));
        out.push_str(chars.as_str());
    }
    out
}

/// Whether `decl` is declared in C++'s standard library: in namespace `std`, directly or
/// through an inline namespace in it, as `std::__1` and `std::__cxx11` are (D-0147).
unsafe fn in_std(decl: CXCursor) -> bool {
    let mut outermost = None;
    let mut c = clang_getCursorSemanticParent(decl);
    while clang_Cursor_isNull(c) == 0 {
        match clang_getCursorKind(c) {
            CXCursor_TranslationUnit => break,
            CXCursor_Namespace => outermost = Some(string(clang_getCursorSpelling(c))),
            _ => {}
        }
        let next = clang_getCursorSemanticParent(c);
        if clang_equalCursors(next, c) != 0 {
            break;
        }
        c = next;
    }
    outermost.as_deref() == Some("std")
}

/// A standard library type as the header wrote it, without `const`: `std::string`,
/// `std::vector<int>`.
unsafe fn written(t: CXType) -> String {
    let mut s = spelling(t);
    while let Some(rest) = s.strip_prefix("const ").or_else(|| s.strip_prefix("volatile ")) {
        s = rest.to_owned();
    }
    if s.starts_with("std::") {
        s
    } else {
        format!("std::{s}")
    }
}

/// A type as a shim declared in a namespace of its own writes it: a struct, class or enum
/// by its namespaces, `pr::Named*`, and anything else as the header wrote it, `size_t`.
unsafe fn shim_spelling(t: CXType) -> String {
    let mut leaf = clang_getCanonicalType(t);
    while matches!(leaf.kind, CXType_Pointer | CXType_LValueReference | CXType_RValueReference) {
        leaf = clang_getPointeeType(leaf);
    }
    let written = if matches!(leaf.kind, CXType_Record | CXType_Enum) {
        spelling(clang_getCanonicalType(t))
    } else {
        spelling(t)
    };
    // clang prints `lo::Box *`; the rest of the shim writes `lo::Box*`.
    written.replace(" *", "*").replace(" &", "&")
}

/// A template instance's argument `i` as C++ writes it, without `const`: `float` of
/// `std::vector<float>`.
unsafe fn written_arg(instance: CXType, i: c_uint) -> String {
    let mut s = spelling(clang_Type_getTemplateArgumentAsType(instance, i));
    while let Some(rest) = s.strip_prefix("const ") {
        s = rest.to_owned();
    }
    s
}

/// A virtual member function, as [`Walker::forwarder`] overrides it.
struct Virtual {
    name: String,
    ret: String,
    params: Vec<(String, String)>,
    read_only: bool,
}

/// `c`'s virtual functions and its bases', each once: an override a class declares is met
/// before the function it overrides, which has the same name and type.
unsafe fn collect_virtuals(
    c: CXCursor,
    out: &mut Vec<Virtual>,
    seen: &mut HashSet<String>,
    depth: u32,
) {
    if depth > 16 {
        return;
    }
    for m in children(c) {
        match clang_getCursorKind(m) {
            CXCursor_CXXMethod if clang_CXXMethod_isVirtual(m) != 0 => {
                let name = string(clang_getCursorSpelling(m));
                if !seen.insert(format!("{name} {}", spelling(clang_getCursorType(m)))) {
                    continue;
                }
                let params = (0..clang_Cursor_getNumArguments(m).max(0) as c_uint)
                    .map(|i| {
                        let p = clang_Cursor_getArgument(m, i);
                        let mut n = string(clang_getCursorSpelling(p));
                        if n.is_empty() {
                            n = format!("arg{i}");
                        }
                        (shim_spelling(clang_getCursorType(p)), n)
                    })
                    .collect();
                out.push(Virtual {
                    name,
                    ret: shim_spelling(clang_getCursorResultType(m)),
                    params,
                    read_only: clang_CXXMethod_isConst(m) != 0,
                });
            }
            CXCursor_CXXBaseSpecifier => {
                let base = clang_getCanonicalType(clang_getCursorType(m));
                let def = clang_getCursorDefinition(clang_getTypeDeclaration(base));
                if clang_Cursor_isNull(def) == 0 {
                    collect_virtuals(def, out, seen, depth + 1);
                }
            }
            _ => {}
        }
    }
}

/// What [`Walker::std_clash`] knows an instance by: its C++ type and the arguments it is
/// written with, which tell `std::vector<int, std::allocator<int>>` from `std::vector<int>`
/// though they are one type to C++.
fn clash_key(cpp: &str, args: &[CType]) -> String {
    format!("{cpp} {args:?}")
}

/// A standard library template's path as a handle names it, `::std::vector`: its
/// namespaces, but not an inline one, which is how a library versions its names
/// (`std::__1::vector` in libc++, `std::__cxx11::list` in libstdc++). `None` for a
/// template nested in a class.
unsafe fn std_template_path(c: CXCursor) -> Option<String> {
    if clang_Cursor_isNull(c) != 0 {
        return None;
    }
    let mut parts = vec![string(clang_getCursorSpelling(c))];
    let mut p = clang_getCursorSemanticParent(c);
    // The walk ends where the parent is its own: the translation unit, whose kind
    // `clang-sys` numbers differently from some libclangs, so it is not matched on.
    while clang_Cursor_isNull(p) == 0 {
        match clang_getCursorKind(p) {
            CXCursor_Namespace => {
                if clang_Cursor_isInlineNamespace(p) == 0 {
                    parts.push(string(clang_getCursorSpelling(p)));
                }
            }
            CXCursor_ClassDecl
            | CXCursor_StructDecl
            | CXCursor_UnionDecl
            | CXCursor_ClassTemplate
            | CXCursor_ClassTemplatePartialSpecialization => return None,
            _ => {}
        }
        let next = clang_getCursorSemanticParent(p);
        if clang_equalCursors(next, p) != 0 {
            break;
        }
        p = next;
    }
    parts.reverse();
    Some(format!("::{}", parts.join("::")))
}

/// Whether a standard library type's name is one Dazzle can write after the import's key:
/// `std::string`, not `std::vector<int>` (D-0147).
fn plain_std_name(written: &str) -> bool {
    written
        .strip_prefix("std::")
        .is_some_and(|n| !n.is_empty() && n.chars().all(|c| c.is_alphanumeric() || c == '_'))
}

/// Whether a member function's name is an operator's: `operator+`, `operator[]`, a
/// conversion `operator bool`. Not a method that only begins with the word, `operators()`.
fn is_operator(name: &str) -> bool {
    name.strip_prefix("operator")
        .and_then(|rest| rest.chars().next())
        .is_some_and(|c| !(c.is_alphanumeric() || c == '_'))
}

/// `operator new`, `operator delete` and their array forms: how C++ allocates a class.
fn is_allocation(name: &str) -> bool {
    is_operator(name)
        && matches!(
            operator_symbol(name),
            "new" | "delete" | "new[]" | "delete[]" | "new []" | "delete []"
        )
}

/// `+` of `operator+`, `new` of `operator new`.
fn operator_symbol(name: &str) -> &str {
    name.strip_prefix("operator").unwrap_or(name).trim()
}

/// What an operator met in the walk becomes, once its class is known (T-0358).
enum Pending {
    /// Its own trait.
    Op(Operator),
    /// `<`: half of `Ord`, with `==`.
    Lt,
    /// `!=`, `<=`, `>`, `>=`, which Dazzle makes from `Eq` and `Ord`.
    Derived(String),
}

/// The class an operator belongs to: the one being read, by where the walk declares it,
/// or the one a free operator's first operand names, by its C++ path.
enum OpClass {
    Named(Vec<String>, String),
    Cpp(String),
}

struct PendingOp {
    class: OpClass,
    kind: Pending,
    method: Method,
    /// Its other operand is the class itself, which `Eq` and `Ord` need.
    same: bool,
    /// The name and scope it is left out under, if it is.
    full: String,
    scope: Vec<String>,
}

/// `symbol` with `operands` operands as an operator trait, or why there is none.
fn pending_operator(symbol: &str, operands: usize) -> Result<Pending, String> {
    if let Some(op) = Operator::of(symbol, operands) {
        return Ok(Pending::Op(op));
    }
    match (symbol, operands) {
        ("<", 2) => Ok(Pending::Lt),
        ("!=" | "<=" | ">" | ">=", 2) => Ok(Pending::Derived(symbol.to_owned())),
        ("()", _) => Err("a call operator; Dazzle has no `operator()` (spec §11.2)".into()),
        ("=", _) => Err("an assignment operator; assignment is Dazzle's own (spec §6)".into()),
        _ => {
            Err(format!("`operator{symbol}`, for which Dazzle has no operator trait (spec §11.2)"))
        }
    }
}

/// `m`, an operator of `op`'s kind, as its trait's method takes it, or why it cannot be.
fn shape_operator(op: Operator, mut m: Method, same: bool) -> Result<Method, String> {
    match op {
        // `+=` changes the object; what C++ returns, the object again, is not Dazzle's.
        Operator::AddAssign
        | Operator::SubAssign
        | Operator::MulAssign
        | Operator::DivAssign
        | Operator::RemAssign => {
            m.ret = CType::Void;
            m.ret_cast = false;
        }
        Operator::Eq if !same => {
            return Err("an `operator==` with another type; `Eq` compares a type with itself \
                        (spec §11.2)"
                .into())
        }
        Operator::Eq if m.ret != CType::Bool => {
            return Err("an `operator==` that does not return `bool`".into())
        }
        Operator::Index => {
            m.op = Some(match &m.ret {
                CType::Ref { mutable: true, .. } => Operator::IndexMut,
                CType::Ref { mutable: false, .. } => Operator::Index,
                _ => {
                    return Err("an `operator[]` that returns a value, where `Index` gives a \
                                reference (spec §11.2)"
                        .into())
                }
            });
            return Ok(m);
        }
        _ => {}
    }
    m.op = Some(op);
    Ok(m)
}

/// Whether `t`, by value or reference, is the class `class`.
unsafe fn names_class(t: CXType, class: CXCursor) -> bool {
    let t = match t.kind {
        CXType_LValueReference | CXType_RValueReference => clang_getPointeeType(t),
        _ => t,
    };
    let decl = clang_getTypeDeclaration(clang_getCanonicalType(t));
    clang_equalCursors(clang_getCanonicalCursor(decl), clang_getCanonicalCursor(class)) != 0
}

/// Whether the variadic free function `c` is declared `printf`'s kind with its last fixed
/// parameter as the format and the `...` as its arguments: `format(printf, N, N + 1)` with
/// `N` the number of fixed parameters. ImGui writes it `IM_FMTARGS(1)`, SDL
/// `SDL_PRINTF_VARARG_FUNC(1)`; either way clang holds it as a `format` attribute, which
/// libclang does not expose but prints with the declaration.
unsafe fn printf_format(c: CXCursor) -> bool {
    let fixed = clang_Cursor_getNumArguments(c);
    if fixed < 1 {
        return false;
    }
    let policy = clang_getCursorPrintingPolicy(c);
    let printed = string(clang_getCursorPrettyPrinted(c, policy));
    clang_PrintingPolicy_dispose(policy);
    printf_attribute(&printed, fixed as usize)
}

/// Which of the function `c`'s `count` parameters its `nonnull` attribute names: those it
/// lists, counting from 1, or every one when it lists none (T-0378). libclang does not expose
/// the attribute either, but prints it with the declaration, as [`printf_format`] reads.
unsafe fn nonnull_params(c: CXCursor, count: usize) -> Vec<bool> {
    let policy = clang_getCursorPrintingPolicy(c);
    let printed = string(clang_getCursorPrettyPrinted(c, policy));
    clang_PrintingPolicy_dispose(policy);
    // GCC counts a member function's `this` as its first parameter.
    let this = matches!(clang_getCursorKind(c), CXCursor_CXXMethod | CXCursor_Constructor)
        && clang_CXXMethod_isStatic(c) == 0;
    let mut found = nonnull_attribute(&printed, count + usize::from(this));
    if this {
        found.remove(0);
    }
    found
}

/// Whether the parameter `p` is `T * _Nonnull`. libclang gives a parameter's type without
/// its nullability unless every type is parsed with its attributes, which would change what
/// the rest of the import reads, so it is read from the printed parameter (T-0378).
unsafe fn nonnull_param(p: CXCursor) -> bool {
    let policy = clang_getCursorPrintingPolicy(p);
    let printed = string(clang_getCursorPrettyPrinted(p, policy));
    clang_PrintingPolicy_dispose(policy);
    nonnull_type(&printed)
}

/// [`nonnull_param`]'s reading: `_Nonnull` after the last `*`, so on the pointer itself and
/// not on one it points at, `int * _Nonnull * p`.
fn nonnull_type(printed: &str) -> bool {
    printed.rsplit('*').next().is_some_and(|last| last.contains("_Nonnull"))
}

/// [`nonnull_params`]'s reading of a printed declaration: `nonnull(1, 3)`,
/// `__nonnull__(2)`, or `nonnull` alone for every parameter.
fn nonnull_attribute(printed: &str, count: usize) -> Vec<bool> {
    let compact: String = printed.chars().filter(|c| !c.is_whitespace()).collect();
    let mut out = vec![false; count];
    for (at, m) in compact.match_indices("nonnull") {
        // `_Nonnull` is a type's, read from the type; `returns_nonnull` is the result's.
        let before = &compact[..at];
        if before.ends_with('_') && !before.ends_with("__") || before.ends_with("returns_") {
            continue;
        }
        let rest = compact[at + m.len()..].trim_start_matches('_');
        match rest.strip_prefix('(') {
            Some(args) if !args.starts_with(')') => {
                let args = args.split(')').next().unwrap_or("");
                for n in args.split(',').filter_map(|n| n.parse::<usize>().ok()) {
                    if let Some(slot) = n.checked_sub(1).and_then(|i| out.get_mut(i)) {
                        *slot = true;
                    }
                }
            }
            _ => out.iter_mut().for_each(|slot| *slot = true),
        }
    }
    out
}

/// [`printf_format`]'s reading of a printed declaration.
fn printf_attribute(printed: &str, fixed: usize) -> bool {
    let compact: String = printed.chars().filter(|c| !c.is_whitespace()).collect();
    // Each `format(` in it, as `format(printf,1,2)` or `__format__(__printf__,1,2)`.
    compact.match_indices("format__(").chain(compact.match_indices("format(")).any(|(at, m)| {
        let rest = &compact[at + m.len()..];
        let Some(args) = rest.split(')').next() else { return false };
        let parts: Vec<&str> = args.split(',').collect();
        let [kind, index, first] = parts[..] else { return false };
        let kind = kind.trim_matches('_');
        let printf_kind = matches!(kind, "printf" | "gnu_printf" | "ms_printf");
        printf_kind && index.parse() == Ok(fixed) && first.parse() == Ok(fixed + 1)
    })
}

unsafe fn tokens(tu: CXTranslationUnit, range: CXSourceRange) -> Vec<String> {
    let mut toks: *mut CXToken = std::ptr::null_mut();
    let mut n: c_uint = 0;
    clang_tokenize(tu, range, &mut toks, &mut n);
    let mut out = Vec::with_capacity(n as usize);
    for i in 0..n as usize {
        out.push(string(clang_getTokenSpelling(tu, *toks.add(i))));
    }
    if !toks.is_null() {
        clang_disposeTokens(tu, toks, n);
    }
    out
}

/// The value of a macro body that is a number: `7`, `0x10u`, `0.5f`, `-1`, `(1 << 0)` is
/// not one. Parentheses around the whole are allowed, since macros are often written so.
pub(crate) fn number(body: &[&str]) -> Option<ConstValue> {
    let mut toks = body;
    while toks.len() >= 2 && toks[0] == "(" && toks[toks.len() - 1] == ")" {
        toks = &toks[1..toks.len() - 1];
    }
    let (negative, text) = match toks {
        ["-", t] => (true, *t),
        [t] => (false, *t),
        _ => return None,
    };
    let lower = text.to_ascii_lowercase().replace('\'', "");
    let hex = lower.starts_with("0x");
    if !hex && (lower.contains('.') || lower.contains('e')) {
        let single = lower.ends_with('f');
        let v: f64 = lower.trim_end_matches(['f', 'l']).parse().ok()?;
        return Some(ConstValue::Float { value: if negative { -v } else { v }, single });
    }
    let digits = lower.trim_end_matches(['u', 'l']);
    let v = if let Some(h) = digits.strip_prefix("0x") {
        i128::from_str_radix(h, 16).ok()?
    } else if let Some(b) = digits.strip_prefix("0b") {
        i128::from_str_radix(b, 2).ok()?
    } else if digits.len() > 1 && digits.starts_with('0') {
        i128::from_str_radix(&digits[1..], 8).ok()?
    } else {
        digits.parse().ok()?
    };
    // C's `-` on an unsigned number wraps at its width, which is the target's to say: `-1u` is
    // 4294967295, and `-0x80000000`, whose hexadecimal does not fit an `int`, 2147483648. clang
    // is asked for those, as for any other expression.
    let decimal = !hex && !digits.starts_with('0');
    if negative && (lower.contains('u') || (!decimal && v > i128::from(i32::MAX))) {
        return None;
    }
    Some(ConstValue::Int(if negative { -v } else { v }))
}

#[cfg(test)]
mod tests {
    use super::{nonnull_attribute, nonnull_type, printf_attribute, Reader, Source};

    /// On a Mac the host's headers, its SDK's, are read by the libclang of the toolchain
    /// `xcrun` picks, and a web build's by the one a release bundles, as new as Emscripten's
    /// libc++ needs (T-0661). Everywhere else the bundled one comes first for both.
    #[test]
    fn a_mac_reads_its_own_headers_with_xcode_and_a_web_build_with_the_bundled_libclang() {
        use Source::*;
        assert_eq!(Reader::Host.order(true), [Xcode, Bundled, BesideClang]);
        assert_eq!(Reader::Cross.order(true), [Bundled, Xcode, BesideClang]);
        for reader in [Reader::Host, Reader::Cross] {
            assert_eq!(reader.order(false), [Bundled, Xcode, BesideClang]);
        }
    }

    #[test]
    fn a_nonnull_attribute_names_its_parameters() {
        // spec §15.2, T-0378: listed from 1, or every one when it lists none.
        let listed = "size_t name_len(const char *s, int *n) __attribute__((nonnull(1)))";
        assert_eq!(nonnull_attribute(listed, 2), [true, false]);
        let all = "void copy(int *a, int *b) __attribute__((__nonnull__))";
        assert_eq!(nonnull_attribute(all, 2), [true, true]);
        let typed = "void f(int *_Nonnull a, int *b) __attribute__((returns_nonnull))";
        assert_eq!(nonnull_attribute(typed, 2), [false, false]);
        assert!(nonnull_type("const char * _Nonnull s"));
        assert!(!nonnull_type("int * _Nonnull * p"));
        assert!(!nonnull_type("const char * _Nullable s"));
    }

    /// What clang prints for each spelling the libraries use, and the shapes that are not
    /// the one supported: the format the last fixed parameter, the `...` its arguments.
    #[test]
    fn a_printf_format_on_the_last_fixed_parameter_is_recognised() {
        let imgui = "void Text(const char *fmt, ...) __attribute__((format(printf, 1, 2)))";
        assert!(printf_attribute(imgui, 1));
        let gnu = "void LabelText(const char *label, const char *fmt, ...) \
                   __attribute__((format(gnu_printf, 2, 3)))";
        assert!(printf_attribute(gnu, 2));
        let reserved =
            "int SDL_Log(const char *fmt, ...) __attribute__((__format__(__printf__, 1, 2)))";
        assert!(printf_attribute(reserved, 1));
        // `scanf`'s kind reads into its arguments; a format not last; a `va_list` form (0).
        assert!(!printf_attribute(
            "int s(const char *f, ...) __attribute__((format(scanf, 1, 2)))",
            1
        ));
        assert!(!printf_attribute(
            "int f(const char *f, int n, ...) __attribute__((format(printf, 1, 3)))",
            2
        ));
        assert!(!printf_attribute(
            "int v(const char *f, va_list a) __attribute__((format(printf, 1, 0)))",
            2
        ));
        assert!(!printf_attribute("int plain(int n, ...)", 1));
    }
}
