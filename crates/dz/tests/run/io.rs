//! `io`, what is typed or piped in and what goes out (spec §14.4, T-1590): each program is given
//! its input by a pipe.

use super::*;
use std::io::{Read, Write};
use std::process::Stdio;
use std::sync::OnceLock;

const SOURCE: &str = r#"
fn lines() {
    loop {
        let l = io::read_line() or break
        println!("[{}]", l)
    }
    println!("end, and {}", io::read_line() == none)
}

fn line_then_rest() !-> void {
    let first = io::read_line() or String("none")
    let rest = io::read_text() or return
    println!("[{}] {} [{}]", first, rest.len(), rest)
}

on start() {
    let args = Process::args()
    switch args[1].as_str() {
        case "lines" {
            lines()
        }
        case "rest" {
            line_then_rest() or { e ->
                println!("{}", e.message)
                Process::exit(3)
            }
        }
        case "bytes" {
            let all = io::read_bytes() or List<u8>()
            println!("{} bytes", all.len())
        }
        case "ask" {
            print!("name? ")
            let name = io::read_line() or String("nobody")
            println!("hello {}", name)
        }
        case "raw" {
            println!("before")
            let picture: [6]u8 = [0, 10, 13, 10, 255, 26]
            io::write_bytes(picture[..]) or Process::exit(4)
            io::write_bytes(List<u8>().as_slice()) or Process::exit(4)
            println!("after")
        }
        case "forever" {
            let mut all = List<u8>()
            for _ in 0..70000 {
                all.push(7)
            }
            loop {
                io::write_bytes(all.as_slice()) or { e ->
                    eprintln!("{}", e.message)
                    Process::exit(6)
                }
            }
        }
        case "copy" {
            let all = io::read_bytes() or Process::exit(5)
            io::write_bytes(all.as_slice()) or Process::exit(4)
        }
        case "another" {
            let first = io::read_line() or String("none")
            print!("[{}] ", first)
            let code = Process(&args[0]).arg("bytes").run() or -1
            println!("and {}", code)
        }
        default {}
    }
}
"#;

/// The program, built once for all the tests here; `None` where there is no C compiler.
fn program() -> Option<&'static PathBuf> {
    static BUILT: OnceLock<Option<PathBuf>> = OnceLock::new();
    BUILT
        .get_or_init(|| {
            if c_compiler().is_none() {
                eprintln!("skipping: no C compiler available");
                return None;
            }
            let manifest = "[module]\nname = \"typed\"\nsources = [\"src/**/*.dz\"]\n\n\
                            [dependencies]\nstd = { open = true }\n";
            let dir = scratch("dz_io", manifest, SOURCE);
            let built =
                Command::new(dz()).args(["build", dir.to_str().unwrap()]).output().expect("run dz");
            assert!(built.status.success(), "{}", String::from_utf8_lossy(&built.stderr));
            let name = if cfg!(windows) { "typed.exe" } else { "typed" };
            Some(dir.join("build/c/bin").join(name))
        })
        .as_ref()
}

/// What the program prints in `mode`, given `input`.
fn given(mode: &str, input: &[u8]) -> Option<String> {
    let mut child = Command::new(program()?)
        .arg(mode)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("run the program");
    let mut to = child.stdin.take().unwrap();
    let input = input.to_vec();
    let writer = std::thread::spawn(move || to.write_all(&input));
    let out = child.wait_with_output().unwrap();
    writer.join().unwrap().expect("it reads all it is given");
    Some(normalise(&String::from_utf8_lossy(&out.stdout)))
}

#[test]
fn a_line_comes_without_its_end_and_none_after_the_last() {
    let Some(said) = given("lines", "one\r\ntwo\n\nação\nlast".as_bytes()) else { return };
    assert_eq!(said, "[one]\n[two]\n[]\n[ação]\n[last]\nend, and true");
    assert_eq!(given("lines", b"").unwrap(), "end, and true");
    assert_eq!(given("lines", b"\n").unwrap(), "[]\nend, and true");
    // Not UTF-8: a byte that is part of no character is one U+FFFD.
    assert_eq!(given("lines", b"a\xffb\n").unwrap(), "[a\u{fffd}b]\nend, and true");
}

#[test]
fn a_line_longer_than_what_is_read_at_once_is_whole() {
    let long = "é".repeat(5000);
    let Some(said) = given("lines", format!("{long}\nnext\n").as_bytes()) else { return };
    assert_eq!(said, format!("[{long}]\n[next]\nend, and true"));
}

