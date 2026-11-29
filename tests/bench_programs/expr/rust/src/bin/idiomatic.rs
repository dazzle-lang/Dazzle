//! A tokenizer, parser and evaluator for a small expression language: the Rust half of a
//! whole-program benchmark (tests/bench_programs/README.md). `main.cpp` and `src/main.dz`
//! are the same program in C++ and Dazzle, and all must print the same checksum.
//!
//! Written as a Rust reviewer would accept it: `String`, `&str` tokens and map keys, enum
//! nodes owning their children through `Box`, `match`, and failures as `Result`s passed on
//! with `?`.
//!
//! Usage: expr [statements]

use std::collections::HashMap;
use std::fmt::{self, Display, Write};
use std::process::ExitCode;

/// SplitMix64, the same generator the other halves write out.
struct Rng {
    state: u64,
}

impl Rng {
    fn new(seed: u64) -> Self {
        Rng { state: seed }
    }

    fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9E3779B97F4A7C15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58476D1CE4E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D049BB133111EB);
        z ^ (z >> 31)
    }

    fn below(&mut self, n: u64) -> u64 {
        self.next_u64() % n
    }
}

// --- errors -------------------------------------------------------------------------------

#[derive(Debug, Clone, Copy)]
enum Error {
    Syntax(&'static str),
    UnknownName,
    DivideByZero,
}

impl Error {
    /// The number the other halves give this kind of failure.
    fn code(self) -> u32 {
        match self {
            Error::Syntax(_) => 1,
            Error::UnknownName => 2,
            Error::DivideByZero => 3,
        }
    }
}

impl Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Error::Syntax(message) => message,
            Error::UnknownName => "unknown name",
            Error::DivideByZero => "division by zero",
        })
    }
}

// --- generating the program ---------------------------------------------------------------

/// Weighted: division is rarer than the rest, as in the other halves.
const OPERATORS: [u8; 8] = *b"++--**/%";

fn precedence(op: u8) -> i32 {
    if op == b'+' || op == b'-' {
        1
    } else {
        2
    }
}

/// A number's text, as `Display` writes it, at the end of `out`.
fn write_number(out: &mut String, v: impl Display) {
    write!(out, "{v}").expect("writing to a String cannot fail");
}

fn generate_expr(out: &mut String, rng: &mut Rng, index: i64, depth: i32, context: i32) {
    if depth == 0 || rng.below(4) == 0 {
        let pick = rng.below(1000);
        if pick < 600 || index == 0 {
            write_number(out, rng.below(1000));
        } else if pick < 998 {
            let back = rng.below(index.min(50) as u64) as i64;
            out.push('v');
            write_number(out, index - 1 - back);
        } else {
            // A name no statement defines: evaluating this fails.
            out.push('u');
            write_number(out, rng.below(100));
        }
        return;
    }
    if rng.below(10) == 0 {
        out.push('-');
        generate_expr(out, rng, index, depth - 1, 3);
        return;
    }
    let op = OPERATORS[rng.below(8) as usize];
    let p = precedence(op);
    let wrap = p < context || rng.below(10) == 0;
    if wrap {
        out.push('(');
    }
    generate_expr(out, rng, index, depth - 1, p);
    out.push(' ');
    out.push(char::from(op));
    out.push(' ');
    generate_expr(out, rng, index, depth - 1, p + 1);
    if wrap {
        out.push(')');
    }
}

fn generate(statements: i64) -> String {
    let mut rng = Rng::new(7);
    let mut text = String::new();
    for i in 0..statements {
        text.push_str("let v");
        write_number(&mut text, i);
        text.push_str(" = ");
        generate_expr(&mut text, &mut rng, i, 5, 0);
        text.push('\n');
    }
    text
}

// --- tokens -------------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq)]
enum Token<'a> {
    Number(i64),
    Name(&'a str),
    Let,
    Assign,
    Operator(u8),
    Open,
    Close,
    End,
}

fn is_letter(c: u8) -> bool {
    c.is_ascii_alphabetic() || c == b'_'
}

fn tokenize(text: &str) -> Result<Vec<Token<'_>>, Error> {
    let bytes = text.as_bytes();
    let mut tokens = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        let c = bytes[i];
        if c == b' ' {
            i += 1;
            continue;
        }
        let start = i;
        if c.is_ascii_digit() {
            let mut value = 0;
            while i < bytes.len() && bytes[i].is_ascii_digit() {
                value = value * 10 + i64::from(bytes[i] - b'0');
                i += 1;
            }
            tokens.push(Token::Number(value));
            continue;
        }
        if is_letter(c) {
            while i < bytes.len() && (is_letter(bytes[i]) || bytes[i].is_ascii_digit()) {
                i += 1;
            }
            let word = &text[start..i];
            tokens.push(if word == "let" { Token::Let } else { Token::Name(word) });
            continue;
        }
        i += 1;
        tokens.push(match c {
            b'\n' => Token::End,
            b'=' => Token::Assign,
            b'(' => Token::Open,
            b')' => Token::Close,
            b'+' | b'-' | b'*' | b'/' | b'%' => Token::Operator(c),
            _ => return Err(Error::Syntax("unexpected character")),
        });
    }
    Ok(tokens)
}

// --- the tree -----------------------------------------------------------------------------

enum Expr<'a> {
    Number(i64),
    Name(&'a str),
    Negate(Box<Expr<'a>>),
    Binary { op: u8, lhs: Box<Expr<'a>>, rhs: Box<Expr<'a>> },
}

struct Statement<'a> {
    name: &'a str,
    value: Expr<'a>,
}

