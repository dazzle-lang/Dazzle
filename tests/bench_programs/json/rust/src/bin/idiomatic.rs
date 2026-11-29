//! JSON: the Rust half of a whole-program benchmark (tests/bench_programs/README.md).
//! `main.cpp` and `src/main.dz` are the same program in C++ and Dazzle, and all must print
//! the same checksum.
//!
//! Written as a Rust reviewer would accept it: a tree of an enum with `Vec` and `String`, a
//! parser over `&str` returning `Result`, `str::parse` and `Display` for numbers, and
//! reading and writing the record written by hand, since std has no reflection.
//!
//! `Display` writes a float's shortest digits that read back to it, as the other halves do,
//! but never with an exponent, where `std::to_chars` uses one if it is shorter. No number
//! this program generates is large or small enough for that.
//!
//! Usage: json [records]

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

const WORDS: [&str; 16] = [
    "amber", "basalt", "cedar", "dune", "ember", "fjord", "garnet", "harbor", "iris", "jade",
    "kelp", "lumen", "moss", "nectar", "onyx", "pine",
];

#[derive(Default)]
struct Vec3 {
    x: f32,
    y: f32,
    z: f32,
}

#[derive(Default)]
struct Record {
    id: u64,
    name: String,
    tags: Vec<String>,
    pos: Vec3,
    active: bool,
    score: Option<f64>,
}

// --- errors -------------------------------------------------------------------------------

#[derive(Debug)]
enum Error {
    Syntax { message: &'static str, at: usize },
    Shape(&'static str),
}

impl Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Syntax { message, at } => write!(f, "{message} at byte {at}"),
            Error::Shape(message) => f.write_str(message),
        }
    }
}

// --- the input ----------------------------------------------------------------------------

/// A number's text, as `Display` writes it, at the end of `out`.
fn write_number(out: &mut String, v: impl Display) {
    write!(out, "{v}").expect("writing to a String cannot fail");
}

/// `v` / 10^`places`, with exactly `places` digits after the point.
fn write_fixed(out: &mut String, v: i64, places: u32) {
    let scale = 10_i64.pow(places);
    if v < 0 {
        out.push('-');
    }
    let a = v.abs();
    write_number(out, a / scale);
    out.push('.');
    let frac = a % scale;
    let mut d = scale / 10;
    while d > 0 {
        out.push(char::from(b'0' + (frac / d % 10) as u8));
        d /= 10;
    }
}

fn word(rng: &mut Rng) -> &'static str {
    WORDS[rng.below(16) as usize]
}

fn generate(count: i64) -> String {
    let mut rng = Rng::new(2718);
    let mut out = String::from("[\n");
    for i in 0..count {
        if i > 0 {
            out.push_str(",\n");
        }
        out.push_str("  {\"name\": \"");
        let words = 1 + rng.below(3);
        for w in 0..words {
            if w > 0 {
                out.push(' ');
            }
            out.push_str(word(&mut rng));
        }
        if rng.below(16) == 0 {
            out.push_str(" \\\"the\\\\second\\\"");
        }
        out.push_str("\", \"id\": ");
        write_number(&mut out, i as u64 * 7 + 3);
        out.push_str(", \"pos\": {\"x\": ");
        write_fixed(&mut out, rng.below(200001) as i64 - 100000, 2);
        out.push_str(", \"y\": ");
        write_fixed(&mut out, rng.below(200001) as i64 - 100000, 2);
        out.push_str(", \"z\": ");
        write_fixed(&mut out, rng.below(200001) as i64 - 100000, 2);
        out.push_str("}, \"tags\": [");
        let tags = rng.below(5);
        for t in 0..tags {
            if t > 0 {
                out.push_str(", ");
            }
            out.push('"');
            out.push_str(word(&mut rng));
            out.push('"');
        }
        out.push_str("], \"score\": ");
        if rng.below(4) == 0 {
            out.push_str("null");
        } else {
            write_fixed(&mut out, rng.below(100001) as i64, 3);
        }
        out.push_str(", \"is_active\": ");
        out.push_str(if rng.below(2) == 0 { "true" } else { "false" });
        if rng.below(3) == 0 {
            out.push_str(", \"meta\": {\"seen\": [");
            let seen = 1 + rng.below(3);
            for s in 0..seen {
                if s > 0 {
                    out.push_str(", ");
                }
                write_number(&mut out, rng.below(1000));
            }
            out.push_str("], \"note\": \"");
            out.push_str(word(&mut rng));
            out.push_str("\"}");
        }
        out.push('}');
    }
    out.push_str("\n]\n");
    out
}

// --- the tree, and the parser -------------------------------------------------------------

enum Json {
    Null,
    Bool(bool),
    Number(f64),
    Text(String),
    Array(Vec<Json>),
    Object(Vec<Member>),
}

