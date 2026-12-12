//! Token kinds, per spec §2.6 (operators) and §2.7 (keywords).

use dz_span::Span;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Token {
    pub kind: TokenKind,
    pub span: Span,
}

impl Token {
    #[inline]
    pub fn new(kind: TokenKind, span: Span) -> Token {
        Token { kind, span }
    }

    /// The token's text, as written in the source.
    #[inline]
    pub fn text<'a>(&self, src: &'a str) -> &'a str {
        &src[self.span.range()]
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum TokenKind {
    // --- trivia and structure ---
    /// A newline or `;`. Spec §2.2.
    Terminator,
    /// `/// ...`, kept because it attaches to the following declaration.
    DocComment,
    Eof,

    // --- literals ---
    Ident,
    Int,
    Float,
    Str,
    RawStr,
    Char,

    // --- keywords (spec §2.7) ---
    As,
    Break,
    Case,
    Ignore,
    Const,
    Continue,
    Defer,
    Else,
    Enum,
    Extern,
    False,
    Fn,
    For,
    If,
    Impl,
    Import,
    In,
    Kills,
    Sends,
    /// `lends w`: some call in a `parallel` block may change what `w` reaches (spec §22.12).
    Lends,
    Let,
    Macro,
    Module,
    Move,
    Mut,
    None,
    Null,
    Own,
    Pub,
    Return,
    SelfValue,
    SelfType,
    Struct,
    Switch,
    Tie,
    Trait,
    True,
    Or,
    Union,
    While,
    /// `loop { … }`: a loop left only by `break` or `return` (spec §10.2, D-0102).
    Loop,
    Unreachable,
    Unsafe,
    /// `parallel { … }`: calls that run at the same time (spec §22.3, D-0118).
    Parallel,
    // Struct inheritance (spec §7.3, 18.32).
    Virtual,
    Override,
    Protected,
    /// A module-level variable that lives for the whole program (spec §7.7).
    Static,

    // --- operators and punctuation (spec §2.6) ---
    Plus,
    Minus,
    Star,
    Slash,
    Percent,
    PlusEq,
    MinusEq,
    StarEq,
    SlashEq,
    PercentEq,
    /// `&=`, `|=`, `^^=`, `<<=`, `>>=`: the bitwise operators' compound assignment
    /// (spec §11.1, T-0473).
    AmpEq,
    PipeEq,
    CaretCaretEq,
    ShlEq,
    ShrEq,
    Eq,
    EqEq,
    BangEq,
    Bang,
    Lt,
    Gt,
    LtEq,
    GtEq,
    AmpAmp,
    PipePipe,
    /// `&` — bitwise and, and reference formation.
    Amp,
    /// `|` — bitwise or.
    Pipe,
    /// `^` — pointer type and dereference. Never xor.
    Caret,
    /// `^^` — xor.
    CaretCaret,
    Tilde,
    Shl,
    Shr,
    Dot,
    DotDot,
    DotDotEq,
    Colon,
    ColonColon,
    Comma,
    Arrow,
    /// `!->`, the fallible return marker (spec §9). Only ever in a signature.
    BangArrow,
    Question,
    /// `#` — attribute, macro invocation, or intrinsic (spec §12.8).
    Hash,
    /// `$` — macro variable.
    Dollar,
    /// `@` — overload disambiguation on imported C++ (spec §15.3).
    At,
    LParen,
    RParen,
    LBracket,
    RBracket,
    LBrace,
    RBrace,

    /// Produced for input the lexer could not classify. Always accompanied by a
    /// diagnostic; kept in the stream so the parser still sees a complete token sequence.
    Error,
}

