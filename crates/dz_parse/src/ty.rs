//! Types and paths (spec §5, §3.3).

use dz_ast::*;
use dz_diag::codes;
use dz_lex::TokenKind;

use crate::Parser;

#[derive(Clone, Copy, PartialEq, Eq)]
enum GenericsMode {
    /// Imports and trait bounds: `<` is never generic arguments.
    Never,
    /// Type position: `<` is always generic arguments.
    Greedy,
    /// Expression position: `<` may be less-than, so try and roll back.
    Speculative,
    /// The type after `as`: `<` is generic arguments if they close, else less-than.
    Cast,
}

impl<'a> Parser<'a> {
    pub(crate) fn parse_type(&mut self) -> Type {
        let start = self.start();
        self.deeper(Self::parse_type_here)
            .unwrap_or_else(|| Type { span: self.span_from(start), kind: TypeKind::Error })
    }

    fn parse_type_here(&mut self) -> Type {
        let start = self.start();
        let kind = match self.peek() {
            // `const str` (spec §5.3)
            TokenKind::Const => {
                self.bump();
                TypeKind::Const(Box::new(self.parse_type()))
            }
            // `^T` / `^mut T` (spec §5.2)
            TokenKind::Caret => {
                self.bump();
                let mutable = self.eat(TokenKind::Mut);
                TypeKind::Ptr { mutable, inner: Box::new(self.parse_type()) }
            }
            // `^^T` — the lexer reads `^^` as xor, so unpick it here, as `&&` is below.
            TokenKind::CaretCaret => {
                let t = self.bump();
                let inner_start = t.span.start + 1;
                let mutable = self.eat(TokenKind::Mut);
                let inner = self.parse_type();
                let inner_span = dz_span::Span { start: inner_start, end: inner.span.end };
                TypeKind::Ptr {
                    mutable: false,
                    inner: Box::new(Type {
                        span: inner_span,
                        kind: TypeKind::Ptr { mutable, inner: Box::new(inner) },
                    }),
                }
            }
            // `own ^T` / `own ^mut T`
            TokenKind::Own => {
                self.bump();
                if !self.expect_in(TokenKind::Caret, "after `own`") {
                    TypeKind::Error
                } else {
                    let mutable = self.eat(TokenKind::Mut);
                    TypeKind::OwnPtr { mutable, inner: Box::new(self.parse_type()) }
                }
            }
            // `&T` / `&mut T`
            TokenKind::Amp => {
                self.bump();
                let mutable = self.eat(TokenKind::Mut);
                TypeKind::Ref { mutable, inner: Box::new(self.parse_type()) }
            }
            // `&&T` — the lexer merges the ampersands, so unpick it here.
            TokenKind::AmpAmp => {
                let t = self.bump();
                let inner_start = t.span.start + 1;
                let mutable = self.eat(TokenKind::Mut);
                let inner = self.parse_type();
                let inner_span = dz_span::Span { start: inner_start, end: inner.span.end };
                TypeKind::Ref {
                    mutable: false,
                    inner: Box::new(Type {
                        span: inner_span,
                        kind: TypeKind::Ref { mutable, inner: Box::new(inner) },
                    }),
                }
            }
            // `[N]T`, `[]T` and `[]mut T`
            TokenKind::LBracket => {
                self.bump();
                let size = if self.at(TokenKind::RBracket) {
                    None
                } else {
                    // The size is an expression of its own: a path in it is not the cast's.
                    let cast_type = std::mem::take(&mut self.cast_type);
                    let size = self.parse_expr();
                    self.cast_type = cast_type;
                    Some(Box::new(size))
                };
                self.expect_in(TokenKind::RBracket, "in an array or slice type");
                // `mut` belongs to a slice only: a fixed array is a value, so its
                // mutability comes from the binding that holds it (spec §5.3, §18.22).
                let mut_span = self.peek_token().span;
                let mutable = self.eat(TokenKind::Mut);
                match size {
                    Some(size) => {
                        if mutable {
                            self.error_help(
                                codes::EXPECTED_TYPE,
                                mut_span,
                                "`mut` is not allowed on a fixed-size array",
                                "only a slice carries its writability in its type",
                                "a `[N]T` is a value: write `let mut a: [N]T` to make it \
                                 writable, or `[]mut T` for a writable view (spec §5.3)",
                            );
                        }
                        TypeKind::Array { size, elem: Box::new(self.parse_type()) }
                    }
                    None => TypeKind::Slice { mutable, elem: Box::new(self.parse_type()) },
                }
            }
            TokenKind::LParen => {
                self.bump();
                let mut elems = Vec::new();
                let mut comma = false;
                loop {
                    self.skip_terminators();
                    if self.at(TokenKind::RParen) || self.at_end() {
                        break;
                    }
                    if self.stalled() {
                        continue;
                    }
                    elems.push(self.parse_type());
                    comma = self.eat(TokenKind::Comma);
                    if !comma {
                        break;
                    }
                }
                self.expect_in(TokenKind::RParen, "to close a tuple type");
                // `(T)` is `T`, as `(x)` is `x`; a tuple of one has a comma, and a pack's types,
                // `(..A)`, are a tuple however many they are (spec §5.4, T-1004).
                match elems.pop() {
                    Some(one)
                        if elems.is_empty()
                            && !comma
                            && !matches!(one.kind, TypeKind::Expand(..)) =>
                    {
                        if self.at(TokenKind::Question) || matches!(one.kind, TypeKind::Fn { .. }) {
                            TypeKind::Group(Box::new(one))
                        } else {
                            one.kind
                        }
                    }
                    last => {
                        elems.extend(last);
                        TypeKind::Tuple(elems)
                    }
                }
            }
            // `#[main_thread] fn(w: &World)`: a function type that may hold a function that
            // runs on the main thread only (spec §22.5). No other attribute applies to a type.
            TokenKind::Hash if self.peek_at(1) == TokenKind::LBracket => {
                let attrs = self.parse_attrs();
                let mut main_thread = false;
                for a in &attrs {
                    if a.name.name == "main_thread" && a.args.is_empty() && !main_thread {
                        main_thread = true;
                        continue;
                    }
                    self.error_help(
                        codes::MISPLACED_ATTRIBUTE,
                        a.span,
                        format!("`#[{}]` does not apply to a function type", a.name.name),
                        "not an attribute of a type",
                        "a function type takes `#[main_thread]` and nothing else, once and \
                         without arguments (spec §12.8, §22.5)",
                    );
                }
                let is_unsafe = self.at(TokenKind::Unsafe) && self.peek_at(1) == TokenKind::Fn;
                let view = self.at_view_fn();
                if is_unsafe || view {
                    self.bump(); // `unsafe`, `view`
                }
                if self.at(TokenKind::Fn) {
                    self.bump();
                    self.fn_type(main_thread, is_unsafe, view)
                } else {
                    let span = self.peek_token().span;
                    let found = self.describe_current();
                    self.error_help(
                        codes::EXPECTED_TYPE,
                        span,
                        format!("expected `fn` after `#[main_thread]`, found {found}"),
                        "expected a function type here",
                        "`#[main_thread]` is written on a function type, \
                         `#[main_thread] fn(w: &World)` (spec §22.5)",
                    );
                    TypeKind::Error
                }
            }
            // `fn(i32, f32) -> bool`, or `fn(world: &mut World) kills world` (spec §6.7)
            TokenKind::Fn => {
                self.bump();
                self.fn_type(false, false, false)
            }
            // `unsafe fn(i32) -> i32`: a function type whose call is vouched for, as C's
            // function pointers have (spec §5.4, D-0235).
            TokenKind::Unsafe if self.peek_at(1) == TokenKind::Fn => {
                self.bump(); // `unsafe`
                self.bump(); // `fn`
                self.fn_type(false, true, false)
            }
            TokenKind::Unsafe if self.peek_at(1) == TokenKind::Ident => {
                self.bump(); // `unsafe`
                let span = self.peek_token().span;
                let found = self.describe_current();
                self.error_help(
                    codes::EXPECTED_TYPE,
                    span,
                    format!("expected `fn` after `unsafe`, found {found}"),
                    "expected a function type here",
                    "`unsafe` is written on a plain function type, `unsafe fn(i32) -> i32`; a \
                     `view fn` may be a closure, whose body is checked where it stands, so a call \
                     of one is safe (spec §5.4)",
                );
                self.parse_type().kind
            }
            // `view fn(a: &T, b: &T) -> bool`: a closure's type, which a function converts to
            // (spec §7.8). `view` is a word only here and before `struct`, `type` and a type
            // parameter, so it stays a name everywhere else.
            TokenKind::Ident if self.at_view_fn() => {
                self.bump(); // `view`
                self.bump(); // `fn`
                self.fn_type(false, false, true)
            }
            TokenKind::SelfType => {
                self.bump();
                // `Self::Money`: Rust's, and what a bounded parameter's is, `T::Money` (T-1242).
                if self.at(TokenKind::ColonColon) && self.peek_at(1) == TokenKind::Ident {
                    let name = self.text_after(1);
                    let reported = self.report_help(
                        codes::EXPECTED_TYPE,
                        self.peek_token().span,
                        "an associated type of this one is written by its name alone",
                        "`Self::` is not written here",
                        format!("write `{name}` (spec §8.5)"),
                    );
                    self.bump(); // `::`
                    self.bump();
                    if reported {
                        self.fix_last("write its name alone", self.span_from(start), name);
                    }
                    return self.finish_type(start, TypeKind::Error);
                }
                TypeKind::SelfType
            }
            // `..T`, a pack's types in a list (spec §8.7).
            TokenKind::DotDot => {
                self.bump();
                let inner = Box::new(self.parse_type());
                // `..usize per A`: once for each type of `A` (spec §8.7, T-0520).
                let per = if self.at(TokenKind::Ident) && self.cur_text() == "per" {
                    self.bump();
                    Some(Box::new(self.parse_type()))
                } else {
                    None
                };
                TypeKind::Expand(inner, per)
            }
            TokenKind::Ident => match self.parse_type_path() {
                Some(p) => TypeKind::Path(p),
                None => TypeKind::Error,
            },
            _ => {
                let span = self.peek_token().span;
                let found = self.describe_current();
                self.error_help(
                    codes::EXPECTED_TYPE,
                    span,
                    format!("expected a type, found {found}"),
                    "expected a type here",
                    "types are names, `^T`, `&T`, `&mut T`, `own ^T`, `T?`, `[N]T`, `[]T`, \
                     `[]mut T`, \
                     tuples, or `fn(...) -> T`",
                );
                TypeKind::Error
            }
        };
        self.finish_type(start, kind)
    }

