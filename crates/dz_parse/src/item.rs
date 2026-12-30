//! Declarations: imports, structs, unions, enums, traits, functions, constants.

use dz_ast::*;
use dz_diag::codes;
use dz_lex::TokenKind;
use dz_span::Span;

use crate::{starts_item, Parser};

impl<'a> Parser<'a> {
    pub(crate) fn parse_file(&mut self) -> SourceFileAst {
        let mut ast = SourceFileAst::default();
        loop {
            self.skip_terminators();
            if self.at_end() {
                break;
            }
            if self.stalled() {
                continue;
            }

            if self.at(TokenKind::Import) {
                ast.imports.push(self.parse_import());
                continue;
            }
            if let Some(ItemKind::Fn(f)) = ast.items.last().map(|i| &i.kind) {
                if let Some(body) = &f.body {
                    let (name, span) = (f.name.name.clone(), body.span);
                    if self.body_closed_early("a declaration", &name, span) {
                        continue;
                    }
                }
            }
            match self.parse_item() {
                Some(item) => ast.items.push(item),
                None => {
                    let span = self.peek_token().span;
                    let found = self.describe_current();
                    // `use std::collections::HashMap`: Rust's `use` (T-0059).
                    if self.at(TokenKind::Ident) && self.cur_text() == "use" {
                        self.error_help(
                            codes::EXPECTED_ITEM,
                            span,
                            "`use` is Rust's; Dazzle's modules are named in `dazzle.toml`",
                            "Rust's `use`",
                            "a dependency `open = true` there, as `std` is, is written bare in \
                             every file (`HashMap`, `List`), and any other by its key \
                             (`rl::DrawText`); to name a path bare in one file, write \
                             `import phys::{ Vec3, Body }` (spec §3.2)",
                        );
                        self.bump();
                        self.recover_to_item();
                        continue;
                    }
                    let word = if self.at(TokenKind::Ident) { self.cur_text() } else { "" };
                    self.error_help(
                        codes::EXPECTED_ITEM,
                        span,
                        format!("expected a declaration, found {found}"),
                        "not the start of a declaration",
                        crate::habits::instead_of(word).unwrap_or(
                            "declarations begin with `fn`, `on`, `struct`, `union`, `enum`, `trait`, \
                             `const`, `macro`, `import`, `pub` or `#[`",
                        ),
                    );
                    self.bump();
                    self.recover_to_item();
                }
            }
        }
        ast.has_cfg_if = self.saw_cfg_if;
        ast.has_macro_calls = self.saw_macro_call;
        ast.has_local_items = self.saw_local_item;
        ast
    }

    // --- imports ----------------------------------------------------------

    fn parse_import(&mut self) -> Import {
        let start = self.start();
        self.bump(); // `import`

        // `import cpp "raylib.h" as rl` (spec §15.1)
        if self.at(TokenKind::Ident) && self.cur_text() == "cpp" {
            self.bump();
            let (header, name) = if self.at(TokenKind::Str) {
                let span = self.bump().span;
                // The text between the quotes. A header name is a path, so of the string
                // escapes only `\\` and `\"` can matter.
                let inner = self
                    .src
                    .get(span.start as usize + 1..(span.end as usize).saturating_sub(1))
                    .unwrap_or("");
                (span, inner.replace("\\\\", "\\").replace("\\\"", "\""))
            } else {
                let span = self.peek_token().span;
                self.error_labeled(
                    codes::EXPECTED_TOKEN,
                    span,
                    "expected a header path string after `import cpp`",
                    "expected a string like \"raylib.h\"",
                );
                (span, String::new())
            };
            let alias = if self.eat(TokenKind::As) { self.parse_ident() } else { None };
            return Import {
                span: self.span_from(start),
                kind: ImportKind::Cpp { header, name, alias },
            };
        }

        let path = match self.parse_path_no_generics() {
            Some(p) => p,
            None => {
                self.recover_to_statement_end();
                return Import { span: self.span_from(start), kind: ImportKind::Error };
            }
        };

        // `import math::{ pow, sqrt }`
        if self.at(TokenKind::ColonColon) && self.peek_at(1) == TokenKind::LBrace {
            self.bump(); // `::`
            self.bump(); // `{`
            let mut names = Vec::new();
            loop {
                self.skip_terminators();
                if self.at(TokenKind::RBrace) || self.at_end() {
                    break;
                }
                if let Some(id) = self.parse_ident() {
                    names.push(id);
                } else {
                    self.recover_to_statement_end();
                    break;
                }
                self.skip_terminators();
                if !self.eat(TokenKind::Comma) {
                    break;
                }
            }
            self.skip_terminators();
            self.expect_in(TokenKind::RBrace, "to close the import list");
            return Import {
                span: self.span_from(start),
                kind: ImportKind::Selective { path, names },
            };
        }

        let alias = if self.eat(TokenKind::As) { self.parse_ident() } else { None };
        Import { span: self.span_from(start), kind: ImportKind::Module { path, alias } }
    }

    // --- items ------------------------------------------------------------

    /// Returns `None` when the current token cannot begin a declaration.
    pub(crate) fn parse_item(&mut self) -> Option<Item> {
        let start = self.start();
        let docs = self.eat_docs();
        // `#if FLAG { … }` among declarations (spec §12.10).
        if self.at_cfg_if_after(&docs) {
            let c = self.parse_cfg_if("a declaration", &mut |p| p.parse_item());
            return Some(Item {
                span: self.span_from(start),
                docs: Vec::new(),
                attrs: Vec::new(),
                vis: Vis::Private,
                kind: ItemKind::CfgIf(c),
            });
        }
        let attrs = self.parse_attrs();
        self.skip_terminators();

        // `#machine Foo(…) { … }` — a macro invocation in declaration position (spec §12.5).
        // `name!(…)` is read here too, so that an `expr` macro written where a declaration
        // goes is reported as that.
        if (self.at(TokenKind::Hash) && self.peek_at(1) == TokenKind::Ident) || self.at_bang_name()
        {
            let call = self.parse_macro_call(false);
            return Some(Item {
                span: self.span_from(start),
                docs,
                attrs,
                vis: Vis::Private,
                kind: ItemKind::MacroInvocation(call),
            });
        }

        let vis_span = self.peek_token().span;
        let mut vis = self.parse_vis();
        // `protected` says "and the types that inherit from this one", which only a
        // member of a type can mean (spec §4, §7.3, 18.32).
        if vis == Vis::Protected {
            self.error_help(
                codes::EXPECTED_TOKEN,
                vis_span,
                "`protected` is only for a struct's members",
                "nothing inherits from a declaration at module scope",
                "a declaration is `private` (the default), `pub(module)` or `pub`; \
                 `protected` belongs on a field or a method (spec §4)",
            );
            vis = Vis::Private;
        }

        let kind = match self.peek() {
            TokenKind::Fn => ItemKind::Fn(self.parse_fn()),
            TokenKind::Ident if self.at_event() => {
                if vis != Vis::Private {
                    self.error_help(
                        codes::EXPECTED_TOKEN,
                        vis_span,
                        "an event has no visibility",
                        "no code can call it",
                        "remove it: `on start() { … }` is run by the program itself (spec §3.1)",
                    );
                    vis = Vis::Private;
                }
                ItemKind::Fn(self.parse_fn())
            }
            // `events` is a word of the language only here, as `on` is.
            TokenKind::Ident
                if self.cur_text() == "events"
                    && matches!(self.peek_at(1), TokenKind::Lt | TokenKind::LBrace) =>
            {
                ItemKind::Events(self.parse_events())
            }
            TokenKind::Mut if self.peek_at(1) == TokenKind::Fn => ItemKind::Fn(self.parse_fn()),
            TokenKind::Unsafe if self.at_unsafe_fn() => ItemKind::Fn(self.parse_fn()),
            TokenKind::Extern if self.peek_at(1) == TokenKind::Fn => ItemKind::Fn(self.parse_fn()),
            TokenKind::Struct => ItemKind::Struct(self.parse_struct()),
            // `view struct` (spec §6.7): `view` is a keyword only before `struct`, `type`
            // and a type parameter, so it stays a name everywhere else.
            TokenKind::Ident
                if self.cur_text() == "view" && self.peek_at(1) == TokenKind::Struct =>
            {
                ItemKind::Struct(self.parse_struct())
            }
            TokenKind::Union => ItemKind::Union(self.parse_union()),
            TokenKind::Enum => ItemKind::Enum(self.parse_enum()),
            TokenKind::Trait => ItemKind::Trait(self.parse_trait()),
            TokenKind::Impl => ItemKind::Impl(self.parse_impl()),
            TokenKind::Const => ItemKind::Const(self.parse_const()),
            TokenKind::Static => ItemKind::Static(self.parse_static()),
            TokenKind::Macro => ItemKind::Macro(self.parse_macro_decl()),
            _ => {
                // A visibility or attribute prefix commits us to a declaration, so report
                // here rather than making the caller guess.
                if vis != Vis::Private || !attrs.is_empty() || !docs.is_empty() {
                    let span = self.peek_token().span;
                    let found = self.describe_current();
                    self.error_labeled(
                        codes::EXPECTED_ITEM,
                        span,
                        format!("expected a declaration after this, found {found}"),
                        "expected `fn`, `struct`, `union`, `enum`, `trait`, `impl`, `const` or \
                         `macro`",
                    );
                    self.recover_to_item();
                    ItemKind::Error
                } else {
                    return None;
                }
            }
        };

        Some(Item { span: self.span_from(start), docs, attrs, vis, kind })
    }

