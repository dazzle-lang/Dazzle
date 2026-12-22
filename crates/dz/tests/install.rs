//! The installers, `install/install.sh` and `install/install.ps1`, run against a release made
//! here (T-0822). What downloads is stood in for, so they are run as a user runs them, with no
//! network.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn script(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../install").join(name)
}

struct Sandbox(PathBuf);

impl Sandbox {
    fn new(tag: &str) -> Sandbox {
        let dir = std::env::temp_dir().join(format!("dz_install_{tag}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Sandbox(dir)
    }

    fn write(&self, path: &str, text: &str) {
        let p = self.0.join(path);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    }

    fn read(&self, path: &str) -> Option<String> {
        std::fs::read_to_string(self.0.join(path)).ok()
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn text(out: &Output) -> String {
    format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr))
}

/// What each system's installer is held to. `install` installs a release holding the named
/// files, each with the text given, into `home` of the sandbox.
fn holds(s: &Sandbox, exe: &str, install: impl Fn(&[(&str, &str)]) -> Output) {
    let dz = format!("bin/{exe}");
    // Every release holds the program and a header; `extra` is a third file.
    let release = |version: &str, extra: &str| {
        let mut files = vec![(dz.as_str(), version), ("lib/clang/23/include/a.h", version)];
        files.extend((!extra.is_empty()).then_some((extra, version)));
        install(&files)
    };
    let installs = |version: &str, extra: &str| {
        let out = release(version, extra);
        assert!(out.status.success(), "{}", text(&out));
        assert!(s.read(&format!("home/{dz}")).unwrap().contains(version));
        // Beside other programs, which stay.
        assert_eq!(s.read("home/bin/mine").as_deref(), Some("mine"));
        assert_eq!(s.read("home/lib/other/x").as_deref(), Some("other"));
    };
    let gone = "lib/clang/23/include/gone.h";

    s.write("home/bin/mine", "mine");
    s.write("home/lib/other/x", "other");
    installs("one", gone);
    assert!(s.read(&format!("home/{gone}")).is_some());

    // Again: what the release no longer has goes, and nothing else.
    installs("two", "");
    assert_eq!(s.read(&format!("home/{gone}")), None);

    // An install older than the list of files.
    std::fs::remove_file(s.0.join("home/.dazzle-files")).unwrap();
    installs("three", "");

    // A file in the way that is not Dazzle's stops it, with nothing changed.
    let out = release("four", "lib/other/x");
    assert!(!out.status.success(), "{}", text(&out));
    assert!(text(&out).contains("DAZZLE_HOME"), "{}", text(&out));
    assert_eq!(s.read("home/lib/other/x").as_deref(), Some("other"));
    assert!(s.read(&format!("home/{dz}")).unwrap().contains("three"));

    // The same where nothing was ever installed.
    std::fs::rename(s.0.join("home"), s.0.join("before")).unwrap();
    s.write("home/lib/other/x", "other");
    assert!(!release("four", "lib/other/x").status.success());
    assert_eq!(s.read("home/lib/other/x").as_deref(), Some("other"));
    assert_eq!(s.read(&format!("home/{dz}")), None);
}

#[cfg(unix)]
#[test]
fn the_shell_installer_deletes_only_what_it_installed() {
    use std::os::unix::fs::PermissionsExt;
    let target = match (std::env::consts::ARCH, std::env::consts::OS) {
        ("aarch64", "macos") => "aarch64-macos",
        ("x86_64", "linux") => "x86_64-linux",
        ("aarch64", "linux") => "aarch64-linux",
        _ => return eprintln!("skipping: there is no release for this system"),
    };
    let s = Sandbox::new("sh");
    // `curl … -o FILE URL`, whose URL's last part is a file here.
    s.write("tools/curl", "#!/bin/sh\nfor url; do :; done\ncp \"$RELEASE/${url##*/}\" \"$5\"\n");
    let run_it = |p: &Path| {
        std::fs::set_permissions(p, std::fs::Permissions::from_mode(0o755)).unwrap();
    };
    run_it(&s.0.join("tools/curl"));
    holds(&s, "dz", |files| {
        let name = format!("dazzle-{target}");
        let _ = std::fs::remove_dir_all(s.0.join("release"));
        for (path, version) in files {
            s.write(&format!("release/{name}/{path}"), &format!("#!/bin/sh\necho {version}\n"));
        }
        run_it(&s.0.join(format!("release/{name}/bin/dz")));
        let release = s.0.join("release");
        let sh = |cmd: &str| {
            let out = Command::new("sh").arg("-c").arg(cmd).current_dir(&release).output();
            let out = out.unwrap();
            assert!(out.status.success(), "{}", text(&out));
        };
        sh(&format!("tar -czf {name}.tar.gz {name}"));
        sh(&format!(
            "(sha256sum {name}.tar.gz 2>/dev/null || shasum -a 256 {name}.tar.gz) >SHA256SUMS"
        ));
        let path = std::env::var_os("PATH").unwrap_or_default();
        let mut paths = vec![s.0.join("tools")];
        paths.extend(std::env::split_paths(&path));
        Command::new("sh")
            .arg(script("install.sh"))
            .env("PATH", std::env::join_paths(paths).unwrap())
            .env("RELEASE", &release)
            .env("HOME", &s.0)
            .env("DAZZLE_HOME", s.0.join("home"))
            .env("DAZZLE_NO_MODIFY_PATH", "1")
            .env_remove("DAZZLE_VERSION")
            .output()
            .unwrap()
    });
}

/// The one for Windows, whose functions are called as they are written: a `dz.exe` that runs
/// would have to be built, so what comes after the files are placed is left out.
#[cfg(windows)]
#[test]
fn the_powershell_installer_deletes_only_what_it_installed() {
    let s = Sandbox::new("ps");
    let source = std::fs::read_to_string(script("install.ps1")).unwrap();
    let (functions, _) = source.rsplit_once("Install-Dazzle").unwrap();
    std::fs::write(
        s.0.join("place.ps1"),
        format!(
            "param($new, $to)\n$ErrorActionPreference = 'Stop'\n{functions}\n\
             try {{ Move-DazzleFiles $new $to }} catch {{ Write-Host $_; exit 1 }}\n"
        ),
    )
    .unwrap();
    holds(&s, "dz.exe", |files| {
        let _ = std::fs::remove_dir_all(s.0.join("new"));
        for (path, version) in files {
            s.write(&format!("new/{path}"), version);
        }
        Command::new("powershell")
            .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-File"])
            .arg(s.0.join("place.ps1"))
            .arg(s.0.join("new"))
            .arg(s.0.join("home"))
            .output()
            .unwrap()
    });
}
