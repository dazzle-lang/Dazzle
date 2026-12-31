//! The C preprocessor, as much of it as the runtime's header and `dz_c`'s output use:
//! conditions, object and function macros, and `##`. The header is read for its types, its
//! functions' declarations and the small functions it defines inline, which are compiled with
//! the program as they stand there, so there is no second copy of any to keep in step.

use std::rc::Rc;

use crate::token::{lex, FastMap, IntKind, Names, Op, Sym, Tok, Token, P};
use crate::Refused;

struct Macro {
    params: Option<Vec<Sym>>,
    body: Vec<Token>,
    /// This backend's own, which the header's `#define` of the same name leaves alone.
    ours: bool,
}

#[derive(Default)]
pub struct Macros {
    all: FastMap<Sym, Rc<Macro>>,
    /// Those being expanded, which a macro's own body does not expand again.
    active: Vec<Sym>,
}

type Out = Vec<Token>;

/// What a macro wrote is of the line it is named on.
fn of_line(toks: &mut [Token], line: u32) {
    for t in toks.iter_mut().filter(|t| t.line == 0) {
        t.line = line;
    }
}

fn is(t: Option<&Token>, p: P) -> bool {
    t.is_some_and(|t| t.tok == Tok::P(p))
}

impl Macros {
    pub fn has(&self, name: Sym) -> bool {
        self.all.contains_key(&name)
    }

    /// `text`'s tokens with its directives obeyed and its macros expanded.
    pub fn read(&mut self, text: &str, names: &mut Names) -> Result<Rc<[Token]>, Refused> {
        let mut toks = Vec::with_capacity(text.len() / 4);
        lex(text, names, &mut toks)?;
        // Nearly every text is a function of the program's, with no directive in it.
        if !toks.iter().any(|t| t.first && t.tok == Tok::P(P::Hash)) {
            let mut out = Vec::with_capacity(toks.len() + 16);
            self.expand(&toks, names, &mut out)?;
            return Ok(out.into());
        }
        let mut out = Vec::with_capacity(toks.len());
        // For each `#if` open: whether this part of it is read, and whether one was.
        let mut open: Vec<(bool, bool)> = Vec::new();
        let mut i = 0;
        while i < toks.len() {
            let reading = open.iter().all(|(on, _)| *on);
            if !(toks[i].first && toks[i].tok == Tok::P(P::Hash)) {
                let end = (i + 1..toks.len())
                    .find(|&j| toks[j].first && toks[j].tok == Tok::P(P::Hash))
                    .unwrap_or(toks.len());
                if reading {
                    self.expand(&toks[i..end], names, &mut out)?;
                }
                i = end;
                continue;
            }
            let end = (i + 1..toks.len()).find(|&j| toks[j].first).unwrap_or(toks.len());
            let line = &toks[i + 1..end];
            i = end;
            let Some((Token { tok: Tok::Name(what), .. }, rest)) = line.split_first() else {
                continue;
            };
            let what = names.name(*what).clone();
            let outer = open.split_last().is_none_or(|(_, o)| o.iter().all(|(on, _)| *on));
            match &*what {
                "if" | "ifdef" | "ifndef" => {
                    let on = reading
                        && match &*what {
                            "if" => self.condition(rest, names)?,
                            w => self.defined(rest.first()) == (w == "ifdef"),
                        };
                    open.push((on, on));
                }
                "elif" => {
                    let Some(&(_, taken)) = open.last() else { continue };
                    let on = !taken && outer && self.condition(rest, names)?;
                    open.pop();
                    open.push((on, taken || on));
                }
                "else" => {
                    if let Some(last) = open.last_mut() {
                        *last = (!last.1, true);
                    }
                }
                "endif" => {
                    open.pop();
                }
                "define" if reading => self.define(rest, false)?,
                "undef" if reading => {
                    if let Some(Token { tok: Tok::Name(n), .. }) = rest.first() {
                        self.all.remove(n);
                    }
                }
                // `#pragma pack(push, 1)`, which a packed C++ class is laid out by, and
                // `#pragma pack(pop)`: a word no program can write, and how far to align.
                "pragma"
                    if reading
                        && matches!(rest.first(), Some(t) if t.tok == Tok::Name(names.sym("pack"))) =>
                {
                    let most = rest.iter().find(|t| matches!(t.tok, Tok::Int(..)));
                    let none = Token { tok: Tok::Int(0, IntKind::Int), first: false, line: 0 };
                    out.push(Token { tok: Tok::Name(names.sym("#pack")), first: false, line: 0 });
                    out.push(*most.unwrap_or(&none));
                }
                "define" | "undef" | "include" | "pragma" => {}
                other if reading => return Err(Refused::new(format!("`#{other}`"))),
                _ => {}
            }
        }
        Ok(out.into())
    }