struct Member {
    key: String,
    value: Json,
}

struct Parser<'a> {
    text: &'a str,
    at: usize,
}

impl<'a> Parser<'a> {
    fn new(text: &'a str) -> Self {
        Parser { text, at: 0 }
    }

    fn value(&mut self) -> Result<Json, Error> {
        self.skip_space();
        let Some(c) = self.peek() else {
            return Err(self.error("unexpected end of the text"));
        };
        match c {
            b'{' => self.object(),
            b'[' => self.array(),
            b'"' => Ok(Json::Text(self.string()?)),
            b't' => {
                self.word("true", "expected `true`")?;
                Ok(Json::Bool(true))
            }
            b'f' => {
                self.word("false", "expected `false`")?;
                Ok(Json::Bool(false))
            }
            b'n' => {
                self.word("null", "expected `null`")?;
                Ok(Json::Null)
            }
            _ => self.number(),
        }
    }

    fn error(&self, message: &'static str) -> Error {
        Error::Syntax { message, at: self.at }
    }

    fn peek(&self) -> Option<u8> {
        self.text.as_bytes().get(self.at).copied()
    }

    fn skip_space(&mut self) {
        while let Some(b' ' | b'\n' | b'\r' | b'\t') = self.peek() {
            self.at += 1;
        }
    }

    /// Past `c`, if it is next.
    fn eat(&mut self, c: u8) -> bool {
        let found = self.peek() == Some(c);
        if found {
            self.at += 1;
        }
        found
    }

    /// Past `c`, after any space, or an error.
    fn expect(&mut self, c: u8, message: &'static str) -> Result<(), Error> {
        self.skip_space();
        if !self.eat(c) {
            return Err(self.error(message));
        }
        Ok(())
    }

    fn word(&mut self, word: &str, message: &'static str) -> Result<(), Error> {
        if !self.text.as_bytes()[self.at..].starts_with(word.as_bytes()) {
            return Err(self.error(message));
        }
        self.at += word.len();
        Ok(())
    }

    fn number(&mut self) -> Result<Json, Error> {
        let start = self.at;
        while let Some(b'0'..=b'9' | b'-' | b'+' | b'.' | b'e' | b'E') = self.peek() {
            self.at += 1;
        }
        match self.text[start..self.at].parse() {
            Ok(v) => Ok(Json::Number(v)),
            Err(_) => Err(Error::Syntax { message: "not a number", at: start }),
        }
    }

    /// A string's text, its escapes undone. The opening quote is next.
    fn string(&mut self) -> Result<String, Error> {
        self.at += 1;
        let mut out = String::new();
        let mut run = self.at;
        while let Some(c) = self.peek() {
            if c == b'"' {
                out.push_str(&self.text[run..self.at]);
                self.at += 1;
                return Ok(out);
            }
            if c != b'\\' {
                self.at += 1;
                continue;
            }
            out.push_str(&self.text[run..self.at]);
            let Some(&e) = self.text.as_bytes().get(self.at + 1) else {
                break;
            };
            self.at += 2;
            match e {
                b'"' | b'\\' | b'/' => out.push(char::from(e)),
                b'n' => out.push('\n'),
                b't' => out.push('\t'),
                b'r' => out.push('\r'),
                b'b' => out.push('\u{8}'),
                b'f' => out.push('\u{c}'),
                b'u' => {
                    let Some(digits) = self.text.as_bytes().get(self.at..self.at + 4) else {
                        return Err(self.error("a short \\u escape"));
                    };
                    let mut code = 0;
                    for &h in digits {
                        let d = char::from(h).to_digit(16);
                        code = code * 16 + d.ok_or_else(|| self.error("not a hex digit"))?;
                    }
                    self.at += 4;
                    out.push(char::from_u32(code).ok_or_else(|| self.error("not a character"))?);
                }
                _ => return Err(self.error("an unknown escape")),
            }
            run = self.at;
        }
        Err(self.error("a string with no end"))
    }

    fn array(&mut self) -> Result<Json, Error> {
        self.at += 1;
        let mut items = Vec::new();
        self.skip_space();
        if self.eat(b']') {
            return Ok(Json::Array(items));
        }
        loop {
            items.push(self.value()?);
            self.skip_space();
            if !self.eat(b',') {
                break;
            }
        }
        self.expect(b']', "expected `]`")?;
        Ok(Json::Array(items))
    }

    fn object(&mut self) -> Result<Json, Error> {
        self.at += 1;
        let mut members = Vec::new();
        self.skip_space();
        if self.eat(b'}') {
            return Ok(Json::Object(members));
        }
        loop {
            self.skip_space();
            if self.peek() != Some(b'"') {
                return Err(self.error("expected a key"));
            }
            let key = self.string()?;
            self.expect(b':', "expected `:`")?;
            let value = self.value()?;
            members.push(Member { key, value });
            self.skip_space();
            if !self.eat(b',') {
                break;
            }
        }
        self.expect(b'}', "expected `}`")?;
        Ok(Json::Object(members))
    }
}