#[test]
fn the_rest_is_what_the_lines_left() {
    let Some(said) = given("rest", b"first\nsecond\nthird") else { return };
    assert_eq!(said, "[first] 12 [second\nthird]");
    assert_eq!(given("rest", b"first\n\xff").unwrap(), "the input is not UTF-8 text");
    // As it is: no end of a line is changed.
    assert_eq!(given("bytes", b"a\r\nb\n").unwrap(), "5 bytes");
    assert_eq!(given("bytes", &[0xff; 70_000]).unwrap(), "70000 bytes");
}

/// What is printed first comes first, and its input is this one's (T-0891).
#[test]
fn another_program_has_the_same_input_and_output() {
    let Some(said) = given("another", b"one\ntwo\n") else { return };
    assert!(said.starts_with("[one] ") && said.ends_with(" bytes\nand 0"), "{said}");
}

#[test]
fn a_program_with_no_input_is_at_its_end() {
    let Some(exe) = program() else { return };
    let out = Command::new(exe).arg("lines").stdin(Stdio::null()).output().unwrap();
    assert_eq!(normalise(&String::from_utf8_lossy(&out.stdout)), "end, and true");
}

/// The question is out before the answer is waited for, though what is printed into a pipe is held.
#[test]
fn a_question_is_shown_before_its_answer() {
    let Some(exe) = program() else { return };
    let mut child = Command::new(exe)
        .arg("ask")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("run the program");
    let mut out = child.stdout.take().unwrap();
    let (send, asked) = std::sync::mpsc::channel();
    let reader = std::thread::spawn(move || {
        let mut question = [0u8; 6];
        let _ = send.send(out.read_exact(&mut question).map(|()| question.to_vec()));
        let mut rest = String::new();
        out.read_to_string(&mut rest).unwrap();
        rest
    });
    let question = asked.recv_timeout(std::time::Duration::from_secs(30));
    // Closed whatever came, so that the program ends.
    let mut to = child.stdin.take().unwrap();
    to.write_all(b"Ana\n").unwrap();
    drop(to);
    assert_eq!(normalise(&reader.join().unwrap()), "hello Ana");
    assert!(child.wait().unwrap().success());
    assert_eq!(question.expect("the question comes first").unwrap(), b"name? ");
}

/// What the program writes in `mode`, byte for byte.
fn written(mode: &str, input: &[u8]) -> Option<Vec<u8>> {
    let mut child = Command::new(program()?)
        .arg(mode)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("run the program");
    let mut to = child.stdin.take().unwrap();
    let input = input.to_vec();
    let writer = std::thread::spawn(move || to.write_all(&input));
    let out = child.wait_with_output().unwrap();
    writer.join().unwrap().expect("it reads all it is given");
    assert!(out.status.success(), "{:?}", out.status);
    Some(out.stdout)
}

/// Bytes are not text: on Windows `print!` ends a line with `\r\n`, and these stay as they are,
/// between what was printed before and after them.
#[test]
fn bytes_go_out_as_they_are_and_in_their_place() {
    let Some(out) = written("raw", b"") else { return };
    let end: &[u8] = if cfg!(windows) { b"\r\n" } else { b"\n" };
    let bytes: &[u8] = &[0, 10, 13, 10, 255, 26];
    assert_eq!(out, [b"before", end, bytes, b"after", end].concat());
    let all: Vec<u8> = (0..200_000u32).map(|i| (i * 7 % 256) as u8).collect();
    assert!(written("copy", &all).unwrap() == all, "a copy is the same");
}

/// Windows tells the program that nothing reads what it writes. Elsewhere the system ends it, as it does
/// any program that writes to such a pipe.
#[test]
fn a_program_nothing_reads_from_is_told_so() {
    let Some(exe) = program() else { return };
    let mut child = Command::new(exe)
        .arg("forever")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("run the program");
    let mut out = child.stdout.take().unwrap();
    out.read_exact(&mut [0u8; 10]).unwrap();
    drop(out);
    let ended = child.wait_with_output().unwrap();
    assert!(!ended.status.success(), "{:?}", ended.status);
    if cfg!(windows) {
        assert_eq!(ended.status.code(), Some(6));
        let said = normalise(&String::from_utf8_lossy(&ended.stderr));
        assert_eq!(said, "cannot write the output: what was reading it has ended");
    }
}
