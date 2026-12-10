//! The sites `tests/run/region_stack` needs to share a slot of the region stack's table.
//!
//! Its "two recurring sites in one slot keep it" line holds `SCOPE_SITE_PROBES` (T-0490) only
//! while `frame_a` and `second_frame_sharing_a_slot` hash to one slot, and a site's key is its
//! line and column: T-0495 added lines above them on 2026-12-09, a day after the test was
//! written, and the line went on printing `true` with the rule broken, until T-0554 set the
//! probes to 1 and nothing failed. This fails instead, and says how to fix it.

use std::path::Path;

fn sites_in_table() -> u64 {
    let (_, text) = dz_project::embedded_sources()
        .into_iter()
        .find(|(path, _)| *path == "<std>/memory/scope_pool.dz")
        .expect("std has scope_pool.dz");
    let line = text
        .lines()
        .find(|l| l.starts_with("const SCOPE_SITES: usize = "))
        .expect("scope_pool.dz declares SCOPE_SITES");
    line.rsplit(' ').next().unwrap().parse().unwrap()
}

/// The slot of the region of the function whose line starts with `start`: its body's `{`.
fn slot_of(text: &str, start: &str, sites: u64) -> (usize, usize, u64) {
    let (index, line) = text
        .lines()
        .enumerate()
        .find(|(_, l)| l.starts_with(start))
        .unwrap_or_else(|| panic!("region_stack has no line starting `{start}`"));
    let column = line.find('{').expect("its body opens on its line") + 1;
    let key = format!("region_stack:src/main.dz:{}:{column}", index + 1);
    (index + 1, column, dz_c::region_site(&key) % sites)
}

#[test]
fn region_stacks_sharing_sites_share_a_slot() {
    let path =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/run/region_stack/src/main.dz");
    let text = std::fs::read_to_string(path).unwrap().replace("\r\n", "\n");
    let sites = sites_in_table();
    let a = slot_of(&text, "fn frame_a(", sites);
    let b = slot_of(&text, "fn second_frame_sharing_a_slot(", sites);
    assert_eq!(
        a.2, b.2,
        "`frame_a` (line {}, column {}) is in slot {} and `second_frame_sharing_a_slot` (line \
         {}, column {}) in slot {}: the test of SCOPE_SITE_PROBES needs them in one. Move the \
         second, or change its name's length, until they share one",
        a.0, a.1, a.2, b.0, b.1, b.2
    );
}
