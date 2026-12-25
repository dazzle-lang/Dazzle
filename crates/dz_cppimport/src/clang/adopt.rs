//! Handles and instances found after the walk, and what nothing uses.

use super::*;

impl Walker {
    /// A type the header never shows — declared in a system header it includes, or nowhere
    /// at all — is a handle when every use of it is behind a pointer: `FILE *`, `HWND`.
    /// Imported as opaque, so the functions taking one keep working. Used by value its size
    /// is genuinely unknown, and `drop_dangling` takes those declarations away instead.
    pub(super) fn adopt_handles(&mut self) {
        let known: HashSet<String> = self
            .decls
            .iter()
            .filter(|d| {
                matches!(
                    d.kind,
                    DeclKind::Struct { .. } | DeclKind::Enum { .. } | DeclKind::Alias { .. }
                )
            })
            .map(|d| d.cpp.clone())
            .collect();

        // Where each unknown name is used, and the declaration that first mentions it, so
        // the handle has somewhere in the header to point at.
        let (mut behind_pointer, mut by_value) = (Vec::new(), HashSet::new());
        fn scan(
            t: &CType,
            pointer: bool,
            at: Loc,
            known: &HashSet<String>,
            behind: &mut Vec<(String, Loc)>,
            value: &mut HashSet<String>,
        ) {
            match t {
                CType::Ptr { pointee, .. } => scan(pointee, true, at, known, behind, value),
                // A reference is a pointer for this purpose: a type only ever reached
                // through one is still a handle, never a value (spec §18.40).
                CType::Ref { referent, .. } => scan(referent, true, at, known, behind, value),
                CType::Array { elem, .. } => scan(elem, pointer, at, known, behind, value),
                // A callback's own parameters are values of their types, whatever the
                // pointer to the function is.
                CType::Fn { params, ret } => {
                    for p in params.iter().chain(std::iter::once(&**ret)) {
                        scan(p, false, at, known, behind, value);
                    }
                }
                CType::Named(n) if !known.contains(n) => {
                    if pointer {
                        behind.push((n.clone(), at));
                    } else {
                        value.insert(n.clone());
                    }
                }
                // An instance's arguments are named, never held: `std::string` in
                // `std::vector<std::string>*` is a handle as `std::string*` is (D-0150).
                CType::Instance { args, .. } => {
                    for a in args {
                        scan(a, true, at, known, behind, value);
                    }
                }
                _ => {}
            }
        }
        let walk =
            |t: &CType, at: Loc, behind: &mut Vec<(String, Loc)>, value: &mut HashSet<String>| {
                scan(t, false, at, &known, behind, value);
            };
        for d in &self.decls {
            match &d.kind {
                DeclKind::Fn { params, ret, .. } => {
                    for p in params {
                        walk(&p.ty, d.loc, &mut behind_pointer, &mut by_value);
                    }
                    walk(ret, d.loc, &mut behind_pointer, &mut by_value);
                }
                DeclKind::Struct { fields, methods, .. } => {
                    for f in fields {
                        walk(&f.ty, f.loc, &mut behind_pointer, &mut by_value);
                    }
                    for m in methods {
                        for p in &m.params {
                            walk(&p.ty, m.loc, &mut behind_pointer, &mut by_value);
                        }
                        walk(&m.ret, m.loc, &mut behind_pointer, &mut by_value);
                    }
                }
                _ => {}
            }
        }
        self.adopt_instances();

        for (cpp, loc) in behind_pointer {
            if cpp.contains('<') || by_value.contains(&cpp) || !self.seen_types.insert(cpp.clone())
            {
                continue;
            }
            // The path is already qualified — it came from the type, not from the walk.
            let (scope, name) = split_path(&cpp);
            let kind = DeclKind::Struct {
                fields: Vec::new(),
                opaque: true,
                is_union: false,
                methods: Vec::new(),
                move_only: false,
                consts: Vec::new(),
                bases: Vec::new(),
                type_params: 0,
            };
            self.push_cpp(name, cpp, scope, loc, kind);
        }
    }

