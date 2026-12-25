//! What `dz` prints, by every command: `print!`, `println!`, `eprint!` and `eprintln!` of this
//! crate stand in for the standard library's, whose own panic when whoever reads has stopped,
//! as in `dz hir | head` (T-1169). The rest of the text is then nobody's, so it is dropped, and
//! the command ends as it would have.

use std::fmt::Arguments;
use std::io::{ErrorKind, Write};

pub fn write(text: Arguments<'_>) {
    if let Err(e) = std::io::stdout().write_fmt(text) {
        // A full disk is no reader who has stopped: what was asked for is not there.
        if !gone(&e) {
            let _ = writeln!(std::io::stderr(), "error: cannot write the output: {e}");
            std::process::exit(1);
        }
    }
}

pub fn complain(text: Arguments<'_>) {
    let _ = std::io::stderr().write_fmt(text);
}

/// Whether nobody reads any more. Windows has a second way to say so, which Rust gives no name.
fn gone(e: &std::io::Error) -> bool {
    const ERROR_NO_DATA: i32 = 232;
    e.kind() == ErrorKind::BrokenPipe || (cfg!(windows) && e.raw_os_error() == Some(ERROR_NO_DATA))
}

macro_rules! print {
    ($($t:tt)*) => { $crate::out::write(format_args!($($t)*)) };
}

macro_rules! println {
    () => { $crate::out::write(format_args!("\n")) };
    ($text:literal $($t:tt)*) => {
        $crate::out::write(format_args!("{}\n", format_args!($text $($t)*)))
    };
}

macro_rules! eprint {
    ($($t:tt)*) => { $crate::out::complain(format_args!($($t)*)) };
}

macro_rules! eprintln {
    () => { $crate::out::complain(format_args!("\n")) };
    ($text:literal $($t:tt)*) => {
        $crate::out::complain(format_args!("{}\n", format_args!($text $($t)*)))
    };
}