    /// The macros of this backend's own, one `name(params) body` to a line.
    pub fn ours(&mut self, text: &str, names: &mut Names) -> Result<(), Refused> {
        for line in text.lines().filter(|l| !l.trim().is_empty()) {
            let mut toks = Vec::new();
            lex(line, names, &mut toks)?;
            self.define(&toks, true)?;
        }
        Ok(())
    }

    /// `F(x) …` and `F (x)` are told apart by a space C sees and the tokens do not keep: no
    /// macro read here has a body that starts with a bracket and names no parameter, but for
    /// those whose parameters are none, `F() ((void)0)`.
    fn define(&mut self, line: &[Token], ours: bool) -> Result<(), Refused> {
        let Some((Token { tok: Tok::Name(name), .. }, mut rest)) = line.split_first() else {
            return Err(Refused::new("a `#define` with no name"));
        };
        if self.all.get(name).is_some_and(|m| m.ours) && !ours {
            return Ok(());
        }
        let mut params = None;
        if is(rest.first(), P::LParen) {
            let close = rest.iter().position(|t| t.tok == Tok::P(P::RParen)).unwrap_or(0);
            let mut named = Vec::new();
            let list = rest[1..close].iter().enumerate().all(|(i, t)| match t.tok {
                Tok::Name(n) if i % 2 == 0 => {
                    named.push(n);
                    true
                }
                Tok::P(P::Comma) => i % 2 == 1,
                _ => false,
            });
            // `((T)0)` and `(__SANITIZE …)` are bodies: a parameter list has something after.
            if list && close + 1 < rest.len() {
                params = Some(named);
                rest = &rest[close + 1..];
            }
        }
        let body = rest.to_vec();
        self.all.insert(*name, Rc::new(Macro { params, body, ours }));
        Ok(())
    }

    fn defined(&self, t: Option<&Token>) -> bool {
        matches!(t, Some(Token { tok: Tok::Name(n), .. }) if self.all.contains_key(n))
    }

    fn expand(&mut self, toks: &[Token], names: &mut Names, out: &mut Out) -> Result<(), Refused> {
        let mut i = 0;
        while i < toks.len() {
            let t = toks[i];
            i += 1;
            let Tok::Name(n) = t.tok else {
                out.push(t);
                continue;
            };
            let Some(m) = self.all.get(&n).filter(|_| !self.active.contains(&n)).cloned() else {
                out.push(t);
                continue;
            };
            let Some(params) = &m.params else {
                self.active.push(n);
                let from = out.len();
                let done = self.expand(&m.body, names, out);
                self.active.pop();
                done?;
                of_line(&mut out[from..], t.line);
                continue;
            };
            if !is(toks.get(i), P::LParen) {
                out.push(t);
                continue;
            }
            // The arguments, each expanded on its own but where `##` joins it.
            let mut raw: Vec<Vec<Token>> = vec![Vec::new()];
            let mut depth = 0;
            loop {
                let Some(&a) = toks.get(i) else {
                    return Err(Refused::new(format!("the call of `{}`", names.name(n))));
                };
                i += 1;
                match a.tok {
                    Tok::P(P::LParen) => {
                        depth += 1;
                        if depth == 1 {
                            continue;
                        }
                    }
                    Tok::P(P::RParen) => {
                        depth -= 1;
                        if depth == 0 {
                            break;
                        }
                    }
                    Tok::P(P::Comma) if depth == 1 => {
                        raw.push(Vec::new());
                        continue;
                    }
                    _ => {}
                }
                raw.last_mut().expect("one at least").push(a);
            }
            let empty = raw.len() == 1 && raw[0].is_empty();
            if raw.len() != params.len() && !(params.is_empty() && empty) {
                return Err(Refused::new(format!("the arguments of `{}`", names.name(n))));
            }
            let mut put = Vec::with_capacity(m.body.len());
            let mut k = 0;
            while k < m.body.len() {
                let b = m.body[k];
                k += 1;
                let joined = is(m.body.get(k), P::HashHash);
                if joined {
                    let part = |t: Token| match t.tok {
                        Tok::Name(p) => match params.iter().position(|x| *x == p) {
                            Some(a) => raw[a].clone(),
                            None => vec![t],
                        },
                        _ => vec![t],
                    };
                    let mut text = spelled(&part(b), names)?;
                    while is(m.body.get(k), P::HashHash) {
                        let next = *m.body.get(k + 1).ok_or_else(|| Refused::new("`##`"))?;
                        text.push_str(&spelled(&part(next), names)?);
                        k += 2;
                    }
                    lex(&text, names, &mut put)?;
                    continue;
                }
                match b.tok {
                    Tok::Name(p) if params.contains(&p) => {
                        let a = params.iter().position(|x| *x == p).unwrap_or(0);
                        self.expand(&raw[a], names, &mut put)?;
                    }
                    _ => put.push(b),
                }
            }
            self.active.push(n);
            let from = out.len();
            let done = self.expand(&put, names, out);
            self.active.pop();
            done?;
            of_line(&mut out[from..], t.line);
        }
        Ok(())
    }

