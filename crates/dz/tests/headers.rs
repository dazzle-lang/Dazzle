//! A library's header that changes reaches the C++ wrappers in the per-user cache (spec §15.6,
//! T-0823).
//!
//! Each project imports one header and has no library source, so nothing but the wrappers can
//! be what noticed. Each has a cache of its own, as the wrappers of a
//! deleted project's path would otherwise still be there.

use std::path::PathBuf;
use std::process::Command;

struct Project {
    dir: PathBuf,
}

impl Project {
    fn new(name: &str, manifest: &str, header: &str, text: &str, main: &str) -> Project {
        let dir = std::env::temp_dir().join(format!("dz_headers_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("src")).unwrap();
        std::fs::create_dir_all(dir.join("vendor")).unwrap();
        std::fs::write(dir.join("dazzle.toml"), manifest).unwrap();
        std::fs::write(dir.join("src/main.dz"), main).unwrap();
        std::fs::write(dir.join("vendor").join(header), text).unwrap();
        Project { dir }
    }

    /// `dz run`: what the program printed, or what `dz` said when it did not build.
    fn run(&self) -> Result<String, String> {
        let out = Command::new(env!("CARGO_BIN_EXE_dz"))
            .arg("run")
            .current_dir(&self.dir)
            .env("DZ_CACHE_DIR", self.dir.join("cache"))
            .output()
            .expect("failed to run dz");
        match out.status.success() {
            true => Ok(String::from_utf8_lossy(&out.stdout).trim().to_owned()),
            false => Err(String::from_utf8_lossy(&out.stderr).into_owned()),
        }
    }

    /// The header with `from` replaced by `to`, a text of the same length, so that its size
    /// does not tell.
    fn edit(&self, header: &str, from: &str, to: &str) {
        assert_eq!(from.len(), to.len());
        let path = self.dir.join("vendor").join(header);
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains(from), "{from:?} is not in {text}");
        std::fs::write(&path, text.replace(from, to)).unwrap();
    }

    fn remove(self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn manifest(header: &str, more: &str) -> String {
    format!(
        "[module]\nname = \"app\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\n\
         lib = {{ cpp = \"lib\" }}\nstd = {{ open = true }}\n\n[cpp.libs.lib]\n\
         root = \"vendor\"\ninclude_dirs = [\".\"]\nimport = [\"{header}\"]\nkeeps = []\n{more}"
    )
}

/// T-0823: a wrapper's text only includes the header, so the object is named the same, and
/// the one there was kept and recorded as compiled from the new header.
#[test]
fn a_wrapper_is_compiled_again_when_its_cpp_header_changes() {
    let project = Project::new(
        "cpp",
        &manifest("lib.hpp", ""),
        "lib.hpp",
        "class Counter {\npublic:\n    int n;\n    Counter(int from) : n(from) {}\n    int next() { n += 001; return n; }\n};\n",
        "fn main() {\n    let mut c = lib::Counter(0)\n    let a = c.next()\n    \
         println!(\"{} {}\", a, c.next())\n}\n",
    );
    assert_eq!(project.run().unwrap(), "1 2");
    project.edit("lib.hpp", "n += 001", "n += 100");
    assert_eq!(project.run().unwrap(), "100 200");
    // The cache is what was wrong, so a build from clean said the same.
    std::fs::remove_dir_all(project.dir.join("build")).unwrap();
    assert_eq!(project.run().unwrap(), "100 200");
    project.edit("lib.hpp", "n += 100", "n += 001");
    assert_eq!(project.run().unwrap(), "1 2");
    project.remove();
}

/// A wrapper that did not compile is remembered with the headers it read, apart from an
/// object an earlier header made: neither is taken for the other. The body of a template's
/// method is compiled only where it is called, so the header is read well and only the
/// wrapper fails.
#[test]
fn a_wrapper_that_failed_is_tried_again_when_its_header_is_mended() {
    let project = Project::new(
        "failed",
        &manifest("lib.hpp", "\n[cpp.instantiate]\n\"Holder<int>\" = \"IntHolder\"\n"),
        "lib.hpp",
        "template <class T> struct Holder {\n    int n;\n    Holder(int from) : n(from) {}\n    \
         int get() { return T::none; }\n};\n",
        "fn main() {\n    let mut h = lib::IntHolder(0)\n    println!(\"{}\", h.get())\n}\n",
    );
    let refused = |when: &str| {
        let said = project.run().expect_err(when);
        assert!(said.contains("did not compile"), "{when}:\n{said}");
    };
    refused("a first build");
    refused("the failure remembered");
    project.edit("lib.hpp", "T::none", "n + 005");
    assert_eq!(project.run().unwrap(), "5", "mended");
    project.edit("lib.hpp", "n + 005", "T::none");
    refused("broken again, beside the object of the header before");
    refused("and remembered");
    project.edit("lib.hpp", "T::none", "n + 007");
    assert_eq!(project.run().unwrap(), "7", "mended again");
    project.remove();
}
