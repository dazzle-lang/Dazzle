//! How `dz api search` and `dz doc search` match a word someone typed against what the
//! library and the documents write (T-0415). Someone asking for `seconds` wants `as_secs`,
//! and someone asking for `tangent` wants `tan`, so a word stands for its usual short and
//! long forms too, and for itself without a plural `s`.

/// A long form and the short one the library writes, each way round.
const SHORT: &[(&str, &str)] = &[
    ("seconds", "secs"),
    ("second", "sec"),
    ("milliseconds", "millis"),
    ("microseconds", "micros"),
    ("nanoseconds", "nanos"),
    ("length", "len"),
    ("size", "len"),
    ("number", "num"),
    ("string", "str"),
    ("character", "char"),
    ("index", "idx"),
    ("position", "pos"),
    ("maximum", "max"),
    ("minimum", "min"),
    ("absolute", "abs"),
    ("power", "pow"),
    ("tangent", "tan"),
    ("sine", "sin"),
    ("cosine", "cos"),
    ("arctangent", "atan"),
    ("logarithm", "log"),
    ("exponential", "exp"),
    ("square", "sqrt"),
    ("root", "sqrt"),
    ("capacity", "cap"),
    ("previous", "prev"),
    ("buffer", "buf"),
    ("directory", "dir"),
    ("allocate", "alloc"),
    ("allocator", "alloc"),
    ("initialize", "init"),
    ("random", "rand"),
    ("reference", "ref"),
    ("format", "fmt"),
    ("delete", "remove"),
    ("erase", "remove"),
    ("vector", "vec"),
];

/// `word`, lowercased, and the other ways it is written.
pub fn spellings(word: &str) -> Vec<String> {
    let word = word.to_lowercase();
    let mut out = vec![word.clone()];
    let mut add = |s: &str| {
        if !out.iter().any(|o| o == s) {
            out.push(s.to_owned());
        }
    };
    if let Some(one) = word.strip_suffix('s').filter(|w| w.len() >= 3) {
        add(one);
    }
    for &(long, short) in SHORT {
        if word == long || word.strip_suffix('s') == Some(long) {
            add(short);
        } else if word == short {
            add(long);
        }
    }
    out
}

/// Whether `text`, lowercased already, says one of `spellings`.
pub fn says(text: &str, spellings: &[String]) -> bool {
    spellings.iter().any(|s| text.contains(s.as_str()))
}

/// A name's words, lowercased: `as_secs_f32` is `as`, `secs`, `f32`, and `DrawText` is
/// `draw` and `text`.
pub fn parts(name: &str) -> Vec<String> {
    let mut out = Vec::new();
    for piece in name.split(['_', ':']).filter(|p| !p.is_empty()) {
        let mut word = String::new();
        let mut prev_lower = false;
        for c in piece.chars() {
            if c.is_uppercase() && prev_lower && !word.is_empty() {
                out.push(std::mem::take(&mut word));
            }
            prev_lower = c.is_lowercase() || c.is_ascii_digit();
            word.extend(c.to_lowercase());
        }
        if !word.is_empty() {
            out.push(word);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_word_stands_for_its_short_form() {
        assert!(spellings("seconds").contains(&"secs".to_owned()));
        assert!(spellings("Tangent").contains(&"tan".to_owned()));
        assert!(spellings("len").contains(&"length".to_owned()));
        assert!(spellings("points").contains(&"point".to_owned()));
        assert_eq!(spellings("is"), vec!["is".to_owned()]);
    }

    #[test]
    fn a_name_in_parts() {
        assert_eq!(parts("as_secs_f32"), ["as", "secs", "f32"]);
        assert_eq!(parts("DrawText"), ["draw", "text"]);
        assert_eq!(parts("GL_SINGLE_COLOR"), ["gl", "single", "color"]);
    }
}