    /// A handle for each standard library template whose instances the header uses behind
    /// a pointer, `std::vector`, with as many parameters as they are written with (D-0150).
    /// Two instances that Dazzle would name alike, `std::vector<long>` and
    /// `std::vector<long long>` where both are `i64`, or one written with more arguments
    /// than another, cannot both be the type: the first met is, and what uses a later one
    /// is left out, saying why, by `drop_dangling`.
    fn adopt_instances(&mut self) {
        fn collect(t: &CType, at: Loc, out: &mut Vec<(String, Vec<CType>, String, Loc)>) {
            match t {
                CType::Ptr { pointee, .. } => collect(pointee, at, out),
                CType::Ref { referent, .. } => collect(referent, at, out),
                CType::Array { elem, .. } => collect(elem, at, out),
                CType::Fn { params, ret } => {
                    for p in params.iter().chain(std::iter::once(&**ret)) {
                        collect(p, at, out);
                    }
                }
                CType::Instance { template, args, cpp } => {
                    for a in args {
                        collect(a, at, out);
                    }
                    out.push((template.clone(), args.clone(), cpp.clone(), at));
                }
                _ => {}
            }
        }
        let mut found = Vec::new();
        for d in &self.decls {
            match &d.kind {
                DeclKind::Fn { params, ret, .. } => {
                    for t in params.iter().map(|p| &p.ty).chain(std::iter::once(ret)) {
                        collect(t, d.loc, &mut found);
                    }
                }
                DeclKind::Struct { fields, methods, .. } => {
                    for f in fields {
                        collect(&f.ty, f.loc, &mut found);
                    }
                    for m in methods {
                        for t in m.params.iter().map(|p| &p.ty).chain(std::iter::once(&m.ret)) {
                            collect(t, m.loc, &mut found);
                        }
                    }
                }
                DeclKind::Static { ty } | DeclKind::TypeName { ty } => {
                    collect(ty, d.loc, &mut found)
                }
                _ => {}
            }
        }
        // The first instance of each template sets its arity, and the first C++ type of
        // each Dazzle name is the one it names.
        let mut arity: HashMap<String, usize> = HashMap::new();
        let mut named: HashMap<(String, String), String> = HashMap::new();
        let mut order = Vec::new();
        for (template, args, cpp, loc) in found {
            let n = *arity.entry(template.clone()).or_insert(args.len());
            if n != args.len() {
                let reason = format!(
                    "`{}` written with {} type arguments, where its first use in the header \
                     has {n}: a handle takes one number of them (D-0150)",
                    template.trim_start_matches("::"),
                    args.len(),
                );
                self.std_clash.insert(clash_key(&cpp, &args), reason);
                continue;
            }
            let key = (template.clone(), format!("{args:?}"));
            match named.get(&key) {
                Some(other) if *other != cpp => {
                    let reason = format!(
                        "`{}`, which Dazzle would name as it names `{}` (D-0150)",
                        cpp.trim_start_matches("::"),
                        other.trim_start_matches("::"),
                    );
                    self.std_clash.insert(clash_key(&cpp, &args), reason);
                }
                Some(_) => {}
                None => {
                    named.insert(key, cpp);
                }
            }
            if !order.iter().any(|(t, _, _)| *t == template) {
                order.push((template, n, loc));
            }
        }
        for (template, n, loc) in order {
            if !self.seen_types.insert(template.clone()) {
                continue;
            }
            let (scope, name) = split_path(&template);
            let kind = DeclKind::Struct {
                fields: Vec::new(),
                opaque: true,
                is_union: false,
                methods: Vec::new(),
                move_only: false,
                consts: Vec::new(),
                bases: Vec::new(),
                type_params: n,
            };
            self.push_cpp(name, template, scope, loc, kind);
        }
    }

