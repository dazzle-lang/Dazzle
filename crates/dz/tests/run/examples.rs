//! The examples and the bindings they fetch.

use super::*;

/// The examples, guarded. Most open a window or an audio device, so none can carry an
/// `expected.txt`; without this, M7b's own criterion would go
/// untested — a break in `import cpp`, in a `[cpp.libs]` recipe, in the single-header
/// `header =` form, in callbacks or in `[cpp.instantiate]` would pass green — and an
/// example could rot unnoticed, as the pre-spec sketches once did. `dz build` exercises
/// all of it — libclang reading the headers, the library's own sources compiling, the link
/// — and stops short of the window.
#[test]
fn every_example_builds() {
    if c_compiler().is_none() {
        eprintln!("skipping: no C compiler available");
        return;
    }
    let found = example_projects();
    assert!(found.len() >= 3, "expected the examples under examples/, found {found:?}");
    // The libraries are fetched with git by `dz build` itself, at the commits each example's
    // `dazzle.lock` pins (spec §15.1), so the first run needs the network.
    for (name, dir) in found {
        if needs_cmake(&dir) && !have_cmake() {
            eprintln!("skipping {name}: it builds a library with CMake, which is not installed");
            continue;
        }
        // One that runs without a window, such as `jolt`, says what it prints in an
        // `expected.txt`, and is run too (T-0010).
        let expected = std::fs::read_to_string(dir.join("expected.txt")).ok();
        let verb = if expected.is_some() { "run" } else { "build" };
        let out = Command::new(dz())
            .args([verb, dir.to_str().unwrap()])
            .output()
            .expect("failed to run dz");
        let said = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "{name}: dz {verb} failed\n{said}{}", packages(&said));
        if let Some(expected) = expected {
            assert_eq!(
                normalise(&String::from_utf8_lossy(&out.stdout)),
                normalise(&expected),
                "{name}: its output is not its expected.txt"
            );
        }
    }
}

/// raylib's binding, `dazzle-lang/raylib` at the commit `examples/raylib` pins, checks with
/// nothing but what awaits review, and passes its own tests: its vector methods, which need
/// no window (T-0685, spec §15.2). It is held here as well as in its own repository because
/// it is a change to `dz` that would break it.
#[test]
fn the_raylib_binding_checks_and_passes_its_tests() {
    binding_checks_and_passes_its_tests("examples/raylib", "https://github.com/dazzle-lang/raylib");
}

/// SDL 2's binding, `dazzle-lang/sdl2` at the commit `examples/imgui` pins, as raylib's
/// (T-0740): its tests run on SDL's `dummy` video driver, which needs no display.
#[test]
fn the_sdl2_binding_checks_and_passes_its_tests() {
    binding_checks_and_passes_its_tests("examples/imgui", "https://github.com/dazzle-lang/sdl2");
}

/// Dear ImGui's binding, `dazzle-lang/imgui` at the commit `examples/imgui` pins, as raylib's
/// (T-0741): its tests run frames headless, with no backend.
#[test]
fn the_imgui_binding_checks_and_passes_its_tests() {
    binding_checks_and_passes_its_tests("examples/imgui", "https://github.com/dazzle-lang/imgui");
}

/// The binding at `url`, at the commit the example at `example` pins, checks with nothing but
/// what awaits review, and `dz test` passes on it, in a copy so its build is not written into
/// the checkout.
/// What to install, where a build stopped at a header of the system's own: a window needs
/// OpenGL's and X11's, which a Linux machine need not have (T-0869).
fn packages(said: &str) -> &'static str {
    let missing = |what: &str| {
        said.lines().any(|l| {
            l.contains(what) && l.contains("o such file") || {
                l.contains(what) && (l.contains("file not found") || l.contains("Could NOT find"))
            }
        })
    };
    if cfg!(target_os = "linux") && ["GL/", "X11"].iter().any(|w| missing(w)) {
        "\nOpenGL's or X11's headers are not installed. On Debian and Ubuntu: sudo apt-get install \
         libgl1-mesa-dev libx11-dev libxrandr-dev libxinerama-dev libxcursor-dev libxi-dev \
         libxext-dev libxfixes-dev libxss-dev libxtst-dev"
    } else {
        ""
    }
}

fn binding_checks_and_passes_its_tests(example: &str, url: &str) {
    if c_compiler().is_none() {
        eprintln!("skipping: no C compiler available");
        return;
    }
    let example = repo_root().join(example);
    let out = Command::new(dz()).args(["fetch", example.to_str().unwrap()]).output().unwrap();
    assert!(out.status.success(), "dz fetch failed\n{}", String::from_utf8_lossy(&out.stderr));
    let pins = locked(&example);
    let (_, commit) = pins.iter().find(|(u, _)| u == url).expect("the example pins the binding");
    let checkout = dz_project::fetch::checkout_dir(&example, url, commit);
    let name = url.rsplit('/').next().unwrap();
    let dir = std::env::temp_dir().join(format!("dz_{name}_binding_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    copy_tree(&checkout, &dir);
    let out = Command::new(dz()).args(["check", dir.to_str().unwrap()]).output().unwrap();
    let said = String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(out.status.success() && !said.contains("error["), "{said}");
    let other = said.matches("warning[").count() - said.matches("warning[DZ0328]").count();
    assert_eq!(other, 0, "a warning other than one awaiting review\n{said}");
    let out = Command::new(dz()).args(["test", dir.to_str().unwrap()]).output().unwrap();
    let said = String::from_utf8_lossy(&out.stderr);
    assert!(
        out.status.success(),
        "dz test failed\n{}{said}{}",
        String::from_utf8_lossy(&out.stdout),
        packages(&said)
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// Every example whose library has a recipe for the web builds for the web (T-0504, T-0506):
/// breakout and the roguelike, raylib through Emscripten, the roguelike with threads. Ignored
/// without Emscripten, and run by CI's `web` job; what each does in a page was checked by
/// hand, in Firefox.
#[test]
#[ignore]
fn every_web_example_builds_for_the_web() {
    // An example's raylib recipe is its binding's, fetched with git, and read from a
    // checkout a fresh machine has only once something fetched it: fetching for the web is
    // the work the build below starts with.
    for (name, dir) in example_projects() {
        let text = std::fs::read_to_string(dir.join("dazzle.toml")).unwrap_or_default();
        if text.contains("{ git = \"") {
            let out = Command::new(dz())
                .args(["fetch", "--target", "web", dir.to_str().unwrap()])
                .output()
                .unwrap();
            assert!(
                out.status.success(),
                "{name}: dz fetch --target web failed\n{}",
                String::from_utf8_lossy(&out.stderr)
            );
        }
    }
    let web: Vec<(String, PathBuf)> = example_projects()
        .into_iter()
        .filter(|(_, dir)| manifests(dir).iter().any(|m| m.contains(".target.web]")))
        .collect();
    let names: Vec<&str> = web.iter().map(|(name, _)| name.as_str()).collect();
    assert!(names.contains(&"breakout") && names.contains(&"roguelike"), "{names:?}");
    for (name, dir) in web {
        let out = Command::new(dz())
            .args(["build", "--target", "web", dir.to_str().unwrap()])
            .output()
            .expect("failed to run dz");
        assert!(
            out.status.success(),
            "{name}: dz build --target web failed\n{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let page = dir.join("build/web/index.html");
        assert!(page.is_file(), "{name}: no {}", page.display());
    }
}
