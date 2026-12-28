//! Structs, classes and unions, their members and bases (spec §15.3).

use super::*;

impl Walker {
    /// How `ty` is laid out, and how one lives (see [`Layout`]). `decl` is where its
    /// constructors are read: the template a class was instantiated from, whose members
    /// libclang shows where the instance's it does not. `None` for a type with no size.
    pub(super) unsafe fn layout(&mut self, decl: CXCursor, ty: CXType) -> Option<Layout> {
        let (size, align) = (clang_Type_getSizeOf(ty), clang_Type_getAlignOf(ty));
        if size < 0 || align <= 0 {
            return None;
        }
        let mut fields = Vec::new();
        record_fields(ty, 0, &mut fields);
        let (destructs, boxed) = self.life(ty);
        // A class that declares no constructor has the one C++ gives it only where each
        // member and base can be made with none: not with a reference or `const` member,
        // nor one that has no default of its own (T-0368).
        let default_ctor = default_constructible(decl)
            && (declares_ctor(decl) || implicit_default(decl, ty, false, 0));
        let ctor_only = ctor_only(decl, ty, 0);
        Some(Layout {
            size: size as u64,
            align: align as u64,
            fields,
            destructs,
            boxed,
            default_ctor,
            ctor_only,
            constructs: ctor_only || clang_isPODType(ty) == 0,
            packed: packed(ty, align as u64, 0),
            points_out: points_out(ty, 0),
        })
    }

    /// Whether C++ runs code when a `ty` dies, and whether it is kept on the heap: whether
    /// it is not trivially copyable, which is when C++ says its bytes may be copied to make
    /// another (see [`Layout`], T-0377). libclang has no query for it, so it is read from
    /// the class: a virtual function or base, a destructor, copy or move constructor or
    /// assignment it writes itself, a destructor that is deleted, copy and move
    /// constructors that are all deleted, and the same of every base and member.
    unsafe fn life(&mut self, ty: CXType) -> (bool, bool) {
        let mut ty = clang_getCanonicalType(ty);
        while ty.kind == CXType_ConstantArray {
            ty = clang_getCanonicalType(clang_getArrayElementType(ty));
        }
        if ty.kind != CXType_Record {
            return (false, false);
        }
        let key = spelling(ty);
        if let Some(&known) = self.lives.get(&key) {
            return known;
        }
        // Begun before its members are looked at, so a class that holds itself through a
        // pointer — never by value — does not recurse.
        self.lives.insert(key.clone(), (false, false));
        let decl = clang_getTypeDeclaration(ty);
        let own = members_cursor(decl);
        let (mut destructs, mut boxed) = (false, false);
        // Its copy and move constructors: whether it declares any, and any not deleted.
        let (mut declared, mut usable) = (false, false);
        for m in children(own) {
            let available = clang_getCursorAvailability(m) != CXAvailability_NotAvailable;
            let written = available && clang_CXXMethod_isDefaulted(m) == 0;
            match clang_getCursorKind(m) {
                CXCursor_Destructor => {
                    destructs |= written;
                    boxed |= written || !available || clang_CXXMethod_isVirtual(m) != 0;
                }
                CXCursor_Constructor
                    if clang_CXXConstructor_isCopyConstructor(m) != 0
                        || clang_CXXConstructor_isMoveConstructor(m) != 0 =>
                {
                    declared = true;
                    usable |= available;
                    boxed |= written;
                }
                CXCursor_CXXMethod => {
                    boxed |= clang_CXXMethod_isVirtual(m) != 0;
                    // A copy or move assignment it writes is code C++ runs to copy one.
                    if written
                        && string(clang_getCursorSpelling(m)) == "operator="
                        && clang_Cursor_getNumArguments(m) == 1
                        && names_class(clang_getCursorType(clang_Cursor_getArgument(m, 0)), own)
                    {
                        boxed = true;
                    }
                }
                CXCursor_CXXBaseSpecifier => {
                    boxed |= clang_isVirtualBase(m) != 0;
                    let (d, b) = self.life(clang_getCursorType(m));
                    destructs |= d;
                    boxed |= b;
                }
                _ => {}
            }
        }
        // Copy and move constructors that are all deleted: C++ never makes one from another,
        // and the one there is stays where it was made (`Pinned`, Jolt's `NonCopyable`).
        boxed |= declared && !usable;
        for f in fields_of(ty) {
            let (d, b) = self.life(clang_getCursorType(f));
            destructs |= d;
            boxed |= b;
        }
        self.lives.insert(key, (destructs, boxed));
        (destructs, boxed)
    }

