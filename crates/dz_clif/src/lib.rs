//! The Cranelift backend (T-0343, D-0145): a program's machine code made inside `dz`, for
//! debug builds, which it makes unless they ask for C (D-0285). It is beside the C backend, which
//! builds the rest and what this one refuses.
//!
//! **What it builds from** (D-0220, open). `dz_c` lowers a program to named pieces: functions,
//! helpers, types, tables, literals. Drops are written out in them, temporaries named and
//! every type is concrete, which is what a second backend needs, but each is C text. This crate
//! reads that text, the small regular part of C `dz_c` writes, into typed trees (`read.rs`),
//! and lowers those (`lower.rs`). Nothing is written to a file or given to a C compiler. What
//! of the pieces becomes data later replaces the reader, not what is after it.
//!
//! **What it does not know it refuses**, naming the function it is in: a program it builds
//! does what the C one does, or it is not built.
//!
//! **The runtime** is `dz_c`'s own (`dz_rt.c`), compiled once by the C compiler that links, with a small
//! file of this backend's ([`RUNTIME_C`]) and linked with every program. The header's inline
//! functions are read from the header and compiled with the program.

mod abi;
mod ast;
mod data;
mod debug;
mod emit;
mod foreign;
mod frames;
mod kept;
mod lower;
mod plain;
mod pp;
mod program;
mod read;
mod token;
mod types;

use std::collections::HashMap;

/// What the runtime has for this backend alone, to be compiled beside `dz_rt.c`.
pub const RUNTIME_C: &str = include_str!("rt.c");

/// Something of the program this backend does not build yet, and where.
#[derive(Debug, Clone)]
pub struct Refused {
    pub what: String,
    /// The C name of the function or table it is in.
    pub within: Option<String>,
}

impl Refused {
    pub(crate) fn new(what: impl Into<String>) -> Refused {
        Refused { what: what.into(), within: None }
    }

    pub(crate) fn within(mut self, name: &str) -> Refused {
        self.within.get_or_insert_with(|| name.to_owned());
        self
    }
}

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.what)?;
        match &self.within {
            Some(w) => write!(f, " (in `{w}`)"),
            None => Ok(()),
        }
    }
}

/// A program compiled: an ELF object, which the bundled TCC links on every system.
pub struct Object {
    pub bytes: Vec<u8>,
    /// C to compile beside it, after the program's own headers, where it uses any of theirs.
    pub foreign: Option<String>,
    /// The functions it calls and does not have, the wrappers over C++ among them.
    pub imports: Vec<String>,
    /// How many functions were reached, how many of those are the last build's code, and how much
    /// code they all are.
    pub functions: usize,
    pub again: usize,
    pub code_bytes: usize,
    /// The code to give the next build ([`Last`]), where one was given and this is another.
    pub kept: Option<Vec<u8>>,
}

/// The code the last build left, to use again for what has not changed (`kept.rs`).
pub struct Last<'a> {
    /// What builds it: the code of another `dz`, or of other flags, is not used.
    pub built_by: &'a str,
    /// Empty where there is none.
    pub code: &'a [u8],
}

/// Whether it makes programs for the machine it runs on (T-1064).
pub const HERE: bool = cfg!(any(
    all(windows, target_arch = "x86_64"),
    all(
        any(target_os = "linux", target_os = "macos"),
        any(target_arch = "x86_64", target_arch = "aarch64")
    ),
));

/// Compiles the program of `pieces`, with `text` around them, which imports `headers`, for the
/// machine this runs on. One whose code can be swapped, `hot`, is a library, whose one function
/// that others name is the one the runtime asks for (`dz_c`'s `hot.rs`). With `files`, a debugger is
/// told of it (`debug.rs`): what each file the `#line`s name is called on disk, where that is another
/// name.
pub fn compile(
    pieces: &dz_c::Pieces,
    text: &dz_c::ProgramText,
    headers: &[&dz_cppimport::Header],
    optimize: bool,
    hot: bool,
    files: Option<&HashMap<String, String>>,
    last: Option<Last<'_>>,
) -> Result<Object, Refused> {
    if !HERE {
        return Err(Refused::new("a program for this system"));
    }
    let header = dz_c::runtime_header();
    let work = move || -> Result<emit::Made, Refused> {
        let foreign = foreign::Foreign::new(headers);
        let prog = program::Program::new(pieces, text, header, foreign, cfg!(windows), hot)?;
        let kept = last.map(|last| {
            let keys = kept::Keys::new(pieces, text, &prog);
            let told = files.is_some();
            let built_by = format!("{} {optimize} {hot} {told}", last.built_by);
            kept::Kept::new(built_by, last.code, keys)
        });
        emit::program(prog, kept, cfg!(windows), optimize, hot, files)
    };
    // Expressions are read and lowered by recursion, and one may be thousands of terms long
    // (T-0820).
    let made = std::thread::scope(|scope| {
        let thread = std::thread::Builder::new()
            .name("cranelift".to_owned())
            .stack_size(256 << 20)
            .spawn_scoped(scope, work);
        match thread.map(|t| t.join()) {
            Ok(Ok(made)) => made,
            Ok(Err(_)) => Err(Refused::new("something this backend stopped at")),
            Err(e) => Err(Refused::new(format!("no thread to compile on: {e}"))),
        }
    })?;
    Ok(Object {
        bytes: made.object,
        foreign: made.foreign,
        imports: made.imports,
        functions: made.functions,
        again: made.again,
        code_bytes: made.code_bytes,
        kept: made.kept,
    })
}