impl TokenKind {
    /// The name used in token dumps and snapshot tests.
    pub fn name(&self) -> &'static str {
        use TokenKind::*;
        match self {
            Terminator => "Terminator",
            DocComment => "DocComment",
            Eof => "Eof",
            Ident => "Ident",
            Int => "Int",
            Float => "Float",
            Str => "Str",
            RawStr => "RawStr",
            Char => "Char",
            As => "as",
            Break => "break",
            Case => "case",
            Ignore => "ignore",
            Const => "const",
            Continue => "continue",
            Defer => "defer",
            Else => "else",
            Enum => "enum",
            Extern => "extern",
            False => "false",
            Fn => "fn",
            For => "for",
            If => "if",
            Impl => "impl",
            Import => "import",
            In => "in",
            Kills => "kills",
            Sends => "sends",
            Lends => "lends",
            Let => "let",
            Macro => "macro",
            Module => "module",
            Move => "move",
            Mut => "mut",
            None => "none",
            Null => "null",
            Own => "own",
            Pub => "pub",
            Return => "return",
            SelfValue => "self",
            SelfType => "Self",
            Struct => "struct",
            Switch => "switch",
            Tie => "tie",
            Trait => "trait",
            True => "true",
            Or => "or",
            Union => "union",
            While => "while",
            Loop => "loop",
            Unreachable => "unreachable",
            Unsafe => "unsafe",
            Parallel => "parallel",
            Virtual => "virtual",
            Override => "override",
            Protected => "protected",
            Static => "static",
            Plus => "+",
            Minus => "-",
            Star => "*",
            Slash => "/",
            Percent => "%",
            PlusEq => "+=",
            MinusEq => "-=",
            StarEq => "*=",
            SlashEq => "/=",
            PercentEq => "%=",
            AmpEq => "&=",
            PipeEq => "|=",
            CaretCaretEq => "^^=",
            ShlEq => "<<=",
            ShrEq => ">>=",
            Eq => "=",
            EqEq => "==",
            BangEq => "!=",
            Bang => "!",
            Lt => "<",
            Gt => ">",
            LtEq => "<=",
            GtEq => ">=",
            AmpAmp => "&&",
            PipePipe => "||",
            Amp => "&",
            Pipe => "|",
            Caret => "^",
            CaretCaret => "^^",
            Tilde => "~",
            Shl => "<<",
            Shr => ">>",
            Dot => ".",
            DotDot => "..",
            DotDotEq => "..=",
            Colon => ":",
            ColonColon => "::",
            Comma => ",",
            Arrow => "->",
            BangArrow => "!->",
            Question => "?",
            Hash => "#",
            Dollar => "$",
            At => "@",
            LParen => "(",
            RParen => ")",
            LBracket => "[",
            RBracket => "]",
            LBrace => "{",
            RBrace => "}",
            Error => "Error",
        }
    }

    pub fn is_keyword(&self) -> bool {
        use TokenKind::*;
        matches!(
            self,
            As | Break
                | Case
                | Ignore
                | Const
                | Continue
                | Defer
                | Else
                | Enum
                | Extern
                | False
                | Fn
                | For
                | If
                | Impl
                | Import
                | In
                | Kills
                | Sends
                | Lends
                | Let
                | Macro
                | Module
                | Move
                | Mut
                | None
                | Null
                | Own
                | Pub
                | Return
                | SelfValue
                | SelfType
                | Struct
                | Switch
                | Tie
                | Trait
                | True
                | Or
                | Union
                | While
                | Loop
                | Unreachable
                | Unsafe
                | Parallel
                | Static
        )
    }

    pub fn is_literal(&self) -> bool {
        use TokenKind::*;
        matches!(self, Int | Float | Str | RawStr | Char | True | False | Null | None)
    }

    /// After these, a newline does not terminate a statement (spec §2.2).
    pub fn suppresses_following_terminator(&self) -> bool {
        use TokenKind::*;
        matches!(
            self,
            Plus | Minus
                | Star
                | Slash
                | Percent
                | PlusEq
                | MinusEq
                | StarEq
                | SlashEq
                | PercentEq
                | AmpEq
                | PipeEq
                | CaretCaretEq
                | ShlEq
                | ShrEq
                | Eq
                | EqEq
                | BangEq
                | Bang
                | Lt
                // `Gt` is deliberately absent: `>` also closes a generic argument list,
                // so a field like `m_verts: Buffer<Vertex>` ends the line.
                | LtEq
                | GtEq
                | AmpAmp
                | PipePipe
                | Amp
                | Pipe
                // `Caret` is deliberately absent: `^` is postfix dereference, so a line
                // ending in `p^` is a complete statement. `^^` (xor) is infix and does
                // suppress.
                | CaretCaret
                | Tilde
                | Shl
                | Shr
                | Dot
                | DotDot
                | DotDotEq
                | Colon
                | ColonColon
                | Comma
                | Arrow
                | BangArrow
                | Question
                | LParen
                | LBracket
                | LBrace
                | Hash
                | Dollar
                | At
        )
    }
}

/// Map an identifier to its keyword kind, if it is one.
pub fn keyword(text: &str) -> Option<TokenKind> {
    use TokenKind::*;
    Some(match text {
        "as" => As,
        "break" => Break,
        "case" => Case,
        "ignore" => Ignore,
        "const" => Const,
        "continue" => Continue,
        "defer" => Defer,
        "else" => Else,
        "enum" => Enum,
        "extern" => Extern,
        "false" => False,
        "fn" => Fn,
        "for" => For,
        "if" => If,
        "impl" => Impl,
        "import" => Import,
        "in" => In,
        "kills" => Kills,
        "sends" => Sends,
        "lends" => Lends,
        "let" => Let,
        "macro" => Macro,
        "module" => Module,
        "move" => Move,
        "mut" => Mut,
        "none" => None,
        "null" => Null,
        "own" => Own,
        "pub" => Pub,
        "return" => Return,
        "self" => SelfValue,
        "Self" => SelfType,
        "struct" => Struct,
        "switch" => Switch,
        "tie" => Tie,
        "trait" => Trait,
        "true" => True,
        "or" => Or,
        "union" => Union,
        "while" => While,
        "loop" => Loop,
        "unreachable" => Unreachable,
        "unsafe" => Unsafe,
        "parallel" => Parallel,
        "virtual" => Virtual,
        "override" => Override,
        "protected" => Protected,
        "static" => Static,
        _ => return Option::None,
    })
}

/// Reserved for future use (spec §2.7). Lexed as identifiers today; the parser will
/// reject them with a clear message rather than a confusing syntax error.
pub const RESERVED: &[&str] = &[
    "async", "await", "where", "yield", "comptime", "collect", "try", "final", "match", "catch",
    "throw",
];
