//! What the C build asks of the toolchain beyond compiling (spec §16): which C++ compiler
//! there is, what a compiler says it is, the faster linker a debug build takes, and whether
//! a failed link was the linker's. The build itself is `cbuild.rs`.

use std::path::Path;
use std::process::{Command, Stdio};

use dz_project::Workspace;

// Analysis is shared with the language server, so it lives in `dz_driver` (spec §17.4).
pub use dz_driver::Analysis;

/// The C++ compiler to drive (spec §16.5).
///
/// Four places may say which, and the nearest to the person running the build wins:
///
/// 1. `--cxx` on the command line, passed here as `chosen` — one build, one compiler.
/// 2. `DZ_CXX` in the environment, which is how CI pins a matrix entry.
/// 3. `[build] cxx` in the manifest, or `[build.target.<os>] cxx` for one platform —
///    where a project says what it is known to build with.
/// 4. Otherwise Visual Studio's own clang, where Microsoft's headers are read and it is
///    installed (T-0768), then the first of `clang++`, `g++`, `c++` found on the path.
///
/// A name given explicitly is **not** probed: if it does not exist the compile fails
/// saying so, which is better than silently using a different compiler than was asked for.
pub fn find_compiler(ws: Option<&Workspace>, chosen: Option<&str>) -> Option<String> {
    // `cl` is found where Visual Studio put it when it is not on the `PATH` (T-0253).
    if let Some(c) = chosen.filter(|c| !c.is_empty()) {
        return Some(crate::toolchain::resolve(c));
    }
    if let Ok(cxx) = std::env::var("DZ_CXX") {
        if !cxx.is_empty() {
            return Some(crate::toolchain::resolve(&cxx));
        }
    }
    if let Some(ws) = ws {
        if let Some(cxx) = ws.module(ws.root).build.cxx.clone() {
            if !cxx.is_empty() {
                return Some(crate::toolchain::resolve(&cxx));
            }
        }
    }
    if dz_project::reads_microsoft_headers() {
        let clang = crate::toolchain::visual_studio_clang();
        if let Some(cxx) = clang.and_then(|cc| crate::native::cxx_driver_for(&cc)) {
            return Some(cxx);
        }
    }
    ["clang++", "g++", "c++"]
        .into_iter()
        .find(|candidate| version_of(candidate).is_some())
        .map(str::to_owned)
        .or_else(crate::toolchain::native_compiler)
}

/// Is `cxx` GCC? Told by what `--version` says rather than by its name: macOS's `g++` is
/// clang, and a cross compiler's name can be anything.
pub(crate) fn is_gcc(cxx: &str) -> bool {
    version_of(cxx)
        .is_some_and(|text| text.contains("Free Software Foundation") && !text.contains("clang"))
}

/// Is `cc` MinGW's: GCC on Windows, or a clang whose target is MinGW's? It compiles
/// against MinGW's C headers rather than Microsoft's.
pub(crate) fn is_mingw(cc: &str) -> bool {
    cfg!(windows)
        && !crate::toolchain::is_msvc(cc)
        && (is_gcc(cc) || version_of(cc).is_some_and(|text| targets_mingw(&text)))
}

/// Whether clang's `--version` names a MinGW target: `Target: x86_64-w64-windows-gnu`.
fn targets_mingw(version: &str) -> bool {
    version
        .lines()
        .filter_map(|l| l.trim().strip_prefix("Target:"))
        .any(|t| t.contains("windows-gnu") || t.contains("mingw"))
}