    fn parse_vis(&mut self) -> Vis {
        // `protected` stands alone rather than being a `pub(...)` form: it is not a wider
        // `pub`, it is a different axis — reachable by derived types rather than by a
        // module or by everyone (spec §4, §7.3, 18.32).
        if self.eat(TokenKind::Protected) {
            return Vis::Protected;
        }
        if !self.eat(TokenKind::Pub) {
            return Vis::Private;
        }
        if self.at(TokenKind::LParen) {
            self.bump();
            // `pub(module)` — `module` is a keyword, so match the token not the text.
            if self.at(TokenKind::Module) {
                self.bump();
                self.expect_in(TokenKind::RParen, "to close `pub(module)`");
                return Vis::Module;
            }
            let span = self.peek_token().span;
            self.error_help(
                codes::EXPECTED_TOKEN,
                span,
                "expected `module` in `pub(...)`",
                "only `pub(module)` is valid here",
                "visibility is `private` (the default), `pub(module)` or `pub` (spec §4)",
            );
            while !self.at(TokenKind::RParen) && !self.at_end() && !self.at(TokenKind::Terminator) {
                self.bump();
            }
            self.eat(TokenKind::RParen);
            return Vis::Module;
        }
        Vis::Public
    }

    // --- attributes -------------------------------------------------------

    /// At `#if`, past the `docs` above it? They speak of nothing there: which declaration it
    /// holds, or how many, is the branch's (spec §2.3, T-1104).
    fn at_cfg_if_after(&mut self, docs: &Docs) -> bool {
        let Some(first) = docs.first() else { return self.at_cfg_if() };
        self.skip_terminators();
        if !self.at_cfg_if() {
            return false;
        }
        self.error_help(
            codes::EXPECTED_ITEM,
            *first,
            "a doc comment belongs to a declaration, and `#if` is none",
            "nothing here for it to document",
            "write it inside the branch, above the declaration it is about, or as a plain \
             comment, `//` (spec §2.3)",
        );
        true
    }

    pub(crate) fn parse_attrs(&mut self) -> Vec<Attr> {
        let mut attrs = Vec::new();
        loop {
            self.skip_terminators();
            if !(self.at(TokenKind::Hash) && self.peek_at(1) == TokenKind::LBracket) {
                break;
            }
            let mut start = self.start();
            self.bump(); // `#`
            self.bump(); // `[`
                         // `#[test, main_thread]`: said once, and every one of them read (T-1103).
            let (first, mut spans, mut said) = (self.start(), Vec::new(), None);
            loop {
                let own = self.start();
                let name = self.parse_ident_or_error();
                let args =
                    if self.at(TokenKind::LParen) { self.parse_attr_args() } else { Vec::new() };
                spans.push(self.span_from(own));
                attrs.push(Attr { span: self.span_from(start), name, args });
                if !(self.at(TokenKind::Comma) && self.peek_at(1) == TokenKind::Ident) {
                    break;
                }
                if said.is_none() {
                    let reported = self.report_help(
                        codes::EXPECTED_TOKEN,
                        self.peek_token().span,
                        "each attribute has brackets of its own",
                        "a second attribute in one pair of brackets",
                        "write each on a line of its own, `#[test]` and then `#[main_thread]` \
                         (spec §12.8)",
                    );
                    said = Some((reported, self.diags.len()));
                }
                self.bump(); // `,`
                start = self.start();
            }
            let all = self.span_from(first);
            self.expect_in(TokenKind::RBracket, "to close the attribute");
            // The last one's brackets are the whole of `#[…]`, as the only one's are.
            if let Some(last) = attrs.last_mut() {
                last.span = self.span_from(start);
            }
            if let Some((_, reports)) = said.filter(|(reported, _)| *reported) {
                let line = self.src.get(..first as usize).unwrap_or_default();
                let line = &line[line.rfind('\n').map_or(0, |i| i + 1)..];
                let indent: String = line.chars().take_while(|c| matches!(c, ' ' | '\t')).collect();
                let each: Vec<&str> =
                    spans.iter().map(|s| self.src.get(s.range()).unwrap_or_default()).collect();
                let text = each.join(&format!("]\n{indent}#["));
                self.fix_after(reports, "give each its own brackets", all, &text);
            }
        }
        attrs
    }

    fn parse_attr_args(&mut self) -> Vec<AttrArg> {
        let mut args = Vec::new();
        self.bump(); // `(`
        loop {
            self.skip_terminators();
            if self.at(TokenKind::RParen) || self.at_end() {
                break;
            }
            if self.stalled() {
                continue;
            }

            if self.at(TokenKind::Ident) {
                // `cfg(os = "windows")` or a nested `derive(Serialize)`.
                match self.peek_at(1) {
                    TokenKind::Eq => {
                        let key = self.parse_ident_or_error();
                        self.bump();
                        let value = self.parse_expr();
                        args.push(AttrArg::KeyValue { key, value });
                    }
                    TokenKind::LParen => {
                        let start = self.start();
                        let name = self.parse_ident_or_error();
                        let inner = self.parse_attr_args();
                        args.push(AttrArg::Nested(Attr {
                            span: self.span_from(start),
                            name,
                            args: inner,
                        }));
                    }
                    _ => args.push(AttrArg::Ident(self.parse_ident_or_error())),
                }
            } else {
                args.push(AttrArg::Literal(self.parse_expr()));
            }

            self.skip_terminators();
            if !self.eat(TokenKind::Comma) {
                break;
            }
        }
        self.expect_in(TokenKind::RParen, "to close the attribute arguments");
        args
    }

    // --- generics ---------------------------------------------------------

    /// A function's name. A keyword followed by the parameters or the type parameters, `fn
    /// own(&self)`, was meant as the name: said once and taken as it, so the rest of the
    /// signature parses. Left where it was, it was read again as what it begins, `own` as an
    /// `own` field in a struct, and one mistake gave four errors (T-0590).
    fn parse_fn_name(&mut self) -> Ident {
        if self.peek().is_keyword() && matches!(self.peek_at(1), TokenKind::LParen | TokenKind::Lt)
        {
            let t = self.bump();
            let name = self.prev_text();
            self.error_help(
                codes::EXPECTED_TOKEN,
                t.span,
                format!("expected a name, found keyword `{name}`"),
                "a keyword cannot name a function",
                format!("choose another name: `{name}` is a keyword (spec §2.7)"),
            );
            return Ident::new(t.span, name);
        }
        self.parse_ident_or_error()
    }