    /// Whether `ty` holds a class kept on the heap by value, or points to one, or is a
    /// function taking or giving one: what C would read as the object where Dazzle holds a
    /// box (T-0377).
    unsafe fn reaches_box(&mut self, ty: CXType) -> bool {
        let ty = clang_getCanonicalType(ty);
        match ty.kind {
            CXType_ConstantArray | CXType_IncompleteArray => {
                self.reaches_box(clang_getArrayElementType(ty))
            }
            CXType_Record => self.life(ty).1,
            CXType_Pointer | CXType_LValueReference | CXType_RValueReference => {
                self.reaches_box(clang_getPointeeType(ty))
            }
            CXType_FunctionProto | CXType_FunctionNoProto => {
                let n = clang_getNumArgTypes(ty).max(0) as u32;
                self.reaches_box(clang_getResultType(ty))
                    || (0..n).any(|i| self.reaches_box(clang_getArgType(ty, i)))
            }
            _ => false,
        }
    }

    pub(super) unsafe fn record(&mut self, c: CXCursor, loc: Loc) {
        let Some(name) = self.decl_name(c) else { return };
        // A struct the header declares and never defines is a handle it hands out —
        // `RGFW_window`, `GLFWwindow`, `FILE`. It imports as an opaque type so the
        // functions taking one keep working (spec §15.2, §18.40). A definition elsewhere
        // in the header wins, whichever came first.
        if clang_isCursorDefinition(c) == 0 {
            if !self.defined.contains(&self.qualified(&name)) && self.claim_type(&name) {
                let loc = Loc { end: loc.start + name.len() as u32, ..loc };
                // `union SDL_Event;` is a union's tag still, which C keeps apart from a
                // struct's.
                let kind = DeclKind::Struct {
                    fields: Vec::new(),
                    opaque: true,
                    is_union: clang_getCursorKind(c) == CXCursor_UnionDecl,
                    methods: Vec::new(),
                    move_only: false,
                    consts: Vec::new(),
                    bases: Vec::new(),
                    type_params: 0,
                };
                self.push_at(c, name, loc, kind);
            }
            return;
        }
        if !self.claim_type(&name) {
            return;
        }
        let loc = Loc { end: loc.start + name.len() as u32, ..loc };
        let mut fields = Vec::new();
        let cpp = self.qualified(&name);
        self.collect_fields(c, &name, Some(&cpp), false, &mut fields);
        let is_union = clang_getCursorKind(c) == CXCursor_UnionDecl;
        let (mut methods, move_only) = self.collect_methods(c, &name);
        let consts = self.collect_consts(c, &name);
        let bases = if is_cpp_record(c) {
            self.inherit(c, &name, &cpp, loc, &mut fields, &mut methods)
        } else {
            Vec::new()
        };
        // A class only a constructor makes, which declares none, is made by the one C++
        // gives it, where C++ gives one: what a program calls in place of the literal the
        // checker refuses, `pr::Poly()` (T-0367). So is one whose members have initialisers,
        // which that constructor runs (T-0981).
        if is_cpp_record(c)
            && (ctor_only(c, clang_getCursorType(c), 0)
                || children(c)
                    .into_iter()
                    .any(|f| clang_getCursorKind(f) == CXCursor_FieldDecl && initialised(f)))
            && !declares_ctor(c)
            && implicit_default(c, clang_getCursorType(c), false, 0)
        {
            let ctor = Method {
                name: name.clone(),
                loc,
                params: Vec::new(),
                ret: CType::Void,
                ret_cast: false,
                receiver: None,
                docs: String::new(),
                is_ctor: true,
                op: None,
                cpp_name: None,
            };
            methods.insert(0, ctor);
        }
        if is_cpp_record(c) {
            if let Some(text) = self.forwarder(c, &cpp) {
                self.forwarders.insert(cpp.clone(), text);
            }
        }
        if let Some(layout) = self.layout(c, clang_getCursorType(c)) {
            self.layouts.insert(cpp, layout);
        }
        let kind = DeclKind::Struct {
            fields,
            opaque: false,
            is_union,
            methods,
            move_only,
            consts,
            bases,
            type_params: 0,
        };
        self.push_at(c, name.clone(), loc, kind);
        if is_cpp_record(c) {
            self.nested(c, name);
        } else {
            self.file_scope_types(c);
        }
    }

