//! A program is built again while the last one is still there: running, or held open for a
//! moment by whatever watches the disk (T-1284). Windows lets no linker write over either.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn project(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("dz_relink_{name}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(
        dir.join("dazzle.toml"),
        "[module]\nname = \"app\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\n\
         std = { open = true }\n\n[build]\noutput = \"executable\"\n",
    )
    .unwrap();
    write_main(&dir, 1);
    dir
}

/// Prints `n`, and then waits, long enough for any build here, where it is given an argument.
fn write_main(dir: &Path, n: i32) {
    let text = format!(
        "on start() {{\n    println!(\"{n}\")\n    if Process::args().len() > 1 {{\n        \
         Time::sleep(Duration::from_secs(600))\n    }}\n}}\n"
    );
    std::fs::write(dir.join("src/main.dz"), text).unwrap();
}

fn dz(dir: &Path, command: &str) -> Output {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_dz"));
    cmd.arg(command).current_dir(dir);
    for name in ["DZ_INCREMENTAL", "DZ_REGIONS", "DZ_CFLAGS", "DZ_STAMP_IDENTITY"] {
        cmd.env_remove(name);
    }
    cmd.env("DZ_CACHE_DIR", std::env::temp_dir().join("dz_reuse_cache"));
    cmd.output().expect("failed to run dz")
}

fn no_compiler() -> bool {
    let runs = |cc: &str| matches!(Command::new(cc).arg("--version").output(), Ok(o) if o.status.success());
    let none = !["cc", "clang", "gcc"].into_iter().any(runs) && std::env::var_os("DZ_CC").is_none();
    if none {
        eprintln!("skipping: no C compiler available");
    }
    none
}

fn program(dir: &Path) -> PathBuf {
    dir.join("build/c/bin").join(format!("app{}", std::env::consts::EXE_SUFFIX))
}

fn printed(out: &Output) -> String {
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

#[test]
fn a_program_that_is_running_is_built_again() {
    if no_compiler() {
        return;
    }
    let dir = project("running");
    printed(&dz(&dir, "build"));
    let mut running = Command::new(program(&dir))
        .arg("wait")
        .stdout(std::process::Stdio::null())
        .spawn()
        .expect("the program starts");
    write_main(&dir, 2);
    let second = dz(&dir, "run");
    let still = matches!(running.try_wait(), Ok(None));
    let _ = running.kill();
    let _ = running.wait();
    assert_eq!(printed(&second), "2");
    assert!(still, "the program running was left alone");

    // What it was run from is gone by the build after.
    write_main(&dir, 3);
    assert_eq!(printed(&dz(&dir, "run")), "3");
    let left: Vec<String> = std::fs::read_dir(program(&dir).parent().unwrap())
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n.contains(".old-"))
        .collect();
    assert!(left.is_empty(), "{left:?}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// As a virus scanner has it: open, letting others read it and nothing else.
#[test]
#[cfg(windows)]
fn a_program_held_open_for_a_moment_is_built_again() {
    use std::os::windows::fs::OpenOptionsExt;
    if no_compiler() {
        return;
    }
    let dir = project("held");
    printed(&dz(&dir, "build"));
    write_main(&dir, 2);
    const FILE_SHARE_READ: u32 = 1;
    let exe = program(&dir);
    let (stop, stopped) = std::sync::mpsc::channel::<()>();
    let (ready, open) = std::sync::mpsc::channel::<()>();
    let holder = std::thread::spawn(move || {
        let file = std::fs::OpenOptions::new().read(true).share_mode(FILE_SHARE_READ).open(&exe);
        let file = file.expect("the program can be read");
        ready.send(()).unwrap();
        // The note says the build has met it, and it lets go a moment later.
        let _ = stopped.recv_timeout(std::time::Duration::from_secs(120));
        drop(file);
    });
    open.recv().unwrap();
    let refused = dz(&dir, "build");
    assert!(!refused.status.success(), "nothing can replace it while it is held");
    let stderr = String::from_utf8_lossy(&refused.stderr);
    assert!(stderr.contains("another program has it open"), "{stderr}");
    stop.send(()).unwrap();
    holder.join().unwrap();
    assert_eq!(printed(&dz(&dir, "run")), "2");
    let _ = std::fs::remove_dir_all(&dir);
}
