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

/// A build parses the files of a large project on several cores (T-1616), and says of them what the
/// editor does, which parses one after another: the mistakes in some, and that one between them could
/// not be read.
#[test]
fn a_large_project_is_told_of_as_a_small_one_is() {
    let dir = std::env::temp_dir().join(format!("dz-in-order-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(
        dir.join("dazzle.toml"),
        "[module]\nname = \"many\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = { open = true }\n",
    )
    .unwrap();
    for n in 0..40 {
        let mut text = String::new();
        for i in 0..100 {
            text.push_str(&format!("fn f_{n}_{i}(x: i32) -> i32 {{\n    return x + {i}\n}}\n\n"));
        }
        if n % 3 == 0 {
            text.push_str(&format!("fn broken_{n}( {{\n"));
        }
        let mut bytes = text.into_bytes();
        if n == 20 {
            bytes.push(0xe9);
        }
        std::fs::write(dir.join(format!("src/f{n:02}.dz")), bytes).unwrap();
    }
    let said = |mode| -> Vec<String> {
        let a = analyse_with(&dir, &|_| None, mode);
        a.diags.iter().map(|d| format!("{:?} {} {:?}", d.code, d.message, d.labels)).collect()
    };
    let built = said(Mode::Build);
    assert_eq!(built, said(Mode::Editor));
    // Two for each file that is broken, and one for that which is not read.
    assert_eq!(built.len(), 29, "{built:#?}");
    assert!(built[28].contains("f20.dz"), "{built:#?}");
    let _ = std::fs::remove_dir_all(&dir);
}
