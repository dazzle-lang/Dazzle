//! `[fmt]`, what a project says of `dz fmt`'s layout (spec §3.1, §17.3; D-0133): its two
//! keys read, their defaults where it says nothing, and a wrong key or value reported.

use dz_diag::Diagnostics;
use dz_project::{fmt_config, toml, FmtConfig};
use dz_span::SourceMap;

fn read(text: &str) -> (FmtConfig, Vec<String>) {
    let mut map = SourceMap::new();
    let id = map.add("dazzle.toml", text.to_owned());
    let mut diags = Diagnostics::default();
    let doc = toml::parse(id, text, &mut diags);
    let cfg = fmt_config(id, &doc, &mut diags);
    let messages = diags.iter().map(|d| d.message.clone()).collect();
    (cfg, messages)
}

#[test]
fn a_project_with_no_fmt_table_has_the_defaults() {
    let (cfg, messages) = read("[module]\nname = \"a\"\n");
    assert_eq!(cfg, FmtConfig { max_width: 100, compact_arms: true });
    assert!(messages.is_empty(), "{messages:?}");
}

#[test]
fn both_keys_are_read() {
    let (cfg, messages) = read("[fmt]\nmax_width = 120\ncompact_arms = false\n");
    assert_eq!(cfg, FmtConfig { max_width: 120, compact_arms: false });
    assert!(messages.is_empty(), "{messages:?}");
}

#[test]
fn a_wrong_key_or_value_is_reported_and_its_default_kept() {
    let (cfg, messages) = read("[fmt]\nmax_width = 10\ncompact_arms = \"yes\"\nindent = 2\n");
    assert_eq!(cfg, FmtConfig::default());
    assert_eq!(messages.len(), 3, "{messages:?}");
    assert!(messages[0].contains("from 40 to 400"), "{messages:?}");
    assert!(messages[1].contains("`true` or `false`"), "{messages:?}");
    assert!(messages[2].contains("unknown key `indent`"), "{messages:?}");
}