    /// Whether the next tokens are `view fn`, a closure's type (spec §7.8).
    fn at_view_fn(&self) -> bool {
        self.at(TokenKind::Ident) && self.cur_text() == "view" && self.peek_at(1) == TokenKind::Fn
    }

    /// A function type after its `fn`: `(params) -> T in … kills … sends … lends …`.
    fn fn_type(&mut self, main_thread: bool, is_unsafe: bool, view: bool) -> TypeKind {
        {
            {
                let mut params = Vec::new();
                let mut param_names = Vec::new();
                if self.expect_in(TokenKind::LParen, "in a function type") {
                    loop {
                        self.skip_terminators();
                        if self.at(TokenKind::RParen) || self.at_end() {
                            break;
                        }
                        if self.stalled() {
                            continue;
                        }
                        // A name is a name followed by `:`; `Vec2` alone, or `geo::Vec2`,
                        // is a type.
                        let name =
                            if self.at(TokenKind::Ident) && self.peek_at(1) == TokenKind::Colon {
                                let n = self.parse_ident_or_error();
                                self.bump(); // `:`
                                Some(n)
                            } else {
                                None
                            };
                        param_names.push(name);
                        params.push(self.parse_type());
                        if !self.eat(TokenKind::Comma) {
                            break;
                        }
                    }
                    self.expect_in(TokenKind::RParen, "to close a function type");
                }
                let fallible = self.at(TokenKind::BangArrow);
                let ret = if self.eat(TokenKind::Arrow) || self.eat(TokenKind::BangArrow) {
                    Some(Box::new(self.parse_type()))
                } else {
                    None
                };
                // `-> &T in (a, b)`, as a declaration writes it. Taken here, so an `in` after
                // a function type's result is the type's, never an enclosing parameter's.
                let ret_ties = if ret.is_some() && self.eat(TokenKind::In) {
                    self.parse_in_list()
                } else {
                    Vec::new()
                };
                // `kills …`, `sends … to …` and `lends …`, each at most once and in any
                // order, as a declaration takes them (D-0097, T-0202, spec §22.12).
                let (mut kills, mut sends, mut lends) = (None, None, None);
                let mut last = None;
                loop {
                    if kills.is_none() && self.eat(TokenKind::Kills) {
                        last = (!self.at(TokenKind::LParen)).then_some("kills");
                        kills = Some(self.parse_kills(true));
                    } else if sends.is_none() && self.eat(TokenKind::Sends) {
                        last = None;
                        sends = Some(self.parse_sends(true));
                    } else if lends.is_none() && self.eat(TokenKind::Lends) {
                        last = (!self.at(TokenKind::LParen)).then_some("lends");
                        lends = Some(self.parse_kills(true));
                    } else {
                        break;
                    }
                }
                if let Some(word) = last.filter(|_| self.at(TokenKind::Comma)) {
                    self.clause_comma = Some((self.pos, word));
                }
                TypeKind::Fn {
                    params,
                    param_names,
                    ret,
                    fallible,
                    ret_ties,
                    kills: kills.unwrap_or_default(),
                    sends: sends.unwrap_or_default(),
                    lends: lends.unwrap_or_default(),
                    main_thread,
                    is_unsafe,
                    view,
                }
            }
        }
    }