    pub(crate) fn parse_generics(&mut self) -> Generics {
        let start = self.start();
        if !self.at(TokenKind::Lt) {
            return Generics { span: self.span_from(start), params: Vec::new() };
        }
        self.bump();
        let mut params = Vec::new();
        loop {
            self.skip_terminators();
            if self.at(TokenKind::Gt) || self.at_end() {
                break;
            }
            if self.stalled() {
                continue;
            }
            let p_start = self.start();
            // `view T` (spec §6.7): `view` followed by a name, so a parameter named `view`
            // is still one.
            let is_view = self.at(TokenKind::Ident)
                && self.cur_text() == "view"
                && matches!(self.peek_at(1), TokenKind::Ident | TokenKind::DotDot);
            if is_view {
                self.bump();
            }
            // `ref A` (spec §22.8): `ref` followed by a name, so a parameter named `ref` is
            // still one.
            let is_ref = !is_view
                && self.at(TokenKind::Ident)
                && self.cur_text() == "ref"
                && matches!(self.peek_at(1), TokenKind::Ident);
            if is_ref {
                self.bump();
            }
            // `<const N: usize>`: Rust's and C++'s, read as a parameter so the type goes on (T-1242).
            if self.at(TokenKind::Const) {
                let span = self.bump().span;
                self.error_help(
                    codes::EXPECTED_TOKEN,
                    span,
                    "a parameter in `<…>` is a type, never a number",
                    "no constant parameters",
                    "write the size where it is used, `items: [16]T`, from a `const` if it is \
                     used twice, or keep a `List<T>`, whose size is known as the program runs \
                     (spec §8.1)",
                );
                self.parse_ident();
                while !matches!(
                    self.peek(),
                    TokenKind::Comma
                        | TokenKind::Gt
                        | TokenKind::LBrace
                        | TokenKind::LParen
                        | TokenKind::Terminator
                        | TokenKind::Eof
                ) {
                    self.bump();
                }
                if !self.eat(TokenKind::Comma) {
                    break;
                }
                continue;
            }
            // `..T`: a pack (spec §8.7).
            let is_pack = self.eat(TokenKind::DotDot);
            let name = self.parse_ident_or_error();
            let mut bounds = Vec::new();
            if self.eat(TokenKind::Colon) {
                // A bound may carry type arguments: `T: Mul<f32>`, `I: Iterate<Item>`.
                while let Some(p) = self.parse_type_path() {
                    bounds.push(p);
                    if !self.eat(TokenKind::Plus) {
                        break;
                    }
                }
            }
            // `Rhs = Self` (spec §11.2).
            let default = if self.eat(TokenKind::Eq) { Some(self.parse_type()) } else { None };
            params.push(GenericParam {
                span: self.span_from(p_start),
                is_view,
                is_ref,
                is_pack,
                name,
                bounds,
                default,
            });
            if !self.eat(TokenKind::Comma) {
                break;
            }
        }
        self.expect_gt("to close the generic parameter list");
        Generics { span: self.span_from(start), params }
    }

    // --- functions --------------------------------------------------------

    /// `on start(`, `on sdl::frame(` (spec §3.1): `on` is a word of the language only here, before
    /// the name of an event, so it stays a name everywhere else.
    pub(crate) fn at_event(&self) -> bool {
        self.at(TokenKind::Ident)
            && self.cur_text() == "on"
            && self.peek_at(1) == TokenKind::Ident
            && matches!(
                self.peek_at(2),
                TokenKind::LParen | TokenKind::ColonColon | TokenKind::Lt | TokenKind::LBrace
            )
    }

    /// The event's name with the `on` before it, `on start`, however it is spaced.
    fn parse_event_name(&mut self) -> Ident {
        let start = self.start();
        self.bump(); // `on`
        let mut name = format!("{}{}", dz_ast::EVENT, self.parse_ident_or_error().name);
        while self.eat(TokenKind::ColonColon) {
            name.push_str("::");
            name.push_str(&self.parse_ident_or_error().name);
        }
        Ident::new(self.span_from(start), name)
    }

    /// `unsafe fn` (spec §5.2). `unsafe mut fn` is recognised too, so the removed `mut` gets
    /// its own diagnostic rather than derailing the declaration.
    fn at_unsafe_fn(&self) -> bool {
        self.peek_at(1) == TokenKind::Fn
            || (self.peek_at(1) == TokenKind::Mut && self.peek_at(2) == TokenKind::Fn)
    }

    /// At `virtual` or `override`, is a method what follows? Anything else leaves the
    /// keyword to the member parser, which says what was expected instead of producing a
    /// confusing error from halfway through a signature (spec §7.3).
    fn at_dispatched_fn(&self) -> bool {
        self.peek_at(1) == TokenKind::Fn
            || (self.peek_at(1) == TokenKind::Unsafe
                && (self.peek_at(2) == TokenKind::Fn
                    || (self.peek_at(2) == TokenKind::Mut && self.peek_at(3) == TokenKind::Fn)))
            || (self.peek_at(1) == TokenKind::Mut && self.peek_at(2) == TokenKind::Fn)
    }

    /// Called at `fn` or `unsafe fn`, optionally behind `virtual` or `override` — or at
    /// any of those with the removed `mut` before `fn`; the caller has checked that `fn`
    /// follows the modifiers.
    /// Whether a function's body follows: a `{`, or, where it was left out, a line that can
    /// only be a statement (T-1242). A function with no body has a declaration after it.
    fn at_body(&self) -> bool {
        self.at(TokenKind::LBrace)
            || self.line_ended()
                && self.statement_at(usize::from(self.at(TokenKind::Terminator)))
                && self.closes_more_than_it_opens()
    }

    pub(crate) fn parse_fn(&mut self) -> FnDecl {
        let start = self.start();
        // `extern fn` (spec §7.2): only ever at module scope, where the item parser checked
        // that `fn` follows.
        let is_extern = self.eat(TokenKind::Extern);
        // `virtual fn` and `override fn` (spec §7.3, 18.32), before `unsafe` so that
        // `virtual unsafe fn` reads in the order it is written.
        let dispatch = if self.eat(TokenKind::Virtual) {
            Dispatch::Virtual
        } else if self.eat(TokenKind::Override) {
            Dispatch::Override
        } else {
            Dispatch::Static
        };
        let is_unsafe = self.eat(TokenKind::Unsafe);
        // `mut fn` said what `&mut self` already says, and the two could disagree (r15,
        // spec §18.34). Reported, then parsed as if absent — the receiver decides.
        if self.at(TokenKind::Mut) {
            let t = self.bump();
            if self.report_help(
                codes::MUT_FN_REMOVED,
                t.span,
                "`mut fn` is no longer part of Dazzle",
                "remove this `mut`",
                "a method that mutates says so by its receiver: `fn name(&mut self)` (spec §7.3)",
            ) {
                // Up to the `fn`, so the space after `mut` goes with it.
                let to = self.peek_token().span.start;
                self.fix_last("remove `mut`", Span { start: t.span.start, end: to }, "");
            }
        }
        let name = if self.at_event() {
            self.parse_event_name()
        } else {
            self.bump(); // `fn`
            self.parse_fn_name()
        };
        self.parse_fn_after_name(start, is_unsafe, is_extern, dispatch, name)
    }

    fn parse_fn_after_name(
        &mut self,
        start: u32,
        is_unsafe: bool,
        is_extern: bool,
        dispatch: Dispatch,
        name: Ident,
    ) -> FnDecl {
        let generics = self.parse_generics();
        let (self_param, params) = self.parse_params();
        // `!->` in place of `->` marks the signature fallible (spec §9). A fallible
        // function with no return type is legal — it either succeeds with nothing or
        // fails — so the marker is recorded even when no type follows.
        // `fn f(x: i32): i32`, as Kotlin, Swift's closures and TypeScript write it.
        let colon = self.at(TokenKind::Colon);
        if colon {
            let span = self.peek_token().span;
            if self.report_help(
                codes::EXPECTED_TOKEN,
                span,
                "what a function returns is written after `->`",
                "not `:`",
                "write `fn f(x: i32) -> i32 { … }` (spec §7.2)",
            ) {
                self.fix_last("write `->`", span, " ->");
            }
            self.bump();
        }
        let fallible = self.at(TokenKind::BangArrow);
        let ret = if colon || self.eat(TokenKind::Arrow) || self.eat(TokenKind::BangArrow) {
            Some(self.parse_type())
        } else {
            None
        };
        // `-> ^T in self@items`, `-> str in (a, b)` and `kills self@items` (spec §6.7).
        let in_start = self.start();
        let (ret_ties, ret_in_span) = if ret.is_some() && self.eat(TokenKind::In) {
            let paths = self.parse_in_list();
            (paths, Some(self.span_from(in_start)))
        } else {
            (Vec::new(), None)
        };
        // `kills …`, `sends … to …` and `lends …`, each at most once and in any order; the
        // formatter writes them in that order (D-0097, spec §22.12).
        let (mut kills, mut kills_span) = (Vec::new(), None);
        let (mut sends, mut sends_span) = (Vec::new(), None);
        let (mut lends, mut lends_span) = (Vec::new(), None);
        loop {
            let clause_start = self.start();
            if kills_span.is_none() && self.eat(TokenKind::Kills) {
                kills = self.parse_kills(false);
                kills_span = Some(self.span_from(clause_start));
            } else if sends_span.is_none() && self.eat(TokenKind::Sends) {
                sends = self.parse_sends(false);
                sends_span = Some(self.span_from(clause_start));
            } else if lends_span.is_none() && self.eat(TokenKind::Lends) {
                lends = self.parse_kills(false);
                lends_span = Some(self.span_from(clause_start));
            } else {
                break;
            }
        }

        let body = self.at_body().then(|| self.parse_block());
        FnDecl {
            span: self.span_from(start),
            is_unsafe,
            is_extern,
            dispatch,
            name,
            generics,
            self_param,
            params,
            ret,
            ret_ties,
            ret_in_span,
            fallible,
            kills,
            kills_span,
            sends,
            sends_span,
            lends,
            lends_span,
            body,
            base_init: None,
            part_left_out: false,
        }
    }