    /// `#if`'s condition.
    fn condition(&mut self, line: &[Token], names: &mut Names) -> Result<bool, Refused> {
        let word = names.sym("defined");
        let mut toks = Vec::new();
        let mut i = 0;
        while i < line.len() {
            if line[i].tok == Tok::Name(word) {
                let bracket = is(line.get(i + 1), P::LParen);
                let on = self.defined(line.get(i + 1 + usize::from(bracket)));
                toks.push(Token {
                    tok: Tok::Int(u64::from(on), IntKind::Int),
                    first: false,
                    line: 0,
                });
                i += if bracket { 4 } else { 2 };
            } else {
                toks.push(line[i]);
                i += 1;
            }
        }
        let mut expanded = Vec::new();
        self.expand(&toks, names, &mut expanded)?;
        let mut at = 0;
        let v = value(&expanded, &mut at, 0)?;
        if at != expanded.len() {
            return Err(Refused::new("an `#if` condition"));
        }
        Ok(v != 0)
    }
}

/// How tightly each operator binds in C, the loosest first.
pub fn binds(op: Op) -> u8 {
    match op {
        Op::OrOr => 1,
        Op::AndAnd => 2,
        Op::Or => 3,
        Op::Xor => 4,
        Op::And => 5,
        Op::Eq | Op::Ne => 6,
        Op::Lt | Op::Le | Op::Gt | Op::Ge => 7,
        Op::Shl | Op::Shr => 8,
        Op::Add | Op::Sub => 9,
        Op::Mul | Op::Div | Op::Rem => 10,
    }
}

fn value(toks: &[Token], at: &mut usize, above: u8) -> Result<i64, Refused> {
    let odd = || Refused::new("an `#if` condition");
    let t = toks.get(*at).ok_or_else(odd)?;
    *at += 1;
    let mut left = match t.tok {
        Tok::Int(v, _) => v as i64,
        // A name that is no macro is 0.
        Tok::Name(_) => 0,
        Tok::P(P::Bang) => i64::from(value(toks, at, 11)? == 0),
        Tok::P(P::LParen) => {
            let v = value(toks, at, 0)?;
            if !is(toks.get(*at), P::RParen) {
                return Err(odd());
            }
            *at += 1;
            v
        }
        _ => return Err(odd()),
    };
    while let Some(Token { tok: Tok::P(P::Op(op)), .. }) = toks.get(*at) {
        let b = binds(*op);
        if b <= above {
            break;
        }
        *at += 1;
        let right = value(toks, at, b)?;
        left = match op {
            Op::OrOr => i64::from(left != 0 || right != 0),
            Op::AndAnd => i64::from(left != 0 && right != 0),
            Op::Eq => i64::from(left == right),
            Op::Ne => i64::from(left != right),
            Op::Lt => i64::from(left < right),
            Op::Le => i64::from(left <= right),
            Op::Gt => i64::from(left > right),
            Op::Ge => i64::from(left >= right),
            _ => return Err(odd()),
        };
    }
    Ok(left)
}

/// Tokens as text again, to be joined by `##`.
fn spelled(toks: &[Token], names: &Names) -> Result<String, Refused> {
    let mut out = String::new();
    for t in toks {
        match t.tok {
            Tok::Name(n) => out.push_str(names.name(n)),
            Tok::Int(v, IntKind::Int) => out.push_str(&v.to_string()),
            Tok::Int(v, IntKind::Uint) => out.push_str(&format!("{v}u")),
            // `UINT64_C(18446744073709551615)`: its suffix is what is joined to it.
            Tok::Int(v, _) => out.push_str(&v.to_string()),
            _ => return Err(Refused::new("a `##` of something other than a name or a number")),
        }
    }
    Ok(out)
}