    /// The public types a C++ class declares inside it, each a declaration of its own
    /// named through the class, `shapes::Buffer::Stats`, as a namespace's are (T-0360,
    /// spec §15.2). The class is a scope segment while they are read, so their C++ paths
    /// and the reasons for what they leave out are its. A private or protected one is not
    /// imported, and a public member using it is left out, naming it.
    pub(super) unsafe fn nested(&mut self, c: CXCursor, class: String) {
        let types: Vec<CXCursor> = children(c)
            .into_iter()
            .filter(|n| {
                matches!(
                    clang_getCursorKind(*n),
                    CXCursor_StructDecl
                        | CXCursor_ClassDecl
                        | CXCursor_UnionDecl
                        | CXCursor_EnumDecl
                ) && (!is_anonymous(*n) || clang_getCursorKind(*n) == CXCursor_EnumDecl)
            })
            .collect();
        if types.is_empty() {
            return;
        }
        self.ns.push(class);
        let (inner, hidden): (Vec<CXCursor>, Vec<CXCursor>) =
            types.into_iter().partition(|n| clang_getCXXAccessSpecifier(*n) == CX_CXXPublic);
        for n in hidden {
            let name = string(clang_getCursorSpelling(n));
            self.hidden.insert(self.qualified(&name));
        }
        // Which of them the class defines, so a forward declaration of one defined further
        // down is not taken for a handle (as `scope` does for a namespace).
        for &n in &inner {
            if clang_getCursorKind(n) != CXCursor_EnumDecl && clang_isCursorDefinition(n) != 0 {
                let name = string(clang_getCursorSpelling(n));
                self.defined.insert(self.qualified(&name));
            }
        }
        for n in inner {
            let Some(loc) = self.place(n) else { continue };
            match clang_getCursorKind(n) {
                CXCursor_EnumDecl => self.enumeration(n, loc),
                _ => self.record(n, loc),
            }
        }
        self.ns.pop();
    }

