//! A source file that is not UTF-8 is refused by name (spec §2.1), and a mark at its start is no
//! part of the program.

use dz_driver::{analyse_with, Mode};

fn codes(name: &str, bytes: &[u8]) -> Vec<&'static str> {
    let dir = std::env::temp_dir().join(format!("dz-encoding-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(
        dir.join("dazzle.toml"),
        "[module]\nname = \"encoded\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = { open = true }\n",
    )
    .unwrap();
    std::fs::write(dir.join("src/main.dz"), bytes).unwrap();
    let codes =
        analyse_with(&dir, &|_| None, Mode::Build).diags.iter().filter_map(|d| d.code).collect();
    let _ = std::fs::remove_dir_all(&dir);
    codes
}

const PROGRAM: &str = "on start() {\n    println!(\"caf\u{e9}\")\n}\n";

#[test]
fn a_file_that_is_not_utf_8_is_refused() {
    let mark = |bytes: &[u8]| [b"\xef\xbb\xbf", bytes].concat();
    let little: Vec<u8> = "\u{feff}"
        .encode_utf16()
        .chain(PROGRAM.encode_utf16())
        .flat_map(u16::to_le_bytes)
        .collect();
    let big: Vec<u8> = "\u{feff}"
        .encode_utf16()
        .chain(PROGRAM.encode_utf16())
        .flat_map(u16::to_be_bytes)
        .collect();
    let latin: Vec<u8> = PROGRAM.chars().map(|c| c as u8).collect();
    assert_eq!(codes("utf8", PROGRAM.as_bytes()), Vec::<&str>::new());
    assert_eq!(codes("marked", &mark(PROGRAM.as_bytes())), Vec::<&str>::new());
    assert_eq!(codes("little", &little), ["DZ0101"]);
    assert_eq!(codes("big", &big), ["DZ0101"]);
    assert_eq!(codes("latin", &latin), ["DZ0101"]);
}