/// What `cxx --version` prints, or `None` if it does not run or fails.
///
/// Running it costs about 15 ms, and a build asked it up to three times (which compiler,
/// whether it is GCC, and again for the build stamp): half of a rebuild that compiled
/// nothing. So the answer is kept, in the process and in the per-user cache, under the
/// compiler's file, size and time, as the fast-linker probe's is: an upgrade, or another
/// compiler first on the `PATH`, is another file and is asked again. A name that resolves to
/// no file is asked every time.
pub(crate) fn version_of(cxx: &str) -> Option<String> {
    use std::sync::Mutex;
    static ASKED: Mutex<Vec<(String, Option<String>)>> = Mutex::new(Vec::new());
    if let Some((_, known)) = ASKED.lock().ok()?.iter().find(|(name, _)| name == cxx) {
        return known.clone();
    }
    let identity = crate::fresh::which(cxx).and_then(|path| {
        let real = std::fs::canonicalize(path).ok()?;
        let meta = std::fs::metadata(&real).ok()?;
        let time = meta.modified().ok().and_then(crate::native::nanos)?;
        Some(format!("{} {} {time}", real.display(), meta.len()))
    });
    let answer_file = identity.zip(dz_project::user_cache_dir()).map(|(identity, dir)| {
        let key = format!("dz compiler version 1\0{identity}");
        dir.join("compilers").join(format!("{:016x}", crate::native::fnv1a(key.as_bytes())))
    });
    // The file says `runs` and the text, or `fails`.
    let kept =
        answer_file.as_ref().and_then(|f| std::fs::read_to_string(f).ok()).and_then(|text| {
            match text.split_once('\n') {
                Some(("runs", version)) => Some(Some(version.to_owned())),
                Some(("fails", _)) => Some(None),
                _ => None,
            }
        });
    let known = kept.unwrap_or_else(|| {
        let asked = crate::toolchain::command(cxx)
            .arg("--version")
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).into_owned());
        if let Some(file) = &answer_file {
            let text = match &asked {
                Some(version) => format!("runs\n{version}"),
                None => "fails\n".to_owned(),
            };
            if let Some(folder) = file.parent() {
                let _ = std::fs::create_dir_all(folder);
            }
            let _ = crate::shared::write(file, text.as_bytes());
        }
        asked
    });
    if let Ok(mut asked) = ASKED.lock() {
        asked.push((cxx.to_owned(), known.clone()));
    }
    known
}