    fn finish_type(&mut self, start: u32, kind: TypeKind) -> Type {
        // `?` is postfix and binds to the type name, so it wraps whatever was just parsed
        // (spec §5.6). `^T?` is therefore a pointer to an optional, and access sigils —
        // parsed above, as prefixes — always sit outside it.
        let mut ty = Type { span: self.span_from(start), kind };
        while self.at(TokenKind::Question) {
            self.bump();
            ty = Type { span: self.span_from(start), kind: TypeKind::Optional(Box::new(ty)) };
        }
        ty
    }

    // --- paths ------------------------------------------------------------

    /// How `<` after a path segment should be treated.
    ///
    /// In a type there is no ambiguity, so generic arguments are taken greedily. In an
    /// expression `<` may be less-than, so the parse is speculative (see
    /// [`Parser::try_parse_generic_args`]).
    pub(crate) fn parse_path(&mut self) -> Option<Path> {
        self.parse_path_inner(GenericsMode::Speculative)
    }

    /// A path in type position: `Buffer<f32>`, `HashMap<K, V>::Entry`.
    pub(crate) fn parse_type_path(&mut self) -> Option<Path> {
        self.parse_path_inner(GenericsMode::Greedy)
    }

    /// A path used where generics are never valid (imports, trait bounds).
    pub(crate) fn parse_path_no_generics(&mut self) -> Option<Path> {
        self.parse_path_inner(GenericsMode::Never)
    }

