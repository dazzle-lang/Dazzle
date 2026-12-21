//! `[build] output = "static-lib"` and `"shared-lib"` (spec §3.1, §15.5; T-0083): the objects
//! a build made, put in an archive or linked into a shared library in `build/`, with the C
//! header beside it. What the C holds in place of `main` is `dz_c`'s `header.rs`.

use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use dz_project::{OutputKind, Workspace};

use crate::toolchain;

/// Whether objects of `cc` are for Windows' own linker, `link.exe`'s, whose archives and
/// import libraries are `.lib`: MSVC's, and clang's unless it targets MinGW.
fn windows_lib(cc: &str) -> bool {
    if !cfg!(windows) {
        return false;
    }
    if toolchain::is_msvc(cc) {
        return true;
    }
    if crate::build::is_gcc(cc) {
        return false;
    }
    let target = toolchain::command(cc).arg("-dumpmachine").output();
    !target.is_ok_and(|o| {
        let t = String::from_utf8_lossy(&o.stdout).into_owned();
        t.contains("gnu") || t.contains("mingw")
    })
}

/// What the library is called: as each system's linkers look for it, so `-lengine` finds it.
pub fn file_name(name: &str, kind: OutputKind, cc: &str) -> String {
    match kind {
        OutputKind::StaticLib if windows_lib(cc) => format!("{name}.lib"),
        OutputKind::StaticLib => format!("lib{name}.a"),
        _ if cfg!(windows) => format!("{name}.dll"),
        _ if cfg!(target_os = "macos") => format!("lib{name}.dylib"),
        _ => format!("lib{name}.so"),
    }
}

/// The import library a program on Windows links to call the DLL `dll`.
fn import_library(dll: &Path, cc: &str) -> PathBuf {
    let stem = dll.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    dll.with_file_name(if windows_lib(cc) {
        format!("{stem}.lib")
    } else {
        format!("lib{stem}.dll.a")
    })
}

/// The header of the library `name`, beside it in `dir`.
pub fn header_path(dir: &Path, name: &str) -> PathBuf {
    dir.join(format!("{name}.h"))
}

/// Whether everything a build of the library `file` leaves is still there: its stamp records
/// the library alone.
pub fn complete(file: &Path) -> bool {
    let Some(dir) = file.parent() else { return false };
    let name = file.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let bare = name.strip_prefix("lib").unwrap_or(&name);
    // A module may itself be named `libsomething`.
    let header = header_path(dir, &name).is_file() || header_path(dir, bare).is_file();
    let dll = file.extension().is_some_and(|e| e == "dll");
    let import =
        [format!("{name}.lib"), format!("lib{name}.dll.a")].iter().any(|n| dir.join(n).is_file());
    header && (!dll || import)
}

/// Writes the header, unless it is there already as it would be written: a C program's build
/// goes by its time.
pub fn write_header(dir: &Path, header: &(String, String)) -> Result<PathBuf, ExitCode> {
    let path = dir.join(&header.0);
    if std::fs::read_to_string(&path).is_ok_and(|old| old == header.1) {
        return Ok(path);
    }
    match std::fs::create_dir_all(dir).and_then(|()| std::fs::write(&path, &header.1)) {
        Ok(()) => Ok(path),
        Err(e) => {
            eprintln!("error: cannot write {}: {e}", path.display());
            Err(ExitCode::FAILURE)
        }
    }
}

/// What every object of a library is compiled with, its C libraries' included: code that runs
/// at any address, which a shared library is made of and most systems' programs are too, and
/// in a shared library, no name shown but those marked. Windows' code needs neither.
pub fn object_flags(kind: OutputKind, cc: &str) -> Vec<String> {
    if cfg!(windows) || toolchain::is_msvc(cc) {
        return Vec::new();
    }
    let mut flags = vec!["-fPIC".to_owned()];
    if kind == OutputKind::SharedLib {
        flags.push("-fvisibility=hidden".into());
    }
    flags
}

/// What makes the link of `file` a shared library's, through GCC's or clang's driver.
pub fn shared_flags(file: &Path, cc: &str) -> Vec<std::ffi::OsString> {
    let name = file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let mut flags: Vec<std::ffi::OsString> = Vec::new();
    if cfg!(target_os = "macos") {
        // Looked for where the program that links it says its libraries are.
        flags.push("-dynamiclib".into());
        flags.push(format!("-Wl,-install_name,@rpath/{name}").into());
    } else {
        flags.push("-shared".into());
        if cfg!(windows) {
            // clang for `link.exe` writes the import library beside the DLL by itself.
            if !windows_lib(cc) {
                flags.push("-static-libgcc".into());
                flags.push("-Xlinker".into());
                flags.push("--out-implib".into());
                flags.push("-Xlinker".into());
                flags.push(import_library(file, cc).into_os_string());
            }
        } else {
            flags.push(format!("-Wl,-soname,{name}").into());
        }
    }
    flags
}