/// A recursive-descent parser over one statement's tokens.
struct Parser<'t, 'a> {
    tokens: &'t [Token<'a>],
    at: usize,
}

impl<'t, 'a> Parser<'t, 'a> {
    fn new(tokens: &'t [Token<'a>]) -> Self {
        Parser { tokens, at: 0 }
    }

    /// `let name = expr`, then the end of the line.
    fn statement(&mut self) -> Result<Statement<'a>, Error> {
        self.expect(Token::Let)?;
        let Token::Name(name) = self.peek() else {
            return Err(Error::Syntax("unexpected token"));
        };
        self.at += 1;
        self.expect(Token::Assign)?;
        let value = self.expr()?;
        self.expect(Token::End)?;
        Ok(Statement { name, value })
    }

    fn peek(&self) -> Token<'a> {
        self.tokens.get(self.at).copied().unwrap_or(Token::End)
    }

    fn peek_operator(&self, wanted: &[u8]) -> Option<u8> {
        match self.peek() {
            Token::Operator(op) if wanted.contains(&op) => Some(op),
            _ => None,
        }
    }

    fn expect(&mut self, token: Token) -> Result<(), Error> {
        if self.peek() != token {
            return Err(Error::Syntax("unexpected token"));
        }
        self.at += 1;
        Ok(())
    }

    fn expr(&mut self) -> Result<Expr<'a>, Error> {
        let mut tree = self.term()?;
        while let Some(op) = self.peek_operator(b"+-") {
            self.at += 1;
            let rhs = self.term()?;
            tree = Expr::Binary { op, lhs: Box::new(tree), rhs: Box::new(rhs) };
        }
        Ok(tree)
    }

    fn term(&mut self) -> Result<Expr<'a>, Error> {
        let mut tree = self.unary()?;
        while let Some(op) = self.peek_operator(b"*/%") {
            self.at += 1;
            let rhs = self.unary()?;
            tree = Expr::Binary { op, lhs: Box::new(tree), rhs: Box::new(rhs) };
        }
        Ok(tree)
    }

    fn unary(&mut self) -> Result<Expr<'a>, Error> {
        if self.peek() == Token::Operator(b'-') {
            self.at += 1;
            let inner = self.unary()?;
            return Ok(Expr::Negate(Box::new(inner)));
        }
        self.primary()
    }

    fn primary(&mut self) -> Result<Expr<'a>, Error> {
        match self.peek() {
            Token::Number(value) => {
                self.at += 1;
                Ok(Expr::Number(value))
            }
            Token::Name(text) => {
                self.at += 1;
                Ok(Expr::Name(text))
            }
            Token::Open => {
                self.at += 1;
                let inner = self.expr()?;
                self.expect(Token::Close)?;
                Ok(inner)
            }
            _ => Err(Error::Syntax("expected a number, a name or `(`")),
        }
    }
}

// --- evaluating ---------------------------------------------------------------------------

/// Every result is reduced by this, so no value overflows and all halves agree exactly.
const MODULUS: i64 = 1000003;

type Names<'a> = HashMap<&'a str, i64>;

fn eval(e: &Expr, names: &Names) -> Result<i64, Error> {
    match e {
        Expr::Number(value) => Ok(*value),
        Expr::Name(text) => names.get(text).copied().ok_or(Error::UnknownName),
        Expr::Negate(inner) => Ok(-eval(inner, names)?),
        Expr::Binary { op, lhs, rhs } => {
            let l = eval(lhs, names)?;
            let r = eval(rhs, names)?;
            if (*op == b'/' || *op == b'%') && r == 0 {
                return Err(Error::DivideByZero);
            }
            let value = match op {
                b'+' => l + r,
                b'-' => l - r,
                b'*' => l * r,
                b'/' => l / r,
                _ => l % r,
            };
            Ok(value % MODULUS)
        }
    }
}

fn run(statements: i64) -> Result<(), Error> {
    let program = generate(statements);
    let all = tokenize(&program)?;

    let mut names = Names::new();
    let mut checksum: u64 = 0;
    let mut failures = [0_i64; 4];
    // One statement is the tokens up to and including the end of its line.
    for line in all.split_inclusive(|&t| t == Token::End) {
        let statement = match Parser::new(line).statement() {
            Ok(statement) => statement,
            Err(e) => {
                failures[e.code() as usize] += 1;
                checksum = checksum.wrapping_mul(31).wrapping_add(u64::from(e.code()));
                continue;
            }
        };
        // A statement that fails still defines its name, as one, so one failure does not
        // make every statement that mentions it fail too.
        let value = match eval(&statement.value, &names) {
            Ok(value) => value,
            Err(e) => {
                failures[e.code() as usize] += 1;
                checksum = checksum.wrapping_mul(31).wrapping_add(u64::from(e.code()));
                1
            }
        };
        names.insert(statement.name, value);
        checksum = checksum.wrapping_mul(31).wrapping_add(value as u64);
    }
    println!(
        "{} bytes, {} tokens, {} names, {} unknown-name, {} divide-by-zero, {} syntax",
        program.len(),
        all.len(),
        names.len(),
        failures[2],
        failures[3],
        failures[1]
    );
    println!("checksum {checksum}");
    Ok(())
}

fn main() -> ExitCode {
    let statements = std::env::args().nth(1).and_then(|a| a.parse().ok()).unwrap_or(100000);
    match run(statements) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}
