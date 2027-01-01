//! What a path means as the project's own files write it, where there is no place to point at:
//! `rl::Window`, a C function, or the dependency `rl` alone (T-1638).

use super::*;

/// One thing that a path names.
pub struct Named {
    pub definition: Option<(FileId, Span)>,
    /// Markdown.
    pub hover: Option<String>,
    /// Where its name is given: for a dependency, its key in the manifest.
    pub declared: Option<(FileId, Span)>,
    /// Every place in Dazzle that names it, its declaration too.
    pub uses: Vec<(FileId, Span)>,
    pub is_module: bool,
}

/// What `path` names in the project's own files: several things where a file's `import` gives a
/// name another meaning.
pub fn named(a: &Analysis, path: &[&str]) -> Vec<Named> {
    let mut out: Vec<Named> = Vec::new();
    let (Some(q), Some(ws)) = (Query::new(a), &a.ws) else { return out };
    let Some(last) = path.last() else { return out };
    for f in a.files.get(&ws.root).into_iter().flatten() {
        let module = q.res.module_prefix(f.file, path).filter(|(_, used)| *used == path.len());
        let found = match module {
            Some((m, _)) => q.module_named(m, path),
            None => q.segments_ref(ws.root, f.file, path).and_then(|r| q.thing_named(r, last)),
        };
        if let Some(n) = found {
            if !out.iter().any(|o| o.declared == n.declared) {
                out.push(n);
            }
        }
    }
    out
}

impl<'a> Query<'a> {
    fn thing_named(&self, r: Ref<'a>, name: &str) -> Option<Named> {
        let target = Target::Ref(r);
        let key = self.key(&target)?;
        let definition = self.target_definition(&target)?;
        Some(Named {
            definition: Some(definition),
            hover: self.target_hover(&target),
            declared: Some(key),
            uses: self.occurrences(key, name, true),
            is_module: false,
        })
    }

    /// The dependency `path` names, and where the project's own files write its name.
    fn module_named(&self, m: ModuleId, path: &[&str]) -> Option<Named> {
        let ws = self.a.ws.as_ref()?;
        let root = ws.module(ws.root);
        let key = *path.last()?;
        let (definition, hover) = module_facts(self, m, key)?;
        let keys = (root.deps.iter().map(|d| (&d.alias, d.alias_span)))
            .chain(root.cpp_deps.iter().map(|d| (&d.alias, d.alias_span)))
            .chain(root.via_deps.iter().map(|d| (&d.alias, d.alias_span)));
        let mut keys = keys.filter(|(alias, _)| path.len() == 1 && *alias == key);
        let declared = keys.next().map(|(_, span)| (root.manifest, span));
        let mut uses: Vec<(FileId, Span)> = declared.into_iter().collect();
        for f in self.a.files.get(&ws.root).into_iter().flatten() {
            let text = self.a.map.get(f.file).text();
            let tokens = dz_lex::lex(f.file, text).tokens;
            for i in (0..tokens.len()).filter(|i| tokens[*i].text(text) == key) {
                if self.module_at(f.file, &tokens, text, i) == Some(m) {
                    uses.push((f.file, tokens[i].span));
                }
            }
        }
        Some(Named { definition, hover: Some(hover), declared, uses, is_module: true })
    }

    /// The module that the name `tokens[i]` is a path's segment for: `rl` of `rl::Window`, and
    /// the last of `import engine::render as gfx`.
    fn module_at(&self, file: FileId, tokens: &[Token], text: &str, i: usize) -> Option<ModuleId> {
        if !is_name(tokens[i].kind) {
            return None;
        }
        let mut start = i;
        while start >= 2
            && tokens[start - 1].kind == TokenKind::ColonColon
            && is_name(tokens[start - 2].kind)
        {
            start -= 2;
        }
        let goes_on = tokens.get(i + 1).is_some_and(|t| t.kind == TokenKind::ColonColon);
        let import = start > 0 && tokens[start - 1].text(text) == "import";
        if !goes_on && !import {
            return None;
        }
        let path: Vec<&str> = (start..=i).step_by(2).map(|j| tokens[j].text(text)).collect();
        let (m, used) = self.res.module_prefix(file, &path)?;
        (used == path.len()).then_some(m)
    }
}