/// Run a program. One just linked may still be held by what watches the disk, an antivirus, and
/// Windows starts none that is open so: it is asked again for a while (T-1544).
pub fn run(exe: &Path, args: &[String]) -> std::io::Result<std::process::ExitStatus> {
    let started = std::time::Instant::now();
    loop {
        match Command::new(exe).args(args).status() {
            Err(e) if held(&e) && started.elapsed().as_secs() < 5 => {
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            done => return done,
        }
    }
}

/// Whether `e` is Windows saying another process has the file open: `ERROR_SHARING_VIOLATION` or
/// `ERROR_LOCK_VIOLATION`. Not `ERROR_ACCESS_DENIED`, which does not pass by itself.
fn held(e: &std::io::Error) -> bool {
    cfg!(windows) && matches!(e.raw_os_error(), Some(32 | 33))
}

/// What ended a program that did not end itself, in words: `segmentation fault (signal 11)`.
/// `None` for one that exited, was interrupted at the terminal, or aborted, which is how a
/// panic ends it, having said why (T-0856).
#[cfg(unix)]
pub fn crash(status: std::process::ExitStatus) -> Option<String> {
    use std::os::unix::process::ExitStatusExt;
    let signal = status.signal()?;
    // The numbers that Linux and macOS share, and each one's own for a bus error.
    let what = match signal {
        1 | 2 | 3 | 6 | 13 | 15 => return None,
        4 => "illegal instruction",
        5 => "trap",
        7 if cfg!(target_os = "linux") => "bus error",
        8 => "arithmetic error",
        9 => "killed, as the system does when memory runs out",
        10 if cfg!(target_os = "macos") => "bus error",
        11 => "segmentation fault",
        _ => return Some(format!("signal {signal}")),
    };
    Some(format!("{what} (signal {signal})"))
}

/// Windows ends a program that crashed with the exception's code as its exit code.
#[cfg(windows)]
pub fn crash(status: std::process::ExitStatus) -> Option<String> {
    let code = status.code()? as u32;
    let what = match code {
        // Control-C, and an abort.
        0xC000_013A | 0xC000_0409 => return None,
        0xC000_0005 => "access violation",
        0xC000_001D => "illegal instruction",
        0xC000_0094 => "integer division by zero",
        0xC000_00FD => "stack overflow",
        0xC000_0135 => "a DLL it needs was not found",
        0xC000_0139 => "a DLL it needs lacks a function",
        0xC000_0374 => "heap corruption",
        // The errors of Windows's own list, whose first two bits say so.
        0xC000_0000..=0xC0FF_FFFF => "exception",
        _ => return None,
    };
    Some(format!("{what} (0x{code:08X})"))
}

#[cfg(not(any(unix, windows)))]
pub fn crash(_: std::process::ExitStatus) -> Option<String> {
    None
}

/// `-fuse-ld=mold` or `-fuse-ld=lld`, for a debug build where one of those linkers is
/// installed and `cxx` links with it (T-0196). GNU `ld` took 0.44 s of every edit to a
/// 100-module project, more than compiling the edited file; both are several times faster.
///
/// Debug only: an optimised build links with LTO, which `lld` cannot do for g++'s objects,
/// and is not what an edit waits for. Not on macOS, whose own linker is fast, nor Windows.
/// A linker explicitly chosen in `DZ_CXXFLAGS` is left to win.
///
/// Whether `cxx` links a program with it is tried once, by linking an empty one, and the
/// answer kept in `cache` under the compiler's and the linker's files, size and time. So an
/// upgrade of either asks again, and a linker taken away is simply not found.
pub(crate) fn fast_linker(cxx: &str, gcc: bool, args: &[String], cache: &Path) -> Vec<String> {
    if !cfg!(unix)
        || cfg!(target_os = "macos")
        || args.iter().any(|a| a.starts_with("-fuse-ld") || a.starts_with("--ld-path="))
    {
        return vec![];
    }
    let identity = |path: &Path| -> Option<String> {
        let real = std::fs::canonicalize(path).ok()?;
        let meta = std::fs::metadata(&real).ok()?;
        let time = meta.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_nanos();
        Some(format!("{} {} {time}", real.display(), meta.len()))
    };
    let Some(compiler) = crate::fresh::which(cxx).and_then(|p| identity(&p)) else {
        return vec![];
    };
    for (program, name) in [("ld.mold", "mold"), ("ld.lld", "lld")] {
        let Some(path) = crate::fresh::which(program) else { continue };
        let Some(linker) = identity(&path) else { continue };
        let mut flags = vec![format!("-fuse-ld={name}")];
        if !gcc {
            // Clang can find its bundled linker before PATH. Use the same executable that
            // supplied the cache identity. Keep the symlink's name for drivers like ld.lld.
            let path = if path.is_absolute() {
                path
            } else if let Ok(cwd) = std::env::current_dir() {
                cwd.join(path)
            } else {
                continue;
            };
            flags.push(format!("--ld-path={}", path.display()));
        }
        let key = format!("{compiler}\0{linker}\0{}", flags.join("\0"));
        let answer = cache.join(format!("linker-{:016x}", crate::native::fnv1a(key.as_bytes())));
        let works = match std::fs::read_to_string(&answer) {
            Ok(known) => known.trim() == "yes",
            Err(_) => {
                let works = links_with(cxx, &flags, cache);
                let _ = crate::shared::write(&answer, if works { b"yes\n" } else { b"no\n" });
                works
            }
        };
        if works {
            return flags;
        }
    }
    vec![]
}

/// The link flags of a ThinLTO build besides `-flto=thin`: the cache, in `cache`, where the
/// linker keeps each module's optimised code, so a link after an edit optimises only what
/// the edit reaches. The system's linker, not `mold`: `mold` decides which libraries are
/// needed before link-time optimisation, so a program loaded libstdc++ for references the
/// optimiser then removed, 2 MiB, and linked no faster (T-0292). Nothing for a linker
/// chosen in `DZ_CXXFLAGS`, whose words for the cache are not known, nor on Windows.
pub(crate) fn thin_lto_link(args: &[String], cache: &Path) -> Vec<String> {
    let chosen = args.iter().any(|a| a.starts_with("-fuse-ld") || a.starts_with("--ld-path="));
    if chosen || cfg!(windows) {
        return Vec::new();
    }
    let cache = cache.display();
    // `-Xlinker`, not `-Wl,`: `-Wl,` cuts its argument at every comma, so a project in a
    // folder named `parse, 32 B` handed `ld` ` 32 B/build/c/obj/thinlto` as a file to link,
    // and the link failed (T-0498). `-Xlinker` passes one argument as it is.
    if cfg!(target_os = "macos") {
        return xlinker(&["-cache_path_lto".to_owned(), cache.to_string()]);
    }
    // GNU `ld` through LLVM's plugin, and `lld`, which takes the plugin's words too.
    xlinker(&["-plugin-opt".to_owned(), format!("cache-dir={cache}")])
}

/// Each of `args` handed to the linker by the compiler driver as one argument, whatever
/// commas or spaces it holds: `-Xlinker a -Xlinker b`, as `-Wl,a,b` is meant.
pub(crate) fn xlinker(args: &[String]) -> Vec<String> {
    args.iter().flat_map(|a| ["-Xlinker".to_owned(), a.clone()]).collect()
}

/// Does `cxx` link an empty program with `flags`? Tried in a folder of its own under `dir`.
fn links_with(cxx: &str, flags: &[String], dir: &Path) -> bool {
    let folder = dir.join(format!("linker-probe-{}", std::process::id()));
    if std::fs::create_dir_all(&folder).is_err() {
        return false;
    }
    // C, which a C++ driver compiles too.
    let source = folder.join("probe.c");
    let works = std::fs::write(&source, "int main(void) { return 0; }\n").is_ok()
        && crate::toolchain::command(cxx)
            .args(flags)
            .arg(&source)
            .arg("-o")
            .arg(folder.join("probe"))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|s| s.success());
    let _ = std::fs::remove_dir_all(&folder);
    works
}