    /// A C++ class's public member functions, and whether C++ destroys it itself.
    ///
    /// Only public ones: a private member is not Dazzle's to call, and §15.2 makes a private
    /// data member opaque padding for the same reason. A method Dazzle cannot yet name — a
    /// reference parameter, an overload on a type that did not map — is recorded as skipped
    /// and the class keeps everything else (spec §15.2).
    pub(super) unsafe fn collect_methods(
        &mut self,
        c: CXCursor,
        owner: &str,
    ) -> (Vec<Method>, bool) {
        let mut out: Vec<Method> = Vec::new();
        let (mut destructs, mut copyable) = (false, false);
        for m in children(c) {
            let kind = clang_getCursorKind(m);
            // A destructor the class writes for itself is what makes it move-only: C++ runs
            // it, so Dazzle never emits a `drop` for one (spec §15.2).
            if kind == CXCursor_Destructor {
                destructs = clang_CXXMethod_isDefaulted(m) == 0;
                continue;
            }
            if kind == CXCursor_Constructor
                && clang_CXXConstructor_isCopyConstructor(m) != 0
                && clang_getCXXAccessSpecifier(m) == CX_CXXPublic
                && clang_getCursorAvailability(m) != CXAvailability_NotAvailable
            {
                // "unless it also has a copy constructor, which makes C++ RAII types obey
                // Dazzle's rules automatically" (spec §15.2).
                copyable = true;
            }
            // `operator bool()`: Dazzle converts only through an `As` or an `ImplicitAs`.
            if kind == CXCursor_ConversionFunction && clang_getCXXAccessSpecifier(m) == CX_CXXPublic
            {
                if let Some(mloc) = self.place(m) {
                    let name = string(clang_getCursorSpelling(m));
                    self.skip(
                        format!("{owner}::{name}"),
                        mloc,
                        "a conversion operator; Dazzle converts through an `As` or an \
                         `ImplicitAs` (spec §7.2, §10.6)",
                    );
                }
                continue;
            }
            // A member function template is imported only as the instances `[cpp.instantiate]`
            // names (spec §15.4, T-0365); until one is, it is left out saying so. An
            // instantiated class's own are not looked for: its key names the class.
            if kind == CXCursor_FunctionTemplate
                && clang_getCXXAccessSpecifier(m) == CX_CXXPublic
                && self.anchor.is_none()
            {
                if let Some(mloc) = self.place(m) {
                    let full = format!("{owner}::{}", string(clang_getCursorSpelling(m)));
                    self.member_templates.insert(self.qualified(&full), full.clone());
                    self.skip(full, mloc, MEMBER_TEMPLATE);
                }
                continue;
            }
            if !matches!(kind, CXCursor_CXXMethod | CXCursor_Constructor) {
                continue;
            }
            if clang_getCXXAccessSpecifier(m) != CX_CXXPublic {
                continue;
            }
            // A copy or move constructor is C++'s own business: Dazzle copies and moves by
            // the rules of §6.3, and calling one by hand is not how either is spelled.
            if kind == CXCursor_Constructor
                && (clang_CXXConstructor_isCopyConstructor(m) != 0
                    || clang_CXXConstructor_isMoveConstructor(m) != 0)
            {
                continue;
            }
            let Some(mloc) = self.place(m) else { continue };
            let is_ctor = kind == CXCursor_Constructor;
            let mname = if is_ctor { owner.to_owned() } else { string(clang_getCursorSpelling(m)) };
            let full = format!("{owner}::{mname}");
            // An operator is spelled `operator+` in C++ and is not a name Dazzle can write:
            // the class implements the operator trait it stands for (spec §11.2, T-0358).
            // One with no trait is recorded with why, so `dz api` shows it was seen (T-0015).
            // A class's own `operator new` and `delete` are how C++ allocates it, never a call
            // a program writes, so they are passed over without a word (T-0010).
            if !is_ctor && is_allocation(&mname) {
                continue;
            }
            let pending = if !is_ctor && is_operator(&mname) {
                let operands = clang_Cursor_getNumArguments(m).max(0) as usize + 1;
                match pending_operator(operator_symbol(&mname), operands) {
                    Ok(p) => Some(p),
                    Err(reason) => {
                        self.skip(full, mloc, reason);
                        continue;
                    }
                }
            } else {
                None
            };
            let Some(method) = self.method(m, mname, &full, mloc, is_ctor) else { continue };
            match pending {
                None => out.push(method),
                Some(kind) => {
                    let first = clang_getCursorType(clang_Cursor_getArgument(m, 0));
                    let same = clang_Cursor_getNumArguments(m) == 1 && names_class(first, c);
                    let class = OpClass::Named(self.ns.clone(), owner.to_owned());
                    let scope = self.ns.clone();
                    self.operators.push(PendingOp { class, kind, method, same, full, scope });
                }
            }
        }
        (out, destructs && !copyable)
    }

