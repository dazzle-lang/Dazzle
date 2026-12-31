//! The Cranelift backend (T-0343, D-0145): a program's machine code made inside `dz`, for
//! debug builds. It is beside the C backend, not instead of it, and `--backend cranelift`
//! alone reaches it.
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
//! **The runtime** is `dz_c`'s own (`dz_rt.c`), compiled once by the bundled TCC with a small
//! file of this backend's ([`RUNTIME_C`]) and linked with every program. The header's inline
//! functions are read from the header and compiled with the program.

mod abi;
mod ast;
mod data;
mod emit;
mod foreign;
mod lower;
mod pp;
mod program;
mod read;
mod token;
mod types;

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
    /// How many functions were reached and compiled, and how much code they are.
    pub functions: usize,
    pub code_bytes: usize,
}

/// Compiles the program `lowered` is, which imports `headers`, for the machine this runs on.
pub fn compile(
    lowered: &dz_c::Lowered,
    headers: &[&dz_cppimport::Header],
    optimize: bool,
) -> Result<Object, Refused> {
    if !cfg!(all(windows, target_arch = "x86_64")) {
        return Err(Refused::new("a system other than Windows on x86-64"));
    }
    let pieces = lowered.pieces();
    let text = lowered.program();
    let header = dz_c::runtime_header();
    let work = move || -> Result<emit::Made, Refused> {
        let foreign = foreign::Foreign::new(headers);
        let prog = program::Program::new(pieces, text, header, foreign, cfg!(windows))?;
        emit::program(prog, cfg!(windows), optimize)
    };
    // Expressions are read and lowered by recursion, and one may be thousands of terms long
    // (T-0820).
    let made = std::thread::scope(|scope| {
        let thread = std::thread::Builder::new().stack_size(256 << 20).spawn_scoped(scope, work);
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
        code_bytes: made.code_bytes,
    })
}