// --- the tree to records, by hand ---------------------------------------------------------

fn record_from_json(members: &[Member]) -> Result<Record, Error> {
    let mut r = Record::default();
    for m in members {
        match m.key.as_str() {
            "id" => {
                let Json::Number(n) = m.value else {
                    return Err(Error::Shape("`id` is not a number"));
                };
                r.id = n as u64;
            }
            "name" => {
                let Json::Text(s) = &m.value else {
                    return Err(Error::Shape("`name` is not a string"));
                };
                r.name = s.clone();
            }
            "tags" => {
                let Json::Array(a) = &m.value else {
                    return Err(Error::Shape("`tags` is not an array"));
                };
                for t in a {
                    let Json::Text(s) = t else {
                        return Err(Error::Shape("a tag is not a string"));
                    };
                    r.tags.push(s.clone());
                }
            }
            "pos" => {
                let Json::Object(o) = &m.value else {
                    return Err(Error::Shape("`pos` is not an object"));
                };
                for c in o {
                    let Json::Number(n) = c.value else {
                        return Err(Error::Shape("an axis is not a number"));
                    };
                    let v = n as f32;
                    match c.key.as_str() {
                        "x" => r.pos.x = v,
                        "y" => r.pos.y = v,
                        "z" => r.pos.z = v,
                        _ => {}
                    }
                }
            }
            "is_active" => {
                let Json::Bool(b) = m.value else {
                    return Err(Error::Shape("`is_active` is not a bool"));
                };
                r.active = b;
            }
            "score" => {
                r.score = match m.value {
                    Json::Null => None,
                    Json::Number(n) => Some(n),
                    _ => return Err(Error::Shape("`score` is not a number")),
                };
            }
            _ => {}
        }
    }
    Ok(r)
}

fn records_from_json(tree: &Json) -> Result<Vec<Record>, Error> {
    let Json::Array(items) = tree else {
        return Err(Error::Shape("the document is not an array"));
    };
    let mut records = Vec::new();
    for item in items {
        let Json::Object(o) = item else {
            return Err(Error::Shape("a record is not an object"));
        };
        records.push(record_from_json(o)?);
    }
    Ok(records)
}

// --- records to JSON, by hand -------------------------------------------------------------

fn write_text(out: &mut String, s: &str) {
    out.push('"');
    let mut run = 0;
    for (i, c) in s.bytes().enumerate() {
        if c != b'"' && c != b'\\' && c >= 0x20 {
            continue;
        }
        out.push_str(&s[run..i]);
        match c {
            b'"' => out.push_str("\\\""),
            b'\\' => out.push_str("\\\\"),
            b'\n' => out.push_str("\\n"),
            _ => write!(out, "\\u{c:04x}").expect("writing to a String cannot fail"),
        }
        run = i + 1;
    }
    out.push_str(&s[run..]);
    out.push('"');
}

fn record_to_json(out: &mut String, r: &Record) {
    out.push_str("{\"id\":");
    write_number(out, r.id);
    out.push_str(",\"name\":");
    write_text(out, &r.name);
    out.push_str(",\"tags\":[");
    for (i, tag) in r.tags.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        write_text(out, tag);
    }
    out.push_str("],\"pos\":{\"x\":");
    write_number(out, r.pos.x);
    out.push_str(",\"y\":");
    write_number(out, r.pos.y);
    out.push_str(",\"z\":");
    write_number(out, r.pos.z);
    out.push_str("},\"is_active\":");
    out.push_str(if r.active { "true" } else { "false" });
    out.push_str(",\"score\":");
    match r.score {
        Some(score) => write_number(out, score),
        None => out.push_str("null"),
    }
    out.push('}');
}

fn to_json(records: &[Record]) -> String {
    let mut out = String::from("[");
    for (i, r) in records.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        record_to_json(&mut out, r);
    }
    out.push(']');
    out
}

fn run(count: i64) -> Result<(), Error> {
    let text = generate(count);
    let tree = Parser::new(&text).value()?;
    let records = records_from_json(&tree)?;
    let out = to_json(&records);

    // FNV-1a over every byte written.
    let checksum = out
        .bytes()
        .fold(1469598103934665603_u64, |h, b| (h ^ u64::from(b)).wrapping_mul(1099511628211));
    println!("{} bytes read, {} records, {} bytes written", text.len(), records.len(), out.len());
    println!("checksum {checksum}");
    Ok(())
}

fn main() -> ExitCode {
    let count = std::env::args().nth(1).and_then(|a| a.parse().ok()).unwrap_or(100000);
    match run(count) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}