    /// A member function as Dazzle calls it, or `None`, its reason recorded, when a type in
    /// it does not cross.
    pub(super) unsafe fn method(
        &mut self,
        m: CXCursor,
        name: String,
        full: &str,
        loc: Loc,
        is_ctor: bool,
    ) -> Option<Method> {
        if clang_isFunctionTypeVariadic(clang_getCursorType(m)) != 0 {
            self.skip(
                full.to_owned(),
                loc,
                "a variadic function; spec §15.2 imports a fixed-arity one",
            );
            return None;
        }
        let params = self.parameters(m, full, loc)?;
        let result = clang_getCursorResultType(m);
        let ret = if is_ctor { CType::Void } else { self.map_type(result) };
        if let Some(reason) = refused(&ret, Place::Result) {
            let help = (matches!(ret, CType::Std(_)) || ret.is_view()).then(|| self.shim_help(m));
            self.skip_with(full.to_owned(), loc, reason, help);
            return None;
        }
        // A `static` member function has no receiver: Dazzle calls it through the type,
        // `Buffer::make(8)`, as an associated function (spec §7.3, §15.2).
        let receiver = if is_ctor || clang_CXXMethod_isStatic(m) != 0 {
            None
        } else if clang_CXXMethod_isConst(m) != 0 {
            Some(Receiver::Ref)
        } else {
            Some(Receiver::MutRef)
        };
        Some(Method {
            name,
            loc,
            params,
            ret_cast: !is_ctor && self.mismatched_spelling(result).is_some(),
            ret,
            receiver,
            docs: doc_comment(m),
            is_ctor,
            op: None,
            cpp_name: None,
        })
    }

    /// What C++ class `c` inherits from its public bases (T-0018): their public fields and
    /// methods join its own, which hide any of the same name, as in C++. A name two bases
    /// both give is ambiguous to C++ and is not taken. The wrappers call an inherited
    /// method on the derived class, `static_cast<Square*>(p)->doubled()`, so C++ moves the
    /// pointer to the base itself. An inherited field is placed at its offset in the
    /// derived class, which [`base_offsets`] reads after the walk; one of a `virtual` base
    /// has no place C knows, and is left out saying so. Returns the class's bases.
    pub(super) unsafe fn inherit(
        &mut self,
        c: CXCursor,
        owner: &str,
        owner_cpp: &str,
        loc: Loc,
        fields: &mut Vec<Field>,
        methods: &mut Vec<Method>,
    ) -> Vec<String> {
        let (from_fields, from_methods, bases) = self.inherited(c, owner, false, 0);
        let own: HashSet<String> = fields.iter().map(|f| f.name.clone()).collect();
        for (f, through_virtual) in from_fields {
            if own.contains(&f.field.name) {
                continue;
            }
            if through_virtual {
                self.skip(
                    format!("{owner}.{}", f.field.name),
                    loc,
                    "a field of a `virtual` base, whose place in the class C++ decides as the \
                     program runs",
                );
                continue;
            }
            let size = clang_Type_getSizeOf(f.cursor_ty);
            self.base_fields.push((owner_cpp.to_owned(), f.field.name.clone(), size.max(0) as u64));
            fields.push(f.field);
        }
        let own: HashSet<String> =
            methods.iter().filter(|m| !m.is_ctor).map(|m| m.name.clone()).collect();
        methods.extend(from_methods.into_iter().filter(|m| !own.contains(&m.name)));
        bases
    }