/// Whether a link failed because Windows let nothing write the program: something has it open,
/// most often a virus scanner reading what the last link wrote (T-1555). MSVC's linker says it of
/// its output by a number, which it gives an input too, lld and GNU ld in words, and TCC in its own.
pub(crate) fn program_held(o: &std::process::Output) -> bool {
    let said = [&o.stderr, &o.stdout].map(|b| String::from_utf8_lossy(b).into_owned()).join("\n");
    cfg!(windows) && !o.status.success() && says_held(&said)
}

fn says_held(said: &str) -> bool {
    let said = said.to_lowercase();
    let refused = |l: &str| {
        l.contains("lnk1104") && (l.contains(".exe'") || l.contains(".dll'"))
            || l.contains("permission denied")
                && (l.contains("failed to write output") || l.contains("cannot open output file"))
            || l.contains("could not write") && l.contains(".exe")
    };
    said.lines().any(refused)
}

/// Runs a link, again for up to two seconds while something has the program open.
pub(crate) fn run_linker(link: &mut Command) -> std::io::Result<std::process::Output> {
    let started = std::time::Instant::now();
    loop {
        let o = link.output()?;
        if !program_held(&o) || started.elapsed() > std::time::Duration::from_secs(2) {
            return Ok(o);
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
}

/// Did the C++ compiler get as far as linking, and fail there?
///
/// Each linker says so in its own words: MSVC's `link.exe` reports `LNK2019`/`LNK1120` for
/// an unresolved symbol, the GNU and LLVM linkers "undefined reference" or "undefined
/// symbol", and every driver prints a "linker command failed" line of its own.
pub(crate) fn linker_failure(stderr: &str) -> bool {
    const MARKS: &[&str] = &[
        "LNK2001",
        "LNK2019",
        "LNK1120",
        "undefined reference",
        "undefined symbol",
        "linker command failed",
        "ld returned",
        // clang's driver, before any linker runs, when its default linker cannot do LTO.
        "LTO requires",
    ];
    MARKS.iter().any(|m| stderr.contains(m))
}

/// The library a failed link could not find, as the program named it (`SDL2` for `-lSDL2`
/// or `SDL2.lib`), if that is why it failed (T-0407). A missing library file is another
/// mistake from a missing definition, though a GNU link ends both with "ld returned", so
/// it is looked for first. Each linker says it its own way:
///
/// - GNU ld: `cannot find -lSDL2` (newer ones add `: No such file or directory`);
/// - lld: `unable to find library -lSDL2`, and mold `library not found: SDL2`;
/// - Apple's ld: `library not found for -lSDL2`, and since Xcode 15 `library 'SDL2' not found`;
/// - `link.exe`: `LNK1181: cannot open input file 'SDL2.lib'`, `LNK1104: cannot open file` where a
///   folder to look in was given, and lld-link
///   `could not open 'SDL2.lib': no such file or directory`.
pub(crate) fn missing_library(text: &str) -> Option<String> {
    // After `-l`: up to the end of the word, less a colon ld puts after it. `-l:file.a`,
    // GNU's way to name a file, keeps its own colon.
    let after_l = |rest: &str| -> Option<String> {
        let word = rest.trim_start().strip_prefix("-l")?.split_whitespace().next()?;
        let name = word.strip_suffix(':').unwrap_or(word).trim_matches(['\'', '"', '`']);
        (!name.is_empty()).then(|| name.to_owned())
    };
    // Between quotes, a `.lib` file: an object file that cannot be opened is not a library.
    let quoted_lib = |rest: &str| -> Option<String> {
        let rest = rest.trim_start().strip_prefix(['\'', '"', '`'])?;
        let file = &rest[..rest.find(['\'', '"', '`'])?];
        let name = Path::new(file).file_name()?.to_string_lossy().into_owned();
        let stem = name.strip_suffix(".lib").or_else(|| name.strip_suffix(".LIB"))?;
        Some(stem.to_owned())
    };
    for line in text.lines() {
        for mark in ["cannot find", "unable to find library", "library not found for"] {
            if let Some(name) = line.find(mark).and_then(|i| after_l(&line[i + mark.len()..])) {
                return Some(name);
            }
        }
        // mold, which a debug build links with where it is installed.
        if let Some(i) = line.find("library not found: ") {
            let name = line[i + "library not found: ".len()..].split_whitespace().next();
            if let Some(name) = name.filter(|n| !n.is_empty()) {
                return Some(name.to_owned());
            }
        }
        if let Some(i) = line.find("library '") {
            let rest = &line[i + "library '".len()..];
            if let Some(end) = rest.find("' not found") {
                return Some(rest[..end].to_owned());
            }
        }
        for mark in ["cannot open input file", "cannot open file", "could not open"] {
            if let Some(name) = line.find(mark).and_then(|i| quoted_lib(&line[i + mark.len()..])) {
                return Some(name);
            }
        }
    }
    None
}

/// Whether a failed link is missing the C library itself rather than anything the program
/// asked for (T-0347): its startup files, or `libc.so` and its kin, which on Linux come in a
/// package of their own (`libc6-dev`, `glibc-devel`) that the TCC shipped with `dz` needs
/// and a desktop install may leave out. TCC says `file 'crt1.o' not found` and `library 'm'
/// not found`; GNU ld `cannot find crt1.o` and `cannot find -lc`.
pub(crate) fn libc_missing(text: &str) -> bool {
    const LIBC: [&str; 6] = ["c", "m", "pthread", "dl", "rt", "c_nonshared"];
    if missing_library(text).is_some_and(|name| LIBC.contains(&name.as_str())) {
        return true;
    }
    text.lines().any(|line| {
        ["crt1.o", "crti.o", "crtn.o"].iter().any(|crt| line.contains(crt))
            && ["not found", "cannot find", "cannot open", "No such file"]
                .iter()
                .any(|mark| line.contains(mark))
    })
}

/// `text` with every `#line N "path"` whose path `renames` holds naming its replacement
/// instead: `std`'s pseudo-paths their real copies, and relative paths absolute ones.
pub(crate) fn with_embedded_lines(
    text: &str,
    renames: &std::collections::HashMap<String, String>,
) -> String {
    // From directive to directive, copying the text between them whole: a large program's C
    // is tens of megabytes, and looking at each of its lines was a tenth of an edit's build
    // (T-0403).
    let mut out = String::with_capacity(text.len());
    let mut copied = 0;
    let mut from = 0;
    // By its `#` alone, which is a byte search, and then its word: a search for the whole
    // `"#line "` set up for each of an edit's hundred thousand directives was most of this
    // (T-0424). A `#` is rare in C that is not a directive.
    while let Some(i) = text[from..].find('#') {
        let at = from + i;
        if !text[at..].starts_with("#line ") {
            from = at + 1;
            continue;
        }
        let start = text[..at].rfind('\n').map_or(0, |n| n + 1);
        let end = text[at..].find('\n').map_or(text.len(), |n| at + n + 1);
        from = end;
        // A directive may be indented, inside a statement expression, but is all its line.
        if !text[start..at].trim_start().is_empty() {
            continue;
        }
        let line = &text[start..end];
        let renamed = (|| {
            let rest = &text[at + "#line ".len()..end];
            let bare = line.trim_end();
            let path = rest.trim_end().split_once(' ')?.1.strip_prefix('"')?.strip_suffix('"')?;
            let real = renames.get(path)?;
            // Everything before the quoted path, which ends the line.
            let head = &bare[..bare.len() - path.len() - 2];
            Some(format!("{head}\"{real}\"\n"))
        })();
        if let Some(new_line) = renamed {
            out.push_str(&text[copied..start]);
            out.push_str(&new_line);
            copied = end;
        }
    }
    out.push_str(&text[copied..]);
    out
}

#[cfg(test)]
mod tests {
    use super::{linker_failure, missing_library, targets_mingw};

    /// A program that something has open is started once it is closed (T-1544).
    #[test]
    #[cfg(windows)]
    fn a_program_held_for_a_moment_is_run() {
        use std::os::windows::fs::OpenOptionsExt;
        let exe = std::env::temp_dir().join(format!("dz-held-{}.exe", std::process::id()));
        std::fs::copy("C:/Windows/System32/whoami.exe", &exe).unwrap();
        let hold = std::fs::OpenOptions::new().read(true).share_mode(0).open(&exe).unwrap();
        let first = std::process::Command::new(&exe).status().unwrap_err();
        assert!(super::held(&first), "{first}");
        let close = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(300));
            drop(hold);
        });
        assert!(super::run(&exe, &[]).unwrap().success());
        close.join().unwrap();
        let _ = std::fs::remove_file(&exe);
    }

    #[test]
    fn a_clang_for_mingw_is_told_by_its_target() {
        let of =
            |target: &str| format!("clang version 21.1.8\nTarget: {target}\nThread model: posix\n");
        assert!(targets_mingw(&of("x86_64-w64-windows-gnu")));
        assert!(!targets_mingw(&of("x86_64-pc-windows-msvc")));
        // Only the target counts: a folder's name says nothing.
        assert!(!targets_mingw("clang version 21\nInstalledDir: C:/mingw64/bin\n"));
    }

    /// T-0407: a missing library file is told apart from a missing definition, in each
    /// linker's words, and named as the program named it.
    #[test]
    fn a_missing_library_is_named_in_every_linkers_words() {
        let cases = [
            ("/usr/bin/ld: cannot find -lSDL2-static: No such file or directory\ncollect2: error: ld returned 1 exit status", "SDL2-static"),
            ("ld: cannot find -lSDL2-static\nclang: error: linker command failed with exit code 1", "SDL2-static"),
            ("/usr/bin/ld: cannot find -l:libtally.a: No such file or directory", ":libtally.a"),
            ("ld.lld: error: unable to find library -lSDL2", "SDL2"),
            ("mold: fatal: library not found: SDL2\ncollect2: error: ld returned 1 exit status", "SDL2"),
            ("ld: library not found for -lSDL2\nclang: error: linker command failed", "SDL2"),
            ("ld: library 'SDL2' not found\nclang: error: linker command failed", "SDL2"),
            ("LINK : fatal error LNK1181: cannot open input file 'SDL2-static.lib'", "SDL2-static"),
            ("LINK : fatal error LNK1104: cannot open file 'SDL2.lib'", "SDL2"),
            ("lld-link: error: could not open 'C:/x/lib/SDL2.lib': no such file or directory", "SDL2"),
        ];
        for (text, name) in cases {
            assert_eq!(missing_library(text).as_deref(), Some(name), "{text}");
        }
        // An unresolved symbol, and an object file that cannot be opened, are not.
        let undefined = "/usr/bin/ld: main.o: undefined reference to `SDL_Init'\ncollect2: error: ld returned 1 exit status";
        assert!(linker_failure(undefined));
        assert_eq!(missing_library(undefined), None);
        assert_eq!(
            missing_library("lld-link: error: could not open 'main.obj': no such file"),
            None
        );
    }

    /// T-1555: a program something has open, in the words each linker used of one held so, is not
    /// taken for a definition or a library that is missing.
    #[test]
    fn a_program_held_open_is_told_apart() {
        let held = [
            r"LINK : fatal error LNK1104: cannot open file 'C:\x\bin\app.exe'",
            "C:/msys64/ld.exe: cannot open output file C:/x/bin/app.exe: Permission denied\ncollect2.exe: error: ld returned 1 exit status",
            "tcc: error: could not write 'C:/x/bin/app.exe': Permission denied",
            "lld-link: error: failed to write output 'C:/x/bin/app.exe': permission denied",
        ];
        for text in held {
            assert!(super::says_held(text), "{text}");
            assert_eq!(missing_library(text), None, "{text}");
        }
        let not = [
            "LINK : fatal error LNK1104: cannot open file 'SDL2.lib'",
            "main.obj : error LNK2019: unresolved external symbol SDL_Init\napp.exe : fatal error LNK1120: 1 unresolved externals",
            "/usr/bin/ld: main.o: undefined reference to `SDL_Init'\ncollect2: error: ld returned 1 exit status",
        ];
        for text in not {
            assert!(!super::says_held(text), "{text}");
        }
    }

    /// T-0347: a link missing the C library's own files is told apart from one missing a
    /// library the program named, in TCC's words (as a machine without `libc6-dev` gave them)
    /// and GNU ld's.
    #[test]
    fn a_missing_c_library_is_told_apart() {
        let missing = [
            "tcc: error: file 'crt1.o' not found\ntcc: error: file 'crti.o' not found",
            "tcc: error: library 'm' not found",
            "tcc: error: library 'c' not found",
            "/usr/bin/ld: cannot find crt1.o: No such file or directory\n/usr/bin/ld: cannot find crti.o: No such file or directory\ncollect2: error: ld returned 1 exit status",
            "/usr/bin/ld: cannot find -lc: No such file or directory",
        ];
        for text in missing {
            assert!(super::libc_missing(text), "{text}");
        }
        let not = [
            "tcc: error: library 'SDL2' not found",
            "/usr/bin/ld: cannot find -lcurl: No such file or directory",
            "/usr/bin/ld: main.o: undefined reference to `crt1_setup'",
        ];
        for text in not {
            assert!(!super::libc_missing(text), "{text}");
        }
    }

    /// T-0347: what to install for the C library's files names each distribution's package
    /// on Linux, Xcode's tools on macOS, a release's TCC or Visual Studio on Windows, and no
    /// C compiler on Linux, since that is not what is missing. Asked of each system by name, so it means the same on every host.
    #[test]
    fn the_c_librarys_files_are_named_per_system() {
        let linux = dz_project::libc_dev_help("linux");
        for package in ["apt install libc6-dev", "dnf install glibc-devel", "pacman -S glibc"] {
            assert!(linux.contains(package), "{linux}");
        }
        assert!(!linux.contains("compiler"), "{linux}");
        assert!(dz_project::libc_dev_help("macos").contains("xcode-select --install"));
        // A machine with no Visual Studio reads the bundled TCC's headers, so one that
        // gets here has neither.
        let windows = dz_project::libc_dev_help("windows");
        assert!(windows.contains("lib/tcc/") && windows.contains("Desktop development with C++"));
    }
}
