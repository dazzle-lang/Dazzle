//! A build's target (spec §12.10, D-0157): a build for the web has `OS_WEB` and `POINTER_32`
//! on and the host's flags off, and reads its manifests' `target.web` tables, whatever
//! machine builds it. The target is the command's `--target`, else the root manifest's
//! `[build] target`, else the host.

use std::path::PathBuf;

use dz_driver::{analyse_for, Analysis, BuildOptions, Mode};
use dz_project::Target;

/// `fixture` is `target`, which names no target, or `target_web`, whose manifest says
/// `[build] target = "web"`; `named` is the command's `--target`.
fn analyse(fixture: &str, named: Option<Target>) -> Analysis {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests").join(fixture);
    let options = BuildOptions { target: named, ..Default::default() };
    analyse_for(&root, &|_| None, Mode::Build, &options)
}

/// The one error the fixture reports, with the source line of the branch it is in.
fn the_error(a: &Analysis) -> String {
    let text = dz_diag::render_to_string(&a.map, &a.diags);
    assert_eq!(a.diags.error_count(), 1, "one error, not:\n{text}");
    text
}

fn assert_web(a: &Analysis) {
    let text = the_error(a);
    assert!(text.contains("\"web branch\""), "the web's branch was not the one checked:\n{text}");
    let ws = a.ws.as_ref().expect("loaded");
    assert_eq!(ws.target, Target::Web);
    assert!(ws.module(ws.root).cpp.defines.contains(&"ON_THE_WEB".to_owned()));
}

// The CI machines are 64-bit, as every host `dz` is released for.
#[cfg(target_pointer_width = "64")]
fn assert_host(a: &Analysis) {
    let text = the_error(a);
    assert!(text.contains("\"host branch\""), "the host's branch was not the one checked:\n{text}");
    let ws = a.ws.as_ref().expect("loaded");
    assert_eq!(ws.target, Target::Host);
    assert!(!ws.module(ws.root).cpp.defines.contains(&"ON_THE_WEB".to_owned()));
}

#[test]
fn a_web_build_has_the_web_flags_and_tables() {
    assert_web(&analyse("target", Some(Target::Web)));
}

#[cfg(target_pointer_width = "64")]
#[test]
fn a_build_that_names_no_target_is_for_the_host() {
    assert_host(&analyse("target", None));
}

/// What F5 in the editor and a plain `dz run` build: the project's own target.
#[test]
fn a_manifest_names_its_target() {
    assert_web(&analyse("target_web", None));
}

#[cfg(target_pointer_width = "64")]
#[test]
fn the_command_overrides_the_manifest() {
    assert_host(&analyse("target_web", Some(Target::Host)));
}

#[test]
fn a_target_is_named_web_or_by_the_host() {
    assert_eq!(Target::named("web"), Some(Target::Web));
    assert_eq!(Target::named(dz_project::host_target()), Some(Target::Host));
    assert_eq!(Target::named("mars"), None);
    assert_eq!(Target::Web.os_flag(), "OS_WEB");
    assert_eq!(Target::Web.pointer_flag(), "POINTER_32");
}

/// A pointer-sized literal is judged against the target's width (spec §5.1, T-0660): on the
/// web `usize` and `isize` are 32 bits, so a literal past them is DZ0502 there, and the same
/// program checks clean on a 64-bit host.
#[test]
fn a_pointer_sized_literal_fits_the_target() {
    let refused = |target| {
        let a = analyse("target_usize", Some(target));
        let mut at: Vec<(u32, &str)> = a
            .diags
            .iter()
            .filter_map(|d| {
                let (file, span) = d.primary_span()?;
                Some((a.map.get(file).location(span.start as usize).line, d.code?))
            })
            .collect();
        at.sort();
        at
    };
    assert_eq!(refused(Target::Web), [(4, "DZ0502"), (6, "DZ0502"), (9, "DZ0502")]);
    #[cfg(target_pointer_width = "64")]
    assert_eq!(refused(Target::Host), []);
}