    /// The pairs after `sends`, the keyword already consumed: `what to to`, separated by
    /// commas (D-0097). `to` is read as a word here, not a keyword, so it stays free as a
    /// name everywhere else. A pair missing its `to` is reported and left out. A list in
    /// parentheses is accepted anywhere; a function type needs one for more than a pair, as
    /// for `kills` ([`Self::parse_kills`]).
    pub(crate) fn parse_sends(&mut self, in_type: bool) -> Vec<Send> {
        let mut pairs = Vec::new();
        let parenthesised = self.eat(TokenKind::LParen);
        loop {
            let start = self.start();
            let Some(what) = self.parse_tie_path() else { break };
            if self.at(TokenKind::Ident) && self.text_at(self.pos) == "to" {
                self.bump();
                if let Some(to) = self.parse_tie_path() {
                    pairs.push(Send { span: self.span_from(start), what, to });
                }
            } else {
                let at = self.peek_token().span;
                self.report_help(
                    codes::SENDS_NEEDS_TO,
                    at,
                    "a `sends` names where the value goes, after `to`",
                    "expected `to` here",
                    "write `sends from[*] to store`: what one input owns, then the input it is \
                     handed to (D-0097)",
                );
            }
            if (in_type && !parenthesised) || !self.eat(TokenKind::Comma) {
                break;
            }
        }
        if parenthesised {
            self.expect_in(TokenKind::RParen, "to close the `sends` list");
        }
        pairs
    }

    /// `self@items`, `world.enemies@items`, `list[*]@text`, or a bare `world` (spec §6.7).
    /// A path that breaks off is reported and kept as far as it got.
    pub(crate) fn parse_tie_path(&mut self) -> Option<TiePath> {
        let start = self.start();
        let mut module = Vec::new();
        let mut root = if self.at(TokenKind::SelfValue) {
            let t = self.bump();
            Ident::new(t.span, "self")
        } else if self.at(TokenKind::Ident) {
            self.parse_ident_or_error()
        } else {
            self.expected_tie_path("expected a parameter, `self` or a static here");
            return None;
        };
        // `world::SCORES@items`: a static in another module, named as an expression names
        // it (spec §6.7).
        while root.name != "self" && self.at(TokenKind::ColonColon) {
            self.bump();
            if !self.at(TokenKind::Ident) {
                self.expected_tie_path("expected a static's name after `::`");
                break;
            }
            module.push(std::mem::replace(&mut root, self.parse_ident_or_error()));
        }
        let mut steps = Vec::new();
        loop {
            if self.eat(TokenKind::Dot) {
                if !self.at(TokenKind::Ident) {
                    self.expected_tie_path("expected a field name after `.`");
                    break;
                }
                steps.push(TieStep::Field(self.parse_ident_or_error()));
            } else if self.eat(TokenKind::At) {
                // `@[Position]`: a keyed tie, one type's part (spec §22.8).
                if self.at(TokenKind::LBracket) {
                    let open = self.start();
                    self.bump();
                    let ty = self.parse_type();
                    self.expect_in(TokenKind::RBracket, "to close `@[…]`");
                    steps.push(TieStep::Keyed(ty, self.span_from(open), true));
                    continue;
                }
                // `self@*`: anywhere in the value, what it owns included (spec §6.7, T-0460).
                // A tie no type can declare, as `@home` is, so the checker says where it may
                // stand.
                if self.at(TokenKind::Star) {
                    let star = self.bump();
                    steps.push(TieStep::Tie(Ident::new(star.span, "*")));
                    continue;
                }
                if !self.at(TokenKind::Ident) {
                    self.expected_tie_path("expected a tie's name after `@`");
                    break;
                }
                steps.push(TieStep::Tie(self.parse_ident_or_error()));
            } else if self.at(TokenKind::LBracket) {
                // `[*]`, or `[T]` for one type's part of a keyed value (spec §22.8); never an
                // index, since a path names every element.
                let open = self.start();
                self.bump();
                if self.at(TokenKind::Ident) || self.at(TokenKind::Amp) {
                    let ty = self.parse_type();
                    self.expect_in(TokenKind::RBracket, "to close `[…]`");
                    steps.push(TieStep::Keyed(ty, self.span_from(open), false));
                    continue;
                }
                if !self.eat(TokenKind::Star) {
                    self.expected_tie_path("expected `*`: a tie path names every element, `[*]`");
                    // `xs[1]`: the index is the mistake, so it goes with the report, and
                    // the `]` and the body after it still parse.
                    if !self.at(TokenKind::RBracket) && self.peek_at(1) == TokenKind::RBracket {
                        self.bump();
                    }
                }
                self.expect_in(TokenKind::RBracket, "to close `[*]`");
                steps.push(TieStep::Elements(self.span_from(open)));
            } else {
                break;
            }
        }
        Some(TiePath { span: self.span_from(start), module, root, steps })
    }

    fn expected_tie_path(&mut self, label: &str) {
        let found = self.describe_current();
        let span = self.peek_token().span;
        self.error_help(
            codes::EXPECTED_TIE_PATH,
            span,
            format!("expected a tie path, found {found}"),
            label,
            "a tie path is a parameter or `self`, then fields, `[*]` for any element and \
             `@name` for a tie: `self@items`, `world.enemies@items` (spec §6.7)",
        );
    }

    /// The paths after `kills`, the keyword already consumed. A list in parentheses is
    /// accepted anywhere; a function type needs one for more than a path, since a comma
    /// after a bare path there could begin its next parameter (spec §6.7).
    pub(crate) fn parse_kills(&mut self, in_type: bool) -> Vec<TiePath> {
        let mut paths = Vec::new();
        let parenthesised = self.eat(TokenKind::LParen);
        while let Some(p) = self.parse_tie_path() {
            paths.push(p);
            if (in_type && !parenthesised) || !self.eat(TokenKind::Comma) {
                break;
            }
        }
        if parenthesised {
            self.expect_in(TokenKind::RParen, "to close the `kills` list");
        }
        paths
    }

    /// The paths after a result's `in`, the keyword already consumed: one path, or several
    /// in parentheses, since a bare comma would read as the next path of a `kills` clause
    /// (spec §6.7). A function type's result takes the same list.
    pub(crate) fn parse_in_list(&mut self) -> Vec<TiePath> {
        if !self.eat(TokenKind::LParen) {
            return self.parse_tie_path().into_iter().collect();
        }
        let mut paths = Vec::new();
        while let Some(p) = self.parse_tie_path() {
            paths.push(p);
            if !self.eat(TokenKind::Comma) || self.at(TokenKind::RParen) {
                break;
            }
        }
        self.expect_in(TokenKind::RParen, "to close the `in` list");
        paths
    }

    /// `in path` after a type, where it says where a reference points (spec §6.7).
    fn parse_in_tie(&mut self) -> Option<TiePath> {
        if self.eat(TokenKind::In) {
            self.parse_tie_path()
        } else {
            None
        }
    }

    /// `into @list` after a parameter's type: the tie of the value being made the argument
    /// fills (spec §6.7, D-0155). `into` is a keyword only before `@`, so a parameter may
    /// still be named `into`. A missing name after the `@` is reported, and nothing kept.
    fn parse_into_tie(&mut self) -> Option<Ident> {
        if !(self.at(TokenKind::Ident) && self.cur_text() == "into")
            || self.peek_at(1) != TokenKind::At
        {
            return None;
        }
        self.bump(); // `into`
        self.bump(); // `@`
        if self.at(TokenKind::Ident) {
            self.parse_ident()
        } else {
            let t = self.peek_token().span;
            self.error_help(
                codes::EXPECTED_TOKEN,
                t,
                "expected the name of a tie after `into @`",
                "expected a tie's name",
                "`into @list` names a tie the struct declares, `tie @list = m_list` (spec §6.7)",
            );
            None
        }
    }

