//! `std`'s C is lowered once for every program (T-1578): the first build of a program takes the
//! pieces another left in the per-user cache. Every build here runs under
//! `DZ_INCREMENTAL=verify`, which lowers the whole program as well and fails if any file
//! differs, and which says when `std`'s pieces came from the cache.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const TAKEN: &str = "`std`'s C was another program's";

/// A cache of its own, and copies of programs from `tests/run` to build with it.
struct Bench {
    dir: PathBuf,
}

impl Bench {
    fn new(name: &str) -> Bench {
        let dir = std::env::temp_dir().join(format!("dz_std_pieces_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Bench { dir }
    }

    /// The program `tests/run/<name>`, copied the first time it is asked for.
    fn program(&self, name: &str) -> PathBuf {
        let to = self.dir.join(name);
        if !to.exists() {
            let from = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/run").join(name);
            copy(&from, &to);
        }
        to
    }

    fn dz(&self, args: &[&str], program: &Path, set: &[(&str, &str)]) -> Output {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_dz"));
        cmd.arg(args[0]).arg(program).args(&args[1..]);
        for name in ["DZ_REGIONS", "DZ_CFLAGS", "DZ_STAMP_IDENTITY"] {
            cmd.env_remove(name);
        }
        cmd.env("DZ_INCREMENTAL", "verify").env("DZ_CACHE_DIR", self.dir.join("cache"));
        cmd.envs(set.iter().copied()).output().expect("failed to run dz")
    }

    /// Builds `name` from clean, and says whether `std`'s pieces came from the cache.
    fn takes(&self, name: &str, args: &[&str], set: &[(&str, &str)]) -> bool {
        let program = self.program(name);
        let _ = std::fs::remove_dir_all(program.join("build"));
        let out = self.dz(&[&["build"], args].concat(), &program, set);
        let said = String::from_utf8_lossy(&out.stderr).into_owned();
        assert!(out.status.success(), "{name} {args:?} does not build:\n{said}");
        said.contains(TAKEN)
    }

    /// The files of `std`'s pieces in the cache.
    fn kept(&self) -> Vec<PathBuf> {
        let folders = std::fs::read_dir(self.dir.join("cache/c")).into_iter().flatten().flatten();
        folders.map(|d| d.path().join("pieces")).filter(|p| p.is_file()).collect()
    }
}

impl Drop for Bench {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap().flatten() {
        let (path, name) = (entry.path(), entry.file_name());
        if path.is_dir() {
            if name != "build" {
                copy(&path, &to.join(name));
            }
        } else {
            std::fs::copy(&path, to.join(name)).unwrap();
        }
    }
}

/// Adds a function to a program's `main.dz`, or changes the one added.
fn edit(program: &Path, n: i32) {
    let main = program.join("src/main.dz");
    let text = std::fs::read_to_string(&main).unwrap();
    let before = text.split("\nfn added_by_the_test()").next().unwrap();
    let added = format!("{before}\nfn added_by_the_test() -> i32 {{\n    return {n}\n}}\n");
    std::fs::write(&main, added).unwrap();
}

#[test]
fn a_program_takes_std_from_the_one_before_it() {
    let bench = Bench::new("second");
    assert!(!bench.takes("argorder", &[], &[]), "the first build has nothing to take");
    assert_eq!(bench.kept().len(), 1);
    assert!(bench.takes("argorder", &[], &[]));
    assert!(bench.takes("inherit", &[], &[]));

    // What it built runs, and an edit after it keeps `std` from its own last build.
    let program = bench.program("inherit");
    let out = bench.dz(&["run"], &program, &[]);
    let expected = std::fs::read_to_string(program.join("expected.txt")).unwrap();
    let printed = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    assert_eq!(printed, expected.replace("\r\n", "\n"));
    for n in [1, 2, 3] {
        edit(&program, n);
        let out = bench.dz(&["build"], &program, &[]);
        let said = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success() && !said.contains(TAKEN), "edit {n}:\n{said}");
    }
    assert_eq!(bench.kept().len(), 1);
}

/// A program is built without the parts of `std` it does not name (T-1614), and what is said of a
/// name that is near one of theirs is the same.
#[test]
fn a_misspelt_name_of_a_part_left_out_has_its_hint() {
    let bench = Bench::new("hint");
    let program = bench.program("argorder");
    let main = program.join("src/main.dz");
    let text = std::fs::read_to_string(&main).unwrap();
    std::fs::write(
        &main,
        format!("{text}\nstruct Kept {{ n: i32 }}\n\nimpl Serialise for Kept {{}}\n"),
    )
    .unwrap();
    let out = bench.dz(&["build"], &program, &[]);
    let said = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success() && said.contains("`Serialize`"), "{said}");
}

