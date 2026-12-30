//! `files` and `console`: what a program ships with and how Windows starts it.

use super::*;

/// `[build] files` names files inside the project that exist: the program reads them at the
/// same paths, beside it or in its page, which a path out of the project could not have
/// (spec §3.1, T-0505, T-0716).
#[test]
fn files_names_what_the_project_has() {
    let dir = files_project("dz_files_refused", "[\"missing\", \"../elsewhere\", \"src\"]", "");
    let out = Command::new(dz()).args(["check", dir.to_str().unwrap()]).output().unwrap();
    let said = String::from_utf8_lossy(&out.stderr);
    assert_eq!(said.matches("cannot carry").count(), 2, "{said}");
    assert!(
        said.contains("`missing`") && said.contains("`../elsewhere`") && !said.contains("`src`"),
        "{said}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// A project of `name` whose `[build] files` is `files`, with `assets/text/hi.txt` and
/// `note.txt`, and a `main` of `body`.
fn files_project(name: &str, files: &str, body: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::create_dir_all(dir.join("assets/text")).unwrap();
    std::fs::write(dir.join("assets/text/hi.txt"), "hi\n").unwrap();
    std::fs::write(dir.join("note.txt"), "a note\n").unwrap();
    let table =
        if files.is_empty() { String::new() } else { format!("\n[build]\nfiles = {files}\n") };
    std::fs::write(
        dir.join("dazzle.toml"),
        format!("[module]\nname = \"{name}\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = {{ open = true }}\n{table}"),
    )
    .unwrap();
    std::fs::write(dir.join("src/main.dz"), format!("on start() {{\n{body}}}\n")).unwrap();
    dir
}

/// What a program reads with each of its files: the file's first line, or `missing`.
const READS_ITS_FILES: &str = "    for p in [\"assets/text/hi.txt\", \"note.txt\"] {
        let text = File::read_text(&Path(p)) or String(\"missing\")
        println!(\"{}\", text.trim())
    }
";

/// A desktop build copies `[build] files` beside the program, which starts in its own folder,
/// so it finds them wherever it is started from. Built again, only what changed is copied,
/// what the project no longer names is taken away, and what the program wrote there stays
/// (spec §3.1, §16.5; T-0716).
#[test]
fn a_program_finds_its_files_wherever_it_is_started() {
    let dir = files_project("dz_files_carried", "[\"assets\", \"note.txt\"]", READS_ITS_FILES);
    let build = || {
        let out = Command::new(dz()).args(["build", dir.to_str().unwrap()]).output().unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    };
    let bin = dir.join("build/c/bin");
    let exe = bin.join(if cfg!(windows) { "dz_files_carried.exe" } else { "dz_files_carried" });
    let elsewhere = std::env::temp_dir().join("dz_files_elsewhere");
    let _ = std::fs::create_dir_all(&elsewhere);
    let run = || {
        let out = Command::new(&exe).current_dir(&elsewhere).output().unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        normalise(&String::from_utf8_lossy(&out.stdout))
    };
    build();
    assert_eq!(run(), "hi\na note");
    assert!(bin.join("assets/text/hi.txt").is_file() && bin.join("note.txt").is_file());
    // A save the program wrote beside itself is its own, never the project's to take away.
    std::fs::write(bin.join("save.txt"), "kept").unwrap();
    // A file changed, and nothing else: the program is up to date, and the file is copied.
    std::fs::write(dir.join("assets/text/hi.txt"), "changed\n").unwrap();
    build();
    assert_eq!(run(), "changed\na note");
    // An entry and a file the project no longer has are taken away, with the folders left empty.
    let manifest = std::fs::read_to_string(dir.join("dazzle.toml")).unwrap();
    std::fs::write(dir.join("dazzle.toml"), manifest.replace(", \"note.txt\"", "")).unwrap();
    std::fs::create_dir_all(dir.join("assets/old")).unwrap();
    std::fs::write(dir.join("assets/old/gone.txt"), "").unwrap();
    build();
    assert!(bin.join("assets/old/gone.txt").is_file());
    std::fs::remove_dir_all(dir.join("assets/old")).unwrap();
    build();
    assert_eq!(run(), "changed\nmissing");
    assert!(!bin.join("note.txt").exists() && !bin.join("assets/old").exists());
    assert_eq!(std::fs::read_to_string(bin.join("save.txt")).unwrap(), "kept");
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&elsewhere);
}

/// A program that names no `files` starts where it is started, as a tool that reads the
/// paths it is given must (spec §3.1, T-0716).
#[test]
fn a_program_without_files_starts_where_it_is_started() {
    let dir = files_project("dz_files_none", "", READS_ITS_FILES);
    let out = Command::new(dz()).args(["build", dir.to_str().unwrap()]).output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let exe = dir.join("build/c/bin").join(if cfg!(windows) {
        "dz_files_none.exe"
    } else {
        "dz_files_none"
    });
    let out = Command::new(&exe).current_dir(&dir).output().unwrap();
    assert_eq!(normalise(&String::from_utf8_lossy(&out.stdout)), "hi\na note");
    assert!(!dir.join("build/c/bin/assets").exists());
    let _ = std::fs::remove_dir_all(&dir);
}

/// A file or folder of `files` named as the program is would be copied over it: the build
/// says so rather than overwrite either (T-0716).
#[test]
fn files_may_not_be_where_the_program_is() {
    let dir = files_project("dz_files_clash", "[\"dz_files_clash\"]", "");
    let clash = if cfg!(windows) { "dz_files_clash.exe" } else { "dz_files_clash" };
    std::fs::create_dir_all(dir.join(clash)).unwrap();
    std::fs::write(dir.join(clash).join("x.txt"), "").unwrap();
    let manifest = std::fs::read_to_string(dir.join("dazzle.toml")).unwrap();
    std::fs::write(
        dir.join("dazzle.toml"),
        manifest.replace("\"dz_files_clash\"]", &format!("\"{clash}\"]")),
    )
    .unwrap();
    let out = Command::new(dz()).args(["build", dir.to_str().unwrap()]).output().unwrap();
    let said = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success() && said.contains("would be copied where the program"), "{said}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A project of `name` whose manifest ends with `tables`, and a `main` that prints.
fn console_project(name: &str, tables: &str) -> PathBuf {
    let dir = files_project(name, "", "    println!(\"hello\")\n");
    let manifest = std::fs::read_to_string(dir.join("dazzle.toml")).unwrap();
    std::fs::write(dir.join("dazzle.toml"), format!("{manifest}\n{tables}\n")).unwrap();
    dir
}

/// `console` is true or false, and only `[build.target.windows]` has it: no other system
/// opens a console window beside a program's own. Both are said on every system (spec §3.1,
/// T-0538).
#[test]
fn console_belongs_to_windows() {
    let dir = console_project(
        "dz_console_refused",
        "[build]\nconsole = false\n\n[build.target.windows]\nconsole = \"no\"",
    );
    let out = Command::new(dz()).args(["check", dir.to_str().unwrap()]).output().unwrap();
    let said = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success(), "{said}");
    assert!(said.contains("belongs in `[build.target.windows]`, not `[build]`"), "{said}");
    assert!(said.contains("`build.target.windows.console` must be true or false"), "{said}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A program of no console is entered through `WinMain` on Windows, which its C has only
/// then, and elsewhere is the same program (spec §3.1, §16.5; T-0538).
#[test]
fn a_program_of_no_console_has_a_winmain() {
    let has_winmain = |name: &str, tables: &str| {
        let dir = console_project(name, tables);
        let out = Command::new(dz()).args(["c", dir.to_str().unwrap()]).output().unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        let c = std::fs::read_dir(dir.join("build/c"))
            .unwrap()
            .flatten()
            .filter(|e| e.path().extension().is_some_and(|x| x == "c"))
            .any(|e| std::fs::read_to_string(e.path()).unwrap().contains("int __stdcall WinMain("));
        let _ = std::fs::remove_dir_all(&dir);
        c
    };
    assert!(has_winmain("dz_console_none", "[build.target.windows]\nconsole = false"));
    assert!(!has_winmain("dz_console_kept", ""));
}

/// On Windows, `console = false` links the program for the GUI subsystem, which the PE
/// header's `Subsystem` says: 2, where a console program's is 3. Started with its streams, as
/// `dz run` starts it, it still writes to them (spec §3.1, T-0538). Run with every compiler
/// CI's Windows rows name.
#[test]
#[cfg(windows)]
fn a_program_of_no_console_is_a_gui_program() {
    let subsystem = |name: &str, tables: &str| {
        let dir = console_project(name, tables);
        let out = Command::new(dz()).args(["build", dir.to_str().unwrap()]).output().unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        let exe = dir.join("build/c/bin").join(format!("{name}.exe"));
        let run = Command::new(&exe).output().unwrap();
        assert_eq!(normalise(&String::from_utf8_lossy(&run.stdout)), "hello");
        let pe = std::fs::read(&exe).unwrap();
        let at = u32::from_le_bytes(pe[0x3C..0x40].try_into().unwrap()) as usize;
        // The signature, the file header's 20 bytes, then the optional header, whose
        // `Subsystem` is 68 bytes in, in PE32 and PE32+ alike.
        let subsystem = u16::from_le_bytes(pe[at + 24 + 68..at + 24 + 70].try_into().unwrap());
        let _ = std::fs::remove_dir_all(&dir);
        subsystem
    };
    assert_eq!(subsystem("dz_gui_none", "[build.target.windows]\nconsole = false"), 2);
    assert_eq!(subsystem("dz_gui_kept", ""), 3);
}