    fn parse_path_inner(&mut self, mode: GenericsMode) -> Option<Path> {
        // The first path in a cast's type is the one a `<` can follow; the types in its
        // generic arguments are greedy again.
        let mode = if mode == GenericsMode::Greedy && std::mem::take(&mut self.cast_type) {
            GenericsMode::Cast
        } else {
            mode
        };
        let start = self.start();
        let mut segments = Vec::new();
        loop {
            let seg_start = self.start();
            let name = self.parse_ident()?;
            let generics = if self.at(TokenKind::Lt) {
                match mode {
                    GenericsMode::Never => Vec::new(),
                    GenericsMode::Greedy => self.parse_generic_args(),
                    GenericsMode::Speculative => self.try_parse_generic_args().unwrap_or_default(),
                    GenericsMode::Cast => self.try_parse_cast_generic_args().unwrap_or_default(),
                }
            } else {
                Vec::new()
            };
            segments.push(PathSegment { span: self.span_from(seg_start), name, generics });
            // `math::{ pow, sqrt }` — the `::` belongs to the import, not to the path.
            if self.at(TokenKind::ColonColon) && self.peek_at(1) == TokenKind::LBrace {
                break;
            }
            if !self.eat(TokenKind::ColonColon) {
                break;
            }
        }
        Some(Path { span: self.span_from(start), segments })
    }

    /// `<T, U>` where generic arguments are the only possible reading.
    fn parse_generic_args(&mut self) -> Vec<Type> {
        self.bump(); // `<`
        let mut args = Vec::new();
        loop {
            self.skip_terminators();
            if self.at(TokenKind::Gt) || self.at_end() {
                break;
            }
            if self.stalled() {
                continue;
            }
            args.push(self.parse_type());
            if !self.eat(TokenKind::Comma) {
                break;
            }
        }
        self.expect_gt("to close the generic arguments");
        args
    }

