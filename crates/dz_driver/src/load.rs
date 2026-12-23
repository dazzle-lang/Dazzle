//! `#load` and `#load_bytes` (spec §12.7): the files they name, read before checking.
//!
//! Reading them here, into the source map, keeps every phase after it a function of what it
//! is given (invariant 3): the checker says what is wrong with a file that could not be
//! read, and the C is made from the bytes read here. The map is also what the build stamp,
//! a module's record and the editor's kept layers hash, so an edit to a loaded file builds
//! its module again as an edit to the source does.

use std::collections::HashMap;
use std::sync::Arc;

use dz_ast::ExprKind;
use dz_project::ModuleId;
use dz_resolve::ParsedFile;
use dz_span::{Loaded, SourceMap};

/// Read every file a `#load` or `#load_bytes` in `files` names into `map`.
pub fn read(files: &mut HashMap<ModuleId, Vec<ParsedFile>>, map: &mut SourceMap) {
    for parsed in files.values_mut() {
        for pf in parsed.iter_mut() {
            // Most files load nothing, and a tree shared with `std` or an earlier analysis
            // is copied to be walked: the text says first whether it can hold one.
            if !map.get(pf.file).text().contains("#load") {
                continue;
            }
            let ast = Arc::make_mut(&mut pf.ast);
            let found = dz_macro::intrinsic_literals(ast, &["load", "load_bytes"]);
            let dir = map.get(pf.file).path().parent().map(|d| d.to_path_buf()).unwrap_or_default();
            for (span, literal) in found {
                let written = match &literal.kind {
                    ExprKind::Str(t) => dz_check::decode_string_literal(t),
                    ExprKind::RawStr(t) => dz_check::decode_raw_string_literal(t),
                    _ => continue,
                };
                let path = dir.join(&written);
                // Said in Dazzle's words where it can be, which are the same on every system;
                // any other reason is the system's own.
                // A fetched module's own files alone: one it climbs out to, or a link leads out
                // to, is this machine's (spec §3.2, T-0958).
                let bytes = if dz_project::fetch::leads_out(&dir, &path) {
                    Err("it is outside the repository this module was fetched from, which is all \
                         a fetched module may read (spec §3.2)"
                        .to_owned())
                } else {
                    std::fs::read(&path).map(Arc::from).map_err(|e| match e.kind() {
                        std::io::ErrorKind::NotFound => "there is no such file".to_owned(),
                        std::io::ErrorKind::IsADirectory => "it is a directory".to_owned(),
                        _ => e.to_string(),
                    })
                };
                map.add_loaded(pf.file, span.start, Loaded { path, bytes });
            }
        }
    }
}