/// Its types are numbered as it names them, and none of `std`'s own functions names one.
#[test]
fn a_program_that_reads_the_type_table_leaves_and_takes_std_too() {
    let bench = Bench::new("reflect");
    assert!(!bench.takes("reflect", &[], &[]));
    assert!(bench.takes("argorder", &[], &[]));
    assert!(bench.takes("reflect", &[], &[]));
}

/// Another kind of build, another `dz`, and a program whose parallel code makes counts atomic.
#[test]
fn what_std_is_built_for_has_pieces_of_its_own() {
    let bench = Bench::new("kinds");
    assert!(!bench.takes("argorder", &[], &[]));
    assert!(!bench.takes("argorder", &["--track-memory"], &[]));
    assert!(!bench.takes("argorder", &[], &[("DZ_REGIONS", "0")]));
    assert!(!bench.takes("argorder", &[], &[("DZ_STAMP_IDENTITY", "another dz")]));
    assert!(!bench.takes("parallel_rc", &[], &[]));
    assert_eq!(bench.kept().len(), 5);
    assert!(bench.takes("argorder", &["--track-memory"], &[]));
    assert!(bench.takes("argorder", &[], &[("DZ_REGIONS", "0")]));
    assert!(bench.takes("parallel_rc", &[], &[]));
    assert!(bench.takes("argorder", &[], &[]));
}

#[test]
fn damaged_pieces_are_made_again() {
    let bench = Bench::new("damaged");
    assert!(!bench.takes("argorder", &[], &[]));
    let [file] = &bench.kept()[..] else { panic!("one file of pieces") };
    let whole = std::fs::read(file).unwrap();
    std::fs::write(file, &whole[..whole.len() / 2]).unwrap();
    assert!(!bench.takes("argorder", &[], &[]));
    assert_eq!(std::fs::read(file).unwrap(), whole);
    assert!(bench.takes("argorder", &[], &[]));
}

/// `dz test` leaves no records of its own, and lowered all of `std` on every run.
#[test]
fn the_tests_of_a_program_take_std_from_its_build() {
    let bench = Bench::new("tests");
    assert!(!bench.takes("tests", &[], &[]));
    let program = bench.program("tests");
    let out = bench.dz(&["test"], &program, &[]);
    let said = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success() && said.contains(TAKEN), "{said}");
    assert_eq!(bench.kept().len(), 1);
}

#[test]
fn a_build_that_reuses_nothing_leaves_nothing() {
    let bench = Bench::new("off");
    assert!(!bench.takes("argorder", &[], &[("DZ_INCREMENTAL", "0")]));
    assert!(bench.kept().is_empty());
}

/// Every drop is timed in the glue, where one that nothing calls was written by a build that
/// lowered the module that asked for it, and not by one that kept it.
#[test]
fn a_profiled_build_writes_the_same_glue_whatever_it_kept() {
    let bench = Bench::new("profile");
    assert!(!bench.takes("argorder", &["--profile"], &[]));
    assert!(bench.takes("argorder", &["--profile"], &[]));
    let program = bench.program("argorder");
    for n in [1, 2] {
        edit(&program, n);
        let out = bench.dz(&["build", "--profile"], &program, &[]);
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    }
}