    fn parse_params(&mut self) -> (Option<SelfParam>, Vec<Param>) {
        let mut self_param = None;
        let mut params = Vec::new();
        if !self.expect_in(TokenKind::LParen, "to begin the parameter list") {
            return (self_param, params);
        }
        loop {
            self.skip_terminators();
            if self.at(TokenKind::RParen) || self.at_end() {
                break;
            }
            if self.stalled() {
                continue;
            }

            let p_start = self.start();

            // `&self` / `&mut self`
            if self.at(TokenKind::Amp)
                && (self.peek_at(1) == TokenKind::SelfValue
                    || (self.peek_at(1) == TokenKind::Mut
                        && self.peek_at(2) == TokenKind::SelfValue))
            {
                self.bump();
                let is_mut = self.eat(TokenKind::Mut);
                self.bump(); // `self`
                if self_param.is_none() && params.is_empty() {
                    self_param = Some(SelfParam { span: self.span_from(p_start), is_mut });
                } else {
                    let span = self.span_from(p_start);
                    self.error_labeled(
                        codes::EXPECTED_TOKEN,
                        span,
                        "`self` must be the first parameter",
                        "move this to the front of the parameter list",
                    );
                }
            } else if self.at(TokenKind::SelfValue)
                || (self.at(TokenKind::Mut) && self.peek_at(1) == TokenKind::SelfValue)
            {
                // `mut self` is a by-value receiver, which Dazzle has none of either.
                self.eat(TokenKind::Mut);
                let t = self.bump();
                self.error_help(
                    codes::EXPECTED_TOKEN,
                    t.span,
                    "`self` must be taken by reference",
                    "expected `&self` or `&mut self`",
                    "a method takes `&self` to read, or `&mut self` to mutate — spec §7.3",
                );
                if self_param.is_none() {
                    self_param = Some(SelfParam { span: t.span, is_mut: false });
                }
            } else {
                // `mut it: T`: the parameter is writable in the body (spec §7.2).
                let is_mut = self.eat(TokenKind::Mut);
                let Some(name) = self.parse_ident() else {
                    // Not a parameter at all: stop rather than reporting a missing `:`,
                    // a missing type and a missing `)` for the same character.
                    break;
                };
                if !self.at(TokenKind::Colon) && self.clause_went_on(self.pos - 1) {
                    if !self.eat(TokenKind::Comma) {
                        break;
                    }
                    continue;
                }
                self.expect_in(TokenKind::Colon, "after a parameter name");
                // `args: ..T` (spec §7.2). Whether it may be here — last, without a default —
                // is the checker's to say, so a mistake still parses into a whole list.
                let variadic = self.eat(TokenKind::DotDot);
                let ty = self.parse_type();
                let tie = self.parse_in_tie();
                let into = self.parse_into_tie();
                let default = if self.eat(TokenKind::Eq) { Some(self.parse_expr()) } else { None };
                params.push(Param {
                    span: self.span_from(p_start),
                    is_mut,
                    name,
                    ty,
                    default,
                    variadic,
                    tie,
                    into,
                });
            }

            self.skip_terminators();
            if !self.eat(TokenKind::Comma) {
                break;
            }
        }
        self.skip_terminators();
        self.expect_in(TokenKind::RParen, "to close the parameter list");
        (self_param, params)
    }

    // --- structs ----------------------------------------------------------

    fn parse_struct(&mut self) -> StructDecl {
        let start = self.start();
        let is_view = self.at(TokenKind::Ident) && self.cur_text() == "view";
        if is_view {
            self.bump(); // `view`
        }
        self.bump(); // `struct`
        let name = self.parse_ident_or_error();
        let generics = self.parse_generics();
        // `: Base` — at most one, and never a trait (spec §7.3, §7.6).
        let base = if self.eat(TokenKind::Colon) { self.parse_type_path() } else { None };
        if base.is_some() && self.at(TokenKind::Plus) {
            let span = self.peek_token().span;
            self.error_help(
                codes::EXPECTED_TOKEN,
                span,
                "a struct has at most one base",
                "a second base here",
                "inheritance is single (spec §7.3); a trait is implemented with \
                 `impl Trait for Type { … }`, not listed after `:` (spec §7.6)",
            );
            while self.eat(TokenKind::Plus) {
                self.parse_type_path();
            }
        }
        let members = self.parse_members(&name.name, true);
        StructDecl { span: self.span_from(start), is_view, name, generics, base, members }
    }

    /// `impl Trait for Type { … }`, `impl<T: Copy> Copy for Buffer<T> { … }` (spec §7.6).
    fn parse_impl(&mut self) -> ImplDecl {
        let start = self.start();
        self.bump(); // `impl`
        let generics = self.parse_generics();
        let trait_path = self.parse_type_path();
        if trait_path.is_none() {
            let span = self.peek_token().span;
            let found = self.describe_current();
            self.error_help(
                codes::EXPECTED_TOKEN,
                span,
                format!("expected the trait being implemented, found {found}"),
                "expected a trait",
                "an implementation is written `impl Trait for Type { … }`, and a struct's \
                 methods outside its body `impl Type { … }` (spec §7.6, §7.3)",
            );
        }
        // `impl World { … }`: what was read is the type, and its methods are its own
        // (spec §7.3, D-0139).
        if let Some(path) = trait_path.clone().filter(|_| self.at(TokenKind::LBrace)) {
            let self_ty = Type { span: path.span, kind: TypeKind::Path(path) };
            let name = self_ty_name(&self_ty);
            let items = self.parse_members(&name, true);
            return ImplDecl {
                span: self.span_from(start),
                generics,
                trait_path: None,
                inherent: true,
                self_ty,
                items,
            };
        }
        self.expect_in(TokenKind::For, "between the trait and the type it is implemented for");
        let self_ty = self.parse_type();
        let items = self.parse_members("", false);
        ImplDecl {
            span: self.span_from(start),
            generics,
            trait_path,
            inherent: false,
            self_ty,
            items,
        }
    }
}

/// The name an `impl World { … }` block's type is spelt with, `World` in `Grid<T>`'s place
/// too: a member of that name is a constructor, which the block may not hold (spec §7.3).
fn self_ty_name(ty: &Type) -> String {
    match &ty.kind {
        TypeKind::Path(p) => p.segments.last().map(|s| s.name.name.clone()).unwrap_or_default(),
        _ => String::new(),
    }
}