    /// Speculatively parse `<T, U>` in expression position.
    ///
    /// There is no turbofish (spec §3.3), so `<` is ambiguous with less-than. Comparison
    /// being non-associative removes most of the ambiguity; what remains is resolved by
    /// requiring the closing `>` to be followed by something that can only continue a
    /// path or a call. If that fails, the cursor is restored and `<` is a comparison.
    pub(crate) fn try_parse_generic_args(&mut self) -> Option<Vec<Type>> {
        let saved = self.checkpoint();

        let args = self.speculative_args();
        if args.is_some() && self.eat_gt() {
            // Only these can follow generic arguments in expression position: a path or a
            // call going on, or — for a generic function taken as a value, `sort(xs,
            // less<i32>)` — the end of the expression. None of them can follow `a < b > c`'s
            // `>`, which would be a chained comparison anyway (spec §3.3).
            let follows = matches!(
                self.peek(),
                TokenKind::ColonColon
                    | TokenKind::LParen
                    | TokenKind::LBrace
                    | TokenKind::RParen
                    | TokenKind::RBracket
                    | TokenKind::RBrace
                    | TokenKind::Comma
                    | TokenKind::Terminator
                    | TokenKind::Eof
            );
            if follows {
                return args;
            }
        }

        self.restore(saved);
        None
    }

    /// Speculatively parse `<T, U>` after the type name in `x as T` (spec §11.1).
    ///
    /// Nothing postfix follows a cast, so `k as i64 < max {` can only compare: if the
    /// arguments do not close with `>`, the cursor is restored and `<` is less-than. Where
    /// they do close, two readings remain, and less-than wins in both:
    /// - `f(x as T < a, b > c)`: a comparison on each side of the comma. As generic
    ///   arguments, `T<a, b>` would be followed by an operand, which no cast can be.
    /// - `x as T < a >> 2`: the `>>` was written as a shift, so it is not split to close
    ///   `T<a>`. A `>>` that closes nested arguments, `x as Vec<Vec<i32>>`, still does.
    ///
    /// What is left, `x as T < a > -b`, would be a chained comparison, an error (spec §11.1),
    /// so reading it as `(x as T<a>) - b` loses nothing.
    fn try_parse_cast_generic_args(&mut self) -> Option<Vec<Type>> {
        let saved = self.checkpoint();

        let args = self.speculative_args();
        if args.is_some() {
            let splits_shift = self.pending_gt.is_none() && self.at(TokenKind::Shr);
            if !splits_shift && self.eat_gt() {
                let operand = matches!(
                    self.peek(),
                    TokenKind::Ident
                        | TokenKind::Int
                        | TokenKind::Float
                        | TokenKind::Str
                        | TokenKind::RawStr
                        | TokenKind::Char
                        | TokenKind::True
                        | TokenKind::False
                        | TokenKind::Null
                        | TokenKind::None
                        | TokenKind::SelfValue
                        | TokenKind::LParen
                        | TokenKind::LBracket
                        | TokenKind::Bang
                        | TokenKind::Tilde
                        | TokenKind::Dot
                        | TokenKind::Hash
                        | TokenKind::Move
                );
                // What the next line starts with is no operand of this one's.
                if !operand || self.prev_hid_line_end() {
                    return args;
                }
            }
        }

        self.restore(saved);
        None
    }

    /// `<T, U` up to, not including, the closing `>` or `>>`; `None` if what follows the
    /// `<` does not read as types. Diagnostics and the cursor are the caller's to restore.
    fn speculative_args(&mut self) -> Option<Vec<Type>> {
        self.bump(); // `<`
        let mut args = Vec::new();
        loop {
            if self.at(TokenKind::Gt) || self.at(TokenKind::Shr) {
                return Some(args);
            }
            if self.at_end() || self.at(TokenKind::Terminator) {
                return None;
            }
            let before = self.pos;
            let ty = self.parse_type();
            if matches!(ty.kind, TypeKind::Error) || self.pos == before {
                return None;
            }
            args.push(ty);
            if self.eat(TokenKind::Comma) {
                continue;
            }
            return (self.at(TokenKind::Gt) || self.at(TokenKind::Shr)).then_some(args);
        }
    }
}