    /// The public fields and methods `c`'s public bases give it, each with whether it came
    /// through a `virtual` base, and the bases' C++ paths. `owner` names the class they
    /// are for, in what is recorded.
    pub(super) unsafe fn inherited(
        &mut self,
        c: CXCursor,
        owner: &str,
        through_virtual: bool,
        depth: u32,
    ) -> (Vec<(Inherited, bool)>, Vec<Method>, Vec<String>) {
        let mut per_base = Vec::new();
        let mut bases: Vec<String> = Vec::new();
        if depth > 16 {
            return (Vec::new(), Vec::new(), bases);
        }
        for b in children(c) {
            if clang_getCursorKind(b) != CXCursor_CXXBaseSpecifier
                || clang_getCXXAccessSpecifier(b) != CX_CXXPublic
            {
                continue;
            }
            let ty = clang_getCanonicalType(clang_getCursorType(b));
            let def = clang_getCursorDefinition(clang_getTypeDeclaration(ty));
            if clang_Cursor_isNull(def) != 0 {
                continue;
            }
            let Some(path) = self.cpp_path(def) else { continue };
            let virt = through_virtual || clang_isVirtualBase(b) != 0;
            // A base that is a template's instance, `RefTarget<ShapeSettings>`, has no members
            // in libclang when it is implicit, so they are read from the template with its
            // parameters bound, as `[cpp.instantiate]` reads one (spec §15.4).
            let pattern = clang_getSpecializedCursorTemplate(def);
            let (def, bound, path) =
                if clang_Cursor_isNull(pattern) == 0 && children(def).is_empty() {
                    // Named as the instance, `::JPH::RefTarget<JPH::ShapeSettings>`, which is
                    // what C++ converts to.
                    let path = format!("::{}", spelling(ty).trim_start_matches("::"));
                    (pattern, bind_template_args(pattern, ty), path)
                } else {
                    (def, HashMap::new(), path)
                };
            let outer = std::mem::replace(&mut self.template_args, bound);
            // What a base would record about itself, it records where it is imported.
            let (skipped, operators) = (self.skipped.len(), self.operators.len());
            let mut own_fields = Vec::new();
            self.collect_fields(def, owner, None, false, &mut own_fields);
            let mut own_methods = Vec::new();
            for m in children(def) {
                if clang_getCursorKind(m) != CXCursor_CXXMethod
                    || clang_getCXXAccessSpecifier(m) != CX_CXXPublic
                {
                    continue;
                }
                let name = string(clang_getCursorSpelling(m));
                if is_operator(&name) {
                    continue;
                }
                let Some(mloc) = self.place(m) else { continue };
                let full = format!("{owner}::{name}");
                if let Some(method) = self.method(m, name, &full, mloc, false) {
                    own_methods.push(method);
                }
            }
            self.skipped.truncate(skipped);
            self.operators.truncate(operators);
            self.template_args = outer;
            let (up_fields, up_methods, up_bases) = self.inherited(def, owner, virt, depth + 1);
            let field_names: HashSet<String> = own_fields.iter().map(|f| f.name.clone()).collect();
            let method_names: HashSet<String> =
                own_methods.iter().map(|m| m.name.clone()).collect();
            let mut f: Vec<(Inherited, bool)> = own_fields
                .into_iter()
                .map(|field| {
                    let cursor_ty = field_type(def, &field.name);
                    (Inherited { field, cursor_ty }, virt)
                })
                .collect();
            f.extend(up_fields.into_iter().filter(|(x, _)| !field_names.contains(&x.field.name)));
            own_methods.extend(up_methods.into_iter().filter(|m| !method_names.contains(&m.name)));
            per_base.push((f, own_methods));
            bases.push(path);
            bases.extend(up_bases);
        }
        // A name given by two bases is ambiguous to C++, and so is a base reached twice.
        let mut count: HashMap<String, usize> = HashMap::new();
        for (f, m) in &per_base {
            let names: HashSet<&String> =
                f.iter().map(|(x, _)| &x.field.name).chain(m.iter().map(|m| &m.name)).collect();
            for n in names {
                *count.entry(n.clone()).or_default() += 1;
            }
        }
        let once = |n: &String| count.get(n) == Some(&1);
        let (mut fields, mut methods) = (Vec::new(), Vec::new());
        for (f, m) in per_base {
            fields.extend(f.into_iter().filter(|(x, _)| once(&x.field.name)));
            methods.extend(m.into_iter().filter(|m| once(&m.name)));
        }
        let mut seen: HashMap<String, usize> = HashMap::new();
        for b in &bases {
            *seen.entry(b.clone()).or_default() += 1;
        }
        bases.retain(|b| seen[b] == 1);
        (fields, methods, bases)
    }