    /// A declaration naming a struct or enum that was not imported cannot be either:
    /// a function goes, a field is hidden. Repeated until nothing changes, since dropping
    /// one can strand another.
    pub(super) fn drop_dangling(&mut self) {
        loop {
            let named: HashSet<String> = self
                .decls
                .iter()
                .filter(|d| {
                    matches!(
                        d.kind,
                        DeclKind::Struct { .. } | DeclKind::Enum { .. } | DeclKind::Alias { .. }
                    )
                })
                .map(|d| d.cpp.clone())
                .collect();
            fn first_missing(
                t: &CType,
                named: &HashSet<String>,
                clash: &HashMap<String, String>,
            ) -> Option<String> {
                match t {
                    CType::Ptr { pointee, .. } => first_missing(pointee, named, clash),
                    CType::Ref { referent, .. } => first_missing(referent, named, clash),
                    CType::Array { elem, .. } | CType::Span { elem, .. } => {
                        first_missing(elem, named, clash)
                    }
                    CType::Fn { params, ret } => params
                        .iter()
                        .chain(std::iter::once(&**ret))
                        .find_map(|p| first_missing(p, named, clash)),
                    CType::Named(x) if !named.contains(x) => Some(x.clone()),
                    CType::Instance { template, args, cpp } => {
                        let key = clash_key(cpp, args);
                        if clash.contains_key(&key) {
                            return Some(key);
                        }
                        if !named.contains(template) {
                            return Some(template.clone());
                        }
                        args.iter().find_map(|a| first_missing(a, named, clash))
                    }
                    _ => None,
                }
            }
            let clash = &self.std_clash;
            let missing = |t: &CType| first_missing(t, &named, clash);
            // Why the type it uses is not there: its class keeps it private, or nothing
            // imported it.
            let hidden = &self.hidden;
            let why = |x: &str| match hidden.contains(x) {
                _ if clash.contains_key(x) => clash[x].clone(),
                true => format!("`{x}`, which its class keeps private"),
                false if x.contains('<') => {
                    let x = x.trim_start_matches("::");
                    format!("`{x}`, a template's instance `[cpp.instantiate]` does not name")
                }
                false => format!("`{x}`, which was not imported"),
            };
            let mut changed = false;
            let mut skipped = Vec::new();
            self.decls.retain_mut(|d| match &mut d.kind {
                DeclKind::Fn { params, ret, .. } => {
                    let gone = params
                        .iter()
                        .map(|p| &p.ty)
                        .chain(std::iter::once(&*ret))
                        .find_map(missing);
                    match gone {
                        Some(x) => {
                            skipped.push(Skipped {
                                name: d.name.clone(),
                                scope: d.scope.clone(),
                                loc: d.loc,
                                reason: format!("it uses {}", why(&x)),
                                help: None,
                            });
                            changed = true;
                            false
                        }
                        None => true,
                    }
                }
                // A field goes from the names, and stays in the layout, which is C++'s; a
                // method goes. Each with its reason, under the name a program would write it
                // by, as `collect_methods` and `collect_fields` record theirs (T-0354): a
                // method kept with a type that names nothing reached the C output as DZ0801.
                DeclKind::Struct { fields, methods, .. } => {
                    let owner = &d.name;
                    let scope = &d.scope;
                    fields.retain(|f| match missing(&f.ty) {
                        Some(x) => {
                            skipped.push(Skipped {
                                name: format!("{owner}.{}", f.name),
                                scope: scope.clone(),
                                loc: f.loc,
                                reason: format!("its type uses {}", why(&x)),
                                help: None,
                            });
                            changed = true;
                            false
                        }
                        None => true,
                    });
                    methods.retain(|m| {
                        let gone = m
                            .params
                            .iter()
                            .map(|p| &p.ty)
                            .chain(std::iter::once(&m.ret))
                            .find_map(missing);
                        match gone {
                            Some(x) => {
                                skipped.push(Skipped {
                                    name: format!("{owner}::{}", m.name),
                                    scope: scope.clone(),
                                    loc: m.loc,
                                    reason: format!("it uses {}", why(&x)),
                                    help: None,
                                });
                                changed = true;
                                false
                            }
                            None => true,
                        }
                    });
                    true
                }
                DeclKind::Alias { target } if !named.contains(target.as_str()) => {
                    changed = true;
                    false
                }
                _ => true,
            });
            self.skipped.extend(skipped);
            if !changed {
                return;
            }
        }
    }
}