impl Parser<'_> {
    /// `: Allocator + Drawable`, `: Mul<f32> + Mul<Vec2>` — a type position, so `<` is
    /// always generic arguments. The expression-style path used to be read here, and it
    /// accepts `>` only before `::`, `(` or `{`, which made `Mul<f32> + …` a syntax error.
    fn parse_trait_list(&mut self) -> Vec<Path> {
        let mut traits = Vec::new();
        if self.eat(TokenKind::Colon) {
            while let Some(p) = self.parse_type_path() {
                traits.push(p);
                if !self.eat(TokenKind::Plus) {
                    break;
                }
            }
        }
        traits
    }

    /// `own_methods`: the members are a type's own, in its body or an `impl Type { … }`, not
    /// a trait's or an implementation's of one.
    fn parse_members(&mut self, struct_name: &str, own_methods: bool) -> Vec<Member> {
        let mut members = Vec::new();
        if !self.open_brace("to begin the body") {
            return members;
        }
        loop {
            self.skip_terminators();
            if self.at(TokenKind::RBrace) || self.at_end() || self.at_next_declaration() {
                break;
            }
            if self.stalled() {
                continue;
            }
            if let Some(MemberKind::Fn(f) | MemberKind::Ctor(f)) = members.last().map(|m| &m.kind) {
                if let Some(body) = &f.body {
                    let (name, span) = (f.name.name.clone(), body.span);
                    if self.body_closed_early("a member", &name, span) {
                        continue;
                    }
                }
            }
            members.push(self.parse_member(struct_name, own_methods));
        }
        self.expect_in(TokenKind::RBrace, "to close the body");
        members
    }

    /// Whether what follows is a declaration no body holds, in a file with a `}` too few: the
    /// body ends here, and that is the one thing to say of it (T-1242).
    pub(crate) fn at_next_declaration(&self) -> bool {
        use TokenKind::*;
        let mut n = 0;
        while matches!(self.peek_at(n), DocComment | Terminator) {
            n += 1;
        }
        if self.peek_at(n) == Pub {
            n += 1;
        }
        matches!(self.peek_at(n), Struct | Union | Enum | Trait | Impl | Import | Macro)
            && self.opens_more_than_it_closes()
    }

    /// `fn drop` in a struct's body: a method like any other, which nothing calls when the
    /// value dies. It looks like the destructor, which is `impl Drop for T`, so a program
    /// meaning one gets neither, silently (spec §6.1, T-0435). A warning: the method is
    /// valid, only unlikely to be meant.
    fn method_named_drop(&mut self, name: &dz_ast::Ident, struct_name: &str) {
        if !self.should_report() {
            return;
        }
        self.diags.push(
            dz_diag::Diagnostic::warning(
                codes::METHOD_NAMED_DROP,
                format!("`drop` here is a method of `{struct_name}`, not its drop"),
            )
            .at(self.file, name.span, "never runs when the value dies")
            .with_help(format!(
                "a value's drop is written `impl Drop for {struct_name} {{ fn drop(&mut self) {{ … }} }}`, \
                 outside the struct; if this is meant as a method, give it another name (spec §6.1)"
            )),
        );
    }

    fn parse_member(&mut self, struct_name: &str, own_methods: bool) -> Member {
        let start = self.start();
        let docs = self.eat_docs();
        // `#if FLAG { … }` among a type's fields and methods (spec §12.10).
        if self.at_cfg_if_after(&docs) {
            let name = struct_name.to_owned();
            let c = self.parse_cfg_if("a field or method", &mut |p| {
                Some(p.parse_member(&name, own_methods))
            });
            return Member {
                span: self.span_from(start),
                docs: Vec::new(),
                attrs: Vec::new(),
                vis: Vis::Private,
                kind: MemberKind::CfgIf(c),
                file: None,
            };
        }
        let attrs = self.parse_attrs();
        self.skip_terminators();
        let vis = self.parse_vis();

        let kind = match self.peek() {
            // `kills: i32`: a field, whose name is refused as any keyword's is.
            k if k.is_keyword() && self.peek_at(1) == TokenKind::Colon => {
                MemberKind::Field(self.parse_field())
            }
            TokenKind::Const => MemberKind::Const(self.parse_const()),
            TokenKind::Fn => {
                let f = self.parse_fn();
                if f.name.name == "drop" && own_methods {
                    self.method_named_drop(&f.name, struct_name);
                }
                MemberKind::Fn(f)
            }
            TokenKind::Mut if self.peek_at(1) == TokenKind::Fn => MemberKind::Fn(self.parse_fn()),
            TokenKind::Unsafe if self.at_unsafe_fn() => MemberKind::Fn(self.parse_fn()),
            // `virtual fn draw(&self)` / `override fn draw(&self)` (spec §7.3, 18.32).
            TokenKind::Virtual | TokenKind::Override if self.at_dispatched_fn() => {
                MemberKind::Fn(self.parse_fn())
            }
            // `type Item`, `type Item : Format`, `type Item = &T` (spec §8.5), and `view
            // type Item`, which an implementation may choose a view for (spec §6.7)
            TokenKind::Ident
                if self.cur_text() == "type"
                    || (self.cur_text() == "view"
                        && self.peek_at(1) == TokenKind::Ident
                        && self.text_after(1) == "type") =>
            {
                let is_view = self.cur_text() == "view";
                if is_view {
                    self.bump();
                }
                self.bump();
                let name = self.parse_ident_or_error();
                let mut bounds = Vec::new();
                if self.eat(TokenKind::Colon) {
                    while let Some(p) = self.parse_path_no_generics() {
                        bounds.push(p);
                        if !self.eat(TokenKind::Plus) {
                            break;
                        }
                    }
                }
                let ty = if self.eat(TokenKind::Eq) { Some(self.parse_type()) } else { None };
                MemberKind::TypeAlias { is_view, name, bounds, ty }
            }
            // `own m_data: ^T`
            TokenKind::Own => MemberKind::Field(self.parse_field()),
            TokenKind::Tie => MemberKind::Tie(self.parse_tie_decl()),
            TokenKind::Ident => match self.peek_at(1) {
                // `Buffer(cap: u32) { ... }` — a constructor.
                TokenKind::LParen => {
                    let ctor = self.parse_ctor();
                    let got = ctor.name.name.clone();
                    let span = ctor.name.span;
                    // `drop()` and `copy(other: &Self)` were special members until they
                    // became traits (spec §6.1), and `copy` is `Clone`'s `clone` now
                    // (D-0106); say what they are written as.
                    if matches!(got.as_str(), "drop" | "copy" | "clone") && got != struct_name {
                        let (tr, sig) = if got == "drop" {
                            ("Drop", "fn drop(&mut self)")
                        } else {
                            ("Clone", "fn clone(&mut self, other: &Self)")
                        };
                        let owner = if struct_name.is_empty() { "T" } else { struct_name };
                        self.error_help(
                            codes::SPECIAL_MEMBER_IS_A_TRAIT,
                            span,
                            format!("`{got}` is written as an implementation of `{tr}`"),
                            format!("`{got}` is not a member any more"),
                            format!(
                                "write `impl {tr} for {owner} {{ {sig} {{ … }} }}` (spec §6.1)"
                            ),
                        );
                    } else if struct_name.is_empty() {
                        self.error_help(
                            codes::EXPECTED_ITEM,
                            span,
                            format!("`{got}` cannot be declared in an `impl`"),
                            "not a method",
                            "an `impl` holds the trait's methods and associated types; \
                             constructors belong to the struct (spec §7.6)",
                        );
                    } else if got != struct_name {
                        self.error_help(
                            codes::EXPECTED_ITEM,
                            span,
                            format!("`{got}` is not a valid member of `{struct_name}`"),
                            "a constructor's name must match its struct",
                            format!(
                                "rename it to `{struct_name}`, or write `fn {got}(...)` to \
                                     make it a method"
                            ),
                        );
                    }
                    MemberKind::Ctor(ctor)
                }
                TokenKind::Colon => MemberKind::Field(self.parse_field()),
                _ => {
                    let span = self.peek_token().span;
                    let found = self.describe_current();
                    self.error_help(
                        codes::EXPECTED_ITEM,
                        span,
                        format!("expected a member, found {found}"),
                        "not a field, method or constructor",
                        "a field is `name: Type`; a method is `fn name(&self, ...)`",
                    );
                    self.recover_to_statement_end();
                    MemberKind::Error
                }
            },
            // `on: fn(a: &mut A, b: &mut B) kills a, b`
            TokenKind::Comma if self.clause_went_on(self.pos + 1) => MemberKind::Error,
            // A `,` after a method, or a second one. It hid the end of its line, so what follows is
            // the next member and is read as one.
            TokenKind::Comma => {
                let span = self.peek_token().span;
                if self.report_help(
                    codes::EXPECTED_ITEM,
                    span,
                    "nothing before this `,` takes one",
                    "not needed",
                    "a field and a constant may end with one `,`, `x: i32, y: i32`; a method and a \
                     tie have none (spec §7.3)",
                ) {
                    self.fix_last("remove the `,`", span, "");
                }
                self.bump();
                MemberKind::Error
            }
            _ => {
                let span = self.peek_token().span;
                let found = self.describe_current();
                self.error_labeled(
                    codes::EXPECTED_ITEM,
                    span,
                    format!("expected a member, found {found}"),
                    "expected a field, method or constructor",
                );
                self.recover_to_statement_end();
                MemberKind::Error
            }
        };

        let member = Member { span: self.span_from(start), docs, attrs, vis, kind, file: None };
        // A member with no body may end with a `,`, as an enum's variant may (spec §7.3), on one line
        // or on several. One after a function type's clause may be that clause going on.
        let ends = matches!(
            member.kind,
            MemberKind::Field(_) | MemberKind::Const(_) | MemberKind::TypeAlias { .. }
        );
        let names_next = self.peek_at(1) == TokenKind::Ident && self.peek_at(2) != TokenKind::Colon;
        if ends
            && self.at(TokenKind::Comma)
            && !(names_next && self.clause_comma.is_some_and(|(at, _)| at == self.pos))
        {
            self.bump();
        }
        member
    }

    fn parse_ctor(&mut self) -> FnDecl {
        let start = self.start();
        let name = self.parse_ident_or_error();
        let (self_param, params) = self.parse_params();
        // `Button(w: i32) : UiElement(w) { … }` — the base initialiser (spec §7.3, 18.32).
        // It sits where a return type would, and a constructor has none, so nothing else
        // can be meant by a `:` here.
        let base_init = if self.eat(TokenKind::Colon) {
            let bstart = self.start();
            let path = self
                .parse_path_no_generics()
                .unwrap_or(Path { span: self.peek_token().span, segments: Vec::new() });
            let args = if self.at(TokenKind::LParen) {
                self.parse_call_args()
            } else {
                let span = self.peek_token().span;
                self.error_help(
                    codes::EXPECTED_TOKEN,
                    span,
                    "expected the base's arguments",
                    "a base initialiser is a call",
                    "write the base's constructor call here, `: Base()` even when it \
                     takes nothing (spec §7.3)",
                );
                Vec::new()
            };
            Some(BaseInit { span: self.span_from(bstart), path, args })
        } else {
            None
        };
        // `kills all@items`: what the constructor ends of what its parameters reach, as a
        // function's clause says, after where a function's return type would be (spec
        // §6.7, T-0122). What it builds is not yet anyone's, so `self` is never named.
        let (kills, kills_span) = if self.at(TokenKind::Kills) {
            let clause_start = self.start();
            self.bump();
            let kills = self.parse_kills(false);
            (kills, Some(self.span_from(clause_start)))
        } else {
            (Vec::new(), None)
        };
        let body = self.at_body().then(|| self.parse_block());
        FnDecl {
            span: self.span_from(start),
            is_unsafe: false,
            is_extern: false,
            // A constructor is never virtual: C++ has no such thing, and `: Base(…)` is
            // how a derived one reaches its base (spec §7.3).
            dispatch: Dispatch::Static,
            name,
            generics: Generics { span: Span::DUMMY, params: Vec::new() },
            self_param,
            params,
            ret: None,
            ret_ties: Vec::new(),
            ret_in_span: None,
            fallible: false,
            kills,
            kills_span,
            sends: Vec::new(),
            sends_span: None,
            lends: Vec::new(),
            lends_span: None,
            body,
            base_init,
            part_left_out: false,
        }
    }

    fn parse_field(&mut self) -> Field {
        let start = self.start();
        let is_own = self.peek_at(1) != TokenKind::Colon && self.eat(TokenKind::Own);
        let name = self.parse_ident_or_error();
        self.expect_in(TokenKind::Colon, "after a field name");
        let ty = self.parse_type();
        // `in @items` was how a field declared a tie until r84; the struct declares it now.
        // Read past it, so the default and the tag after it still parse.
        if self.at(TokenKind::In) {
            let tie_start = self.start();
            self.bump();
            self.eat(TokenKind::At);
            let tie = if self.at(TokenKind::Ident) {
                self.parse_ident_or_error().name
            } else {
                "name".to_owned()
            };
            let span = self.span_from(tie_start);
            self.error_help(
                codes::TIE_ON_FIELD,
                span,
                "a field does not declare a tie",
                "the struct declares it",
                format!(
                    "write `tie @{tie} = {}` among the struct's members, which says what \
                     memory `@{tie}` stands for (spec §6.7)",
                    name.name
                ),
            );
        }
        let default = if self.eat(TokenKind::Eq) { Some(self.parse_expr()) } else { None };
        // The tag: a raw string on the same line, after everything else (spec §13.1).
        let tag = self.at(TokenKind::RawStr).then(|| self.bump().span);
        Field { span: self.span_from(start), name, is_own, ty, default, tag }
    }

    /// `tie @items = m_data`, `tie [*] = m_data[*]`: a tie the struct exports and the
    /// memory of its own it stands for (spec §6.7).
    fn parse_tie_decl(&mut self) -> TieDecl {
        let start = self.start();
        self.bump(); // `tie`
        let name = if self.at(TokenKind::LBracket) {
            let open = self.start();
            self.bump();
            if !self.eat(TokenKind::Star) {
                self.expected_tie_path("expected `@name` or `[*]`: the tie being declared");
                if !self.at(TokenKind::RBracket) && self.peek_at(1) == TokenKind::RBracket {
                    self.bump();
                }
            }
            self.expect_in(TokenKind::RBracket, "to close `[*]`");
            TieName::Elements(self.span_from(open))
        } else {
            let at = self.eat(TokenKind::At);
            // `@[T]`: a tie per type (spec §22.8).
            if at && self.at(TokenKind::LBracket) {
                self.bump();
                let key = self.parse_ident_or_error();
                self.expect_in(TokenKind::RBracket, "to close `@[T]`");
                let paths = if self.expect_in(TokenKind::Eq, "before the memory the tie stands for")
                {
                    self.parse_kills(false)
                } else {
                    Vec::new()
                };
                return TieDecl { span: self.span_from(start), name: TieName::Keyed(key), paths };
            }
            if !at || !self.at(TokenKind::Ident) {
                self.expected_tie_path("expected `@name` or `[*]`: the tie being declared");
            }
            if self.at(TokenKind::Ident) {
                TieName::Named(self.parse_ident_or_error())
            } else {
                TieName::Named(Ident::new(self.peek_token().span, "_"))
            }
        };
        let paths = if self.expect_in(TokenKind::Eq, "before the memory the tie stands for") {
            self.parse_kills(false)
        } else {
            Vec::new()
        };
        TieDecl { span: self.span_from(start), name, paths }
    }

    // --- unions -----------------------------------------------------------

    fn parse_union(&mut self) -> UnionDecl {
        let start = self.start();
        self.bump(); // `union`
        let name = self.parse_ident_or_error();
        let generics = self.parse_generics();
        let mut variants = Vec::new();
        let mut methods = Vec::new();

        if self.open_brace("to begin the union body") {
            loop {
                self.skip_terminators();
                if self.at(TokenKind::RBrace) || self.at_end() || self.at_next_declaration() {
                    break;
                }
                if self.stalled() {
                    continue;
                }
                let v_start = self.start();
                let docs = self.eat_docs();
                self.skip_terminators();
                // A method among the variants (spec §7.5, 18.78).
                if matches!(
                    self.peek(),
                    TokenKind::Pub
                        | TokenKind::Protected
                        | TokenKind::Fn
                        | TokenKind::Unsafe
                        | TokenKind::Mut
                        | TokenKind::Hash
                        | TokenKind::Virtual
                        | TokenKind::Override
                        | TokenKind::Const
                ) {
                    let mut m = self.parse_member(&name.name, true);
                    if m.docs.is_empty() {
                        m.docs = docs;
                    }
                    match m.kind {
                        MemberKind::Fn(_) => methods.push(m),
                        MemberKind::Error => {}
                        _ => self.error_help(
                            codes::BAD_UNION_MEMBER,
                            m.span,
                            "a union declares variants and methods, nothing else",
                            "not a variant or a method",
                            "a union's data is its variants; a constructor, a constant or a \
                             field belongs on a variant's struct (spec §7.5)",
                        ),
                    }
                    continue;
                }
                let v_name = self.parse_ident_or_error();
                let mut fields = Vec::new();
                let mut has_payload = self.at(TokenKind::LBrace);
                if has_payload {
                    fields = self.parse_payload();
                } else if self.at(TokenKind::LParen) {
                    // `Circle(f32)`, as Rust and Swift write it. Read as one with a payload, so
                    // that it is not said to name a struct as well.
                    has_payload = true;
                    self.payload_in_parens(
                        "a variant holds its fields in braces, each with a name",
                        format!(
                            "write `{} {{ value: … }}`, naming each field (spec §7.5)",
                            v_name.name
                        ),
                    );
                }
                variants.push(Variant {
                    span: self.span_from(v_start),
                    docs,
                    name: v_name,
                    fields,
                    has_payload,
                });
                // Variants may be separated by commas or newlines.
                self.eat(TokenKind::Comma);
            }
            self.expect_in(TokenKind::RBrace, "to close the union body");
        }

        UnionDecl { span: self.span_from(start), name, generics, variants, methods }
    }

    // --- enums ------------------------------------------------------------

    /// A variant's fields, `{ w: f32, h: f32 }`, at its `{`.
    fn parse_payload(&mut self) -> Vec<Field> {
        let mut fields = Vec::new();
        self.bump(); // `{`
        loop {
            self.skip_terminators();
            if self.at(TokenKind::RBrace) || self.at_end() {
                break;
            }
            if self.stalled() {
                continue;
            }
            fields.push(self.parse_field());
            self.skip_terminators();
            if !self.eat(TokenKind::Comma) {
                self.skip_terminators();
                if !self.at(TokenKind::RBrace) {
                    continue;
                }
                break;
            }
        }
        self.expect_in(TokenKind::RBrace, "to close the variant payload");
        fields
    }

    /// Says once that `(…)` after a variant's name is no payload, and reads past it, or each
    /// of its tokens was "expected a name" (T-1550). Stops at the line's end where the `)` is
    /// missing.
    fn payload_in_parens(&mut self, message: &str, help: String) {
        let span = self.peek_token().span;
        self.error_help(codes::EXPECTED_TOKEN, span, message, "not how a variant is written", help);
        let mut open = 0usize;
        loop {
            match self.peek() {
                TokenKind::LParen => open += 1,
                TokenKind::RParen => open -= 1,
                TokenKind::Eof | TokenKind::Terminator | TokenKind::LBrace | TokenKind::RBrace => {
                    return
                }
                _ => {}
            }
            self.bump();
            if open == 0 {
                return;
            }
        }
    }

    fn parse_enum(&mut self) -> EnumDecl {
        let start = self.start();
        self.bump(); // `enum`
        let name = self.parse_ident_or_error();
        let backing = if self.eat(TokenKind::Colon) { Some(self.parse_type()) } else { None };
        let mut variants = Vec::new();

        if self.open_brace("to begin the enum body") {
            loop {
                self.skip_terminators();
                if self.at(TokenKind::RBrace) || self.at_end() || self.at_next_declaration() {
                    break;
                }
                if self.stalled() {
                    continue;
                }
                let v_start = self.start();
                let docs = self.eat_docs();
                self.skip_terminators();
                // A method, as a union's body holds. Said once and read past, or each of its
                // tokens was "expected a name" (T-1372).
                if self.at(TokenKind::Fn)
                    || (self.at(TokenKind::Pub) && self.peek_at(1) == TokenKind::Fn)
                {
                    let span = self.peek_token().span;
                    let of = &name.name;
                    self.error_help(
                        codes::EXPECTED_ITEM,
                        span,
                        "an enum's body holds its variants only, and this is a method",
                        "not a variant",
                        format!(
                            "write it in a block of its own, `impl {of} {{ … }}`, in a file of the \
                             same module (spec §7.3, §7.4)"
                        ),
                    );
                    self.parse_member(&name.name, false);
                    continue;
                }
                if self.at(TokenKind::Const)
                    || (self.at(TokenKind::Pub) && self.peek_at(1) == TokenKind::Const)
                {
                    let span = self.peek_token().span;
                    self.error_help(
                        codes::EXPECTED_ITEM,
                        span,
                        "an enum's body holds its variants only, and this is a constant",
                        "not a variant",
                        "declare the `const` beside the enum (spec §7.4)",
                    );
                    self.parse_member(&name.name, false);
                    continue;
                }
                let v_name = self.parse_ident_or_error();
                let holds_nothing = "an enum's variant holds no data";
                let union = format!(
                    "a `union` is the type whose variants do: `union {} {{ {} {{ value: … }} }}` \
                     (spec §7.5)",
                    name.name, v_name.name
                );
                if self.at(TokenKind::LParen) {
                    self.payload_in_parens(holds_nothing, union);
                } else if self.at(TokenKind::LBrace) {
                    let span = self.peek_token().span;
                    self.error_help(codes::EXPECTED_TOKEN, span, holds_nothing, "data", union);
                    self.parse_payload();
                }
                let value = if self.eat(TokenKind::Eq) { Some(self.parse_expr()) } else { None };
                variants.push(EnumVariant {
                    span: self.span_from(v_start),
                    docs,
                    name: v_name,
                    value,
                });
                self.eat(TokenKind::Comma);
            }
            self.expect_in(TokenKind::RBrace, "to close the enum body");
        }

        EnumDecl { span: self.span_from(start), name, backing, variants, methods: Vec::new() }
    }

    // --- traits -----------------------------------------------------------

    fn parse_trait(&mut self) -> TraitDecl {
        let start = self.start();
        self.bump(); // `trait`
        let name = self.parse_ident_or_error();
        let generics = self.parse_generics();
        let supertraits = self.parse_trait_list();
        let items = self.parse_members(&name.name, false);
        TraitDecl { span: self.span_from(start), name, generics, supertraits, items }
    }

    /// `events<T> { frame(state: &mut T) -> Flow   input(state: &mut T, ev: &Event) {} }`: each a
    /// function with no `fn` before it, as nothing here is one until a program writes it.
    fn parse_events(&mut self) -> EventsDecl {
        let start = self.start();
        let word = self.bump();
        let name = Ident::new(word.span, "events");
        let generics = self.parse_generics();
        let mut items = Vec::new();
        if self.open_brace("to begin the events") {
            loop {
                self.skip_terminators();
                if self.at(TokenKind::RBrace) || self.at_end() || self.at_next_declaration() {
                    break;
                }
                if self.stalled() {
                    continue;
                }
                items.push(self.parse_library_event());
                self.eat(TokenKind::Comma);
            }
            self.expect_in(TokenKind::RBrace, "to close the events");
        }
        EventsDecl { span: self.span_from(start), name, generics, items }
    }

    /// `frame(state: &mut T) -> Flow`, or an `#if FLAG { … }` around some (spec §12.10).
    fn parse_library_event(&mut self) -> Member {
        let start = self.start();
        let docs = self.eat_docs();
        if self.at_cfg_if_after(&docs) {
            let c = self.parse_cfg_if("an event", &mut |p| {
                let e = p.parse_library_event();
                p.eat(TokenKind::Comma);
                Some(e)
            });
            return Member {
                span: self.span_from(start),
                docs: Vec::new(),
                attrs: Vec::new(),
                vis: Vis::Private,
                kind: MemberKind::CfgIf(c),
                file: None,
            };
        }
        let attrs = self.parse_attrs();
        self.skip_terminators();
        if self.at(TokenKind::Fn) {
            let t = self.bump();
            if self.report_help(
                codes::EXPECTED_TOKEN,
                t.span,
                "an event is written without `fn`",
                "remove this `fn`",
                "the program that uses the library writes the function: here is only its name and \
                 what it is given, `frame(state: &mut T) -> Flow` (spec §3.1)",
            ) {
                let to = self.peek_token().span.start;
                self.fix_last("remove `fn`", Span { start: t.span.start, end: to }, "");
            }
        }
        let at = self.start();
        let name = self.parse_ident_or_error();
        let f = self.parse_fn_after_name(at, false, false, Dispatch::Static, name);
        Member {
            span: self.span_from(start),
            docs,
            attrs,
            vis: Vis::Private,
            kind: MemberKind::Fn(f),
            file: None,
        }
    }

    // --- constants --------------------------------------------------------

    fn parse_const(&mut self) -> ConstDecl {
        let start = self.start();
        self.bump(); // `const`
        let name = self.parse_ident_or_error();
        let ty = if self.eat(TokenKind::Colon) { Some(self.parse_type()) } else { None };
        self.expect_in(TokenKind::Eq, "in a `const` declaration");
        let value = self.parse_expr();
        ConstDecl { span: self.span_from(start), name, ty, value }
    }

    /// `static NAME: T = value` (spec §7.7). A missing type is reported and parsed on as an
    /// error type, so the rest of the declaration still reaches the tree (invariant 1).
    fn parse_static(&mut self) -> StaticDecl {
        let start = self.start();
        self.bump(); // `static`
        let name = self.parse_ident_or_error();
        let ty = if self.expect_in(TokenKind::Colon, "a `static` needs its type written") {
            self.parse_type()
        } else {
            Type { span: name.span, kind: TypeKind::Error }
        };
        self.expect_in(TokenKind::Eq, "in a `static` declaration");
        let value = self.parse_expr();
        StaticDecl { span: self.span_from(start), name, ty, value }
    }
}

/// Exposed for the statement parser, which allows nested declarations.
pub(crate) fn item_starts_here(k: TokenKind) -> bool {
    starts_item(k)
}