/// The same for `link.exe`, after `/link`.
pub fn shared_msvc_flags(file: &Path, cc: &str) -> Vec<std::ffi::OsString> {
    let mut import = std::ffi::OsString::from("/IMPLIB:");
    import.push(import_library(file, cc));
    vec!["/DLL".into(), import]
}

/// The program that makes archives for `cc`: `lib.exe` for MSVC, else what the compiler's own
/// driver names, LLVM's for a clang that has one beside it, else `ar`.
fn archiver(cc: &str) -> Command {
    if toolchain::is_msvc(cc) {
        return toolchain::command_for(cc, "lib.exe");
    }
    let named = |tool: &str| -> Option<String> {
        let out = toolchain::command(cc).arg(format!("-print-prog-name={tool}")).output().ok()?;
        let path = String::from_utf8_lossy(&out.stdout).trim().to_owned();
        // A tool it does not find it gives back by its name alone.
        Path::new(&path).is_absolute().then_some(path)
    };
    // GCC beside an LLVM on the path must not take its archiver: only clang is asked for it.
    let llvm = if crate::build::is_gcc(cc) { None } else { named("llvm-ar") };
    let found = llvm.or_else(|| named("ar")).filter(|p| Path::new(p).is_file());
    // On Windows the driver may leave the extension out.
    Command::new(found.unwrap_or_else(|| "ar".to_owned()))
}

/// Puts `objects` in the archive `file`.
pub fn archive(cc: &str, objects: &[PathBuf], file: &Path, rsp: &Path) -> Result<(), ExitCode> {
    // Made anew: `ar` adds to an archive that is there, and an object the project no longer
    // has would stay in it.
    if let Err(e) = std::fs::remove_file(file) {
        if e.kind() != std::io::ErrorKind::NotFound {
            eprintln!("error: cannot replace {}: {e}", file.display());
            return Err(ExitCode::FAILURE);
        }
    }
    let mut c = archiver(cc);
    if toolchain::is_msvc(cc) {
        let mut out = std::ffi::OsString::from("/OUT:");
        out.push(file);
        c.arg("/NOLOGO").arg(out);
    } else {
        c.arg("rcs").arg(file);
    }
    c.args(objects);
    let tool = c.get_program().to_string_lossy().into_owned();
    let mut c = match toolchain::fit_line(c, cc, rsp) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("error: cannot write {}: {e}", rsp.display());
            return Err(ExitCode::FAILURE);
        }
    };
    match c.output() {
        Ok(o) if o.status.success() => Ok(()),
        Ok(o) => {
            eprintln!(
                "error: `{tool}` could not make {}:\n{}{}",
                file.display(),
                String::from_utf8_lossy(&o.stdout),
                String::from_utf8_lossy(&o.stderr)
            );
            Err(ExitCode::FAILURE)
        }
        Err(e) => {
            eprintln!(
                "error: cannot run `{tool}`, which makes the archive a static library is: {e}\n  \
                 = help: it comes with a C compiler's tools (binutils, LLVM or Visual Studio)"
            );
            Err(ExitCode::FAILURE)
        }
    }
}

/// What a program that links the static library must link too, which an archive cannot say:
/// the C++ runtime, the system libraries the recipes name, and the maths.
pub fn also_links(ws: &Workspace, cpp: bool) -> Vec<String> {
    let inputs = ws.link_inputs();
    let mut out: Vec<String> = Vec::new();
    if cpp {
        out.push("the C++ runtime".to_owned());
    }
    out.extend(inputs.libs.iter().map(|l| format!("`{l}`")));
    out.extend(inputs.frameworks.iter().map(|f| format!("the framework `{f}`")));
    if cfg!(not(windows)) {
        out.push("`m`".to_owned());
        out.push("`pthread`".to_owned());
    }
    out
}

/// Why this library cannot be built, when it cannot: what only a program has.
pub fn refused(ws: &Workspace) -> Option<String> {
    let root = ws.module(ws.root);
    (!root.build.files.is_empty()).then(|| {
        "`[build] files` go with a program, which is started beside them; a library reads files \
         where the program that calls it does (spec §15.5)"
            .to_owned()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_library_is_whole_with_its_header() {
        let dir = std::env::temp_dir().join(format!("dz_library_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let a = dir.join("libengine.a");
        assert!(!complete(&a));
        std::fs::write(dir.join("engine.h"), "").unwrap();
        assert!(complete(&a));
        let dll = dir.join("engine.dll");
        assert!(!complete(&dll), "no import library");
        std::fs::write(dir.join("engine.lib"), "").unwrap();
        assert!(complete(&dll));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