    /// One record's members. An anonymous `union { … };` or `struct { … };` written inside
    /// it has no name of its own, and C makes what it holds a member of the enclosing
    /// struct — `event.key` — so its members are collected here too (spec §15.2).
    ///
    /// `owner_cpp` is how C++ spells the owner, which a field of an unnamed struct type
    /// needs to name that type (see [`Walker::unnamed_field_type`]). `in_union`: `c` is an
    /// anonymous union of the owner's, or inside one, so what it holds shares its bytes.
    pub(super) unsafe fn collect_fields(
        &mut self,
        c: CXCursor,
        owner: &str,
        owner_cpp: Option<&str>,
        in_union: bool,
        out: &mut Vec<Field>,
    ) {
        for f in children(c) {
            match clang_getCursorKind(f) {
                CXCursor_FieldDecl => {}
                CXCursor_StructDecl | CXCursor_UnionDecl
                    if clang_Cursor_isAnonymousRecordDecl(f) != 0 =>
                {
                    let shares = in_union || clang_getCursorKind(f) == CXCursor_UnionDecl;
                    self.collect_fields(f, owner, owner_cpp, shares, out);
                    continue;
                }
                _ => continue,
            }
            if let Some(owner_cpp) = owner_cpp {
                self.unnamed_field_type(f, owner, owner_cpp);
            }
            // A private or protected C++ member is not Dazzle's to name. It stays in the
            // type — the layout is the header's, since Dazzle never redeclares it — so it
            // is opaque padding exactly as §15.2 says. A C struct's members come through
            // this as public, which is what they are.
            if matches!(clang_getCXXAccessSpecifier(f), CX_CXXPrivate | CX_CXXProtected) {
                continue;
            }
            let fname = string(clang_getCursorSpelling(f));
            // `unsigned : 3;` is room between two bit-fields, and no field.
            if fname.is_empty() && clang_Cursor_isBitField(f) != 0 {
                continue;
            }
            let Some(floc) = self.place(f) else { continue };
            // A field Dazzle cannot name is left out, not the struct: it is still there in
            // C++, zeroed with the rest, so the layout stays C's own (spec §15.2).
            let bitfield = clang_Cursor_isBitField(f) != 0;
            let width = if bitfield { clang_getFieldDeclBitWidth(f).max(0) as u32 } else { 0 };
            let fty = clang_getCanonicalType(clang_getCursorType(f));
            // A reference member is bound once, by a constructor, and is no object of its
            // own: as a field it would be a pointer Dazzle could write and C++ never reseats,
            // and its bytes are not the referent's size, which is what libclang gives as its
            // size. It stays in the class as bytes, as a private member does, and the class
            // is made only by a constructor (T-0376).
            if matches!(fty.kind, CXType_LValueReference | CXType_RValueReference) {
                self.skip_with(
                    format!("{owner}.{fname}"),
                    floc,
                    "a reference member is bound by a constructor, and is not a field to read \
                     or write"
                        .to_owned(),
                    Some(
                        "read it through a method of the class, or a function of your own in a \
                         C++ file the recipe's `sources` build (spec §15.6)"
                            .to_owned(),
                    ),
                );
                continue;
            }
            // A class kept on the heap is a box in C, a pointer to the object: a member that
            // holds one in place, or points at one, holds the object where Dazzle would read
            // a box (T-0377).
            if self.reaches_box(fty) {
                self.skip_with(
                    format!("{owner}.{fname}"),
                    floc,
                    "it holds or points to a C++ class Dazzle keeps on the heap, which C reaches \
                     only through a box (spec §15.6)"
                        .to_owned(),
                    Some(
                        "reach it through a method of the class, or functions of your own that \
                         read and write it, in a C++ file the recipe's `sources` build \
                         (spec §15.6)"
                            .to_owned(),
                    ),
                );
                continue;
            }
            let read_only = read_only(fty);
            match self.map_type(clang_getCursorType(f)) {
                ty if refused(&ty, Place::Field).is_some() => {
                    let reason = refused(&ty, Place::Field).unwrap_or_default();
                    // A field is reached through functions of the program's own, one that
                    // reads it and one that writes it.
                    let help = (matches!(ty, CType::Std(_)) || ty.is_view()).then(|| {
                        "reach it through functions of your own that read and write it, in \
                         a C++ file the recipe's `sources` build, declared in a header the \
                         recipe imports (spec §15.6)"
                            .to_owned()
                    });
                    self.skip_with(format!("{owner}.{fname}"), floc, reason, help)
                }
                ty => out.push(Field {
                    name: fname,
                    ty,
                    loc: floc,
                    docs: doc_comment(f),
                    bitfield,
                    width,
                    read_only,
                    in_union,
                    // A number under another C type than Dazzle has for it, `char`, is the same
                    // value, and its address another pointer (T-0970). A bit-field has none.
                    c_cast: self
                        .mismatched_spelling(fty)
                        .or_else(|| (!bitfield && mismatched(fty)).then(|| spelling(fty))),
                    c_name: None,
                }),
            }
        }
    }

    /// A field declared with a struct that has no name — `struct { ma_format format; … }
    /// playback;` — would otherwise be left out, and with it the only way to set what it
    /// holds. The struct is imported under the owner's name and the field's,
    /// `ma_device_config_playback`, which C++ spells
    /// `decltype(::ma_device_config::playback)`, so the field maps like any other (spec
    /// §15.2). A struct nested in one of these is reached the same way, one level down.
    unsafe fn unnamed_field_type(&mut self, f: CXCursor, owner: &str, owner_cpp: &str) {
        let decl = clang_getTypeDeclaration(clang_getCanonicalType(clang_getCursorType(f)));
        if !matches!(clang_getCursorKind(decl), CXCursor_StructDecl | CXCursor_UnionDecl)
            || !is_anonymous(decl)
            || clang_isCursorDefinition(decl) == 0
        {
            return;
        }
        let Some(key) = position(decl) else { return };
        if self.anon_names.contains_key(&key) {
            return; // named by a typedef, or already imported through another field
        }
        let Some(loc) = self.place(f) else { return };
        let fname = string(clang_getCursorSpelling(f));
        let name = format!("{owner}_{fname}");
        if !self.claim_type(&name) {
            return;
        }
        let cpp = format!("decltype({owner_cpp}::{fname})");
        self.anon_names.insert(key.clone(), name.clone());
        self.anon_fields.insert(key, cpp.clone());
        let mut fields = Vec::new();
        self.collect_fields(decl, &name, Some(&cpp), false, &mut fields);
        let is_union = clang_getCursorKind(decl) == CXCursor_UnionDecl;
        let kind = DeclKind::Struct {
            fields,
            opaque: false,
            is_union,
            methods: Vec::new(),
            move_only: false,
            consts: Vec::new(),
            bases: Vec::new(),
            type_params: 0,
        };
        if let Some(layout) = self.layout(decl, clang_getCanonicalType(clang_getCursorType(f))) {
            self.layouts.insert(cpp.clone(), layout);
        }
        self.pending_docs = doc_comment(f);
        self.push_cpp(name, cpp, self.ns.clone(), loc, kind);
    }
}

/// Whether a `ty` has a pointer or a reference in it: a member, whoever may name it, a base's, or
/// one of a member that is a class (see [`Layout::points_out`]).
unsafe fn points_out(ty: CXType, depth: usize) -> bool {
    let mut ty = clang_getCanonicalType(ty);
    while ty.kind == CXType_ConstantArray {
        ty = clang_getCanonicalType(clang_getArrayElementType(ty));
    }
    match ty.kind {
        CXType_Pointer | CXType_LValueReference | CXType_RValueReference => {
            // One to a function leads to no memory of the object's.
            let to = clang_getCanonicalType(clang_getPointeeType(ty));
            !matches!(to.kind, CXType_FunctionProto | CXType_FunctionNoProto)
        }
        CXType_Record if depth > 16 => true,
        CXType_Record => {
            let bases = children(members_cursor(clang_getTypeDeclaration(ty)));
            fields_of(ty).into_iter().any(|f| points_out(clang_getCursorType(f), depth + 1))
                || bases.into_iter().any(|m| {
                    clang_getCursorKind(m) == CXCursor_CXXBaseSpecifier
                        && points_out(clang_getCursorType(m), depth + 1)
                })
        }
        _ => false,
    }
}
