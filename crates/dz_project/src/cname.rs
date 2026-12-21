//! The names a Dazzle library may give C (spec §15.5): an `#[export]` function's, and the
//! manifest's `init` and `shutdown`. Each is a symbol of the whole program it is linked
//! into, and stands in a header C and C++ read, so it must be free in both.

/// Why C cannot use `name` as a library function's name, or `None` when it can.
pub fn refused(name: &str) -> Option<&'static str> {
    let mut chars = name.chars();
    let first = chars.next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_');
    if !first || !chars.all(|c| c.is_ascii_alphanumeric() || c == '_') {
        return Some("a C name is letters, digits and `_`, all ASCII, and starts with no digit");
    }
    if name.starts_with("dz_") {
        return Some("names starting with `dz_` belong to Dazzle's runtime");
    }
    // C reserves both forms for the compiler and its library, C++ `__` anywhere in a name.
    if name.contains("__")
        || (name.starts_with('_') && name[1..].starts_with(|c: char| c.is_ascii_uppercase()))
    {
        return Some("C and C++ keep names with `__`, or starting with `_` and a capital");
    }
    if is_keyword(name) {
        return Some("it is a keyword in C or C++");
    }
    if name == "main" {
        return Some("it is where a C program starts");
    }
    if in_c_library(name) {
        return Some("the C library has a function or macro of that name");
    }
    None
}

/// A keyword of C11 or C++, or a macro of a header the generated one includes. The header is
/// read by both, so a parameter or a field named one is written otherwise there.
#[rustfmt::skip]
pub fn is_keyword(s: &str) -> bool {
    matches!(
        s,
        // C11
        "auto" | "break" | "case" | "char" | "const" | "continue" | "default" | "do"
            | "double" | "else" | "enum" | "extern" | "float" | "for" | "goto" | "if"
            | "inline" | "int" | "long" | "register" | "restrict" | "return" | "short"
            | "signed" | "sizeof" | "static" | "struct" | "switch" | "typedef" | "union"
            | "unsigned" | "void" | "volatile" | "while"
        // C++, and C23
            | "alignas" | "alignof" | "and" | "and_eq" | "asm" | "bitand" | "bitor" | "bool"
            | "catch" | "char8_t" | "char16_t" | "char32_t" | "class" | "co_await"
            | "co_return" | "co_yield" | "compl" | "concept" | "const_cast" | "consteval"
            | "constexpr" | "constinit" | "decltype" | "delete" | "dynamic_cast"
            | "explicit" | "export" | "false" | "friend" | "mutable" | "namespace" | "new"
            | "noexcept" | "not" | "not_eq" | "nullptr" | "operator" | "or" | "or_eq"
            | "private" | "protected" | "public" | "reinterpret_cast" | "requires"
            | "static_assert" | "static_cast" | "template" | "this" | "thread_local"
            | "throw" | "true" | "try" | "typeid" | "typename" | "typeof" | "using"
            | "virtual" | "wchar_t" | "xor" | "xor_eq"
        // GNU C's default mode, and macros
            | "NULL" | "offsetof" | "linux" | "unix" | "near" | "far"
    )
}

/// A name the C library defines, which a library's function of that name would replace for the
/// whole program, or clash with where the header is read beside the library's own.
#[rustfmt::skip]
fn in_c_library(s: &str) -> bool {
    matches!(
        s,
        "WinMain" | "wmain" | "DllMain" | "errno" | "stdin" | "stdout" | "stderr"
        // <stdlib.h>
            | "abort" | "abs" | "aligned_alloc" | "atexit" | "atof" | "atoi" | "atol"
            | "atoll" | "at_quick_exit" | "bsearch" | "calloc" | "div" | "exit" | "free"
            | "getenv" | "labs" | "ldiv" | "llabs" | "lldiv" | "malloc" | "mblen" | "mbstowcs"
            | "mbtowc" | "qsort" | "quick_exit" | "rand" | "random" | "realloc" | "setenv"
            | "srand" | "srandom" | "strtod" | "strtof" | "strtol" | "strtold" | "strtoll"
            | "strtoul" | "strtoull" | "system" | "unsetenv" | "wcstombs" | "wctomb"
        // <stdio.h>
            | "clearerr" | "fclose" | "feof" | "ferror" | "fflush" | "fgetc" | "fgetpos"
            | "fgets" | "fopen" | "fprintf" | "fputc" | "fputs" | "fread" | "freopen"
            | "fscanf" | "fseek" | "fsetpos" | "ftell" | "fwrite" | "getc" | "getchar"
            | "getline" | "gets" | "perror" | "printf" | "putc" | "putchar" | "puts"
            | "remove" | "rename" | "rewind" | "scanf" | "setbuf" | "setvbuf" | "snprintf"
            | "sprintf" | "sscanf" | "tmpfile" | "tmpnam" | "ungetc" | "vfprintf" | "vprintf"
            | "vsnprintf" | "vsprintf"
        // <string.h>
            | "index" | "memchr" | "memcmp" | "memcpy" | "memmove" | "memset" | "rindex"
            | "strcat" | "strchr" | "strcmp" | "strcoll" | "strcpy" | "strcspn" | "strdup"
            | "strerror" | "strlen" | "strncat" | "strncmp" | "strncpy" | "strpbrk"
            | "strrchr" | "strspn" | "strstr" | "strtok" | "strxfrm"
        // <ctype.h>
            | "isalnum" | "isalpha" | "isblank" | "iscntrl" | "isdigit" | "isgraph" | "islower"
            | "isprint" | "ispunct" | "isspace" | "isupper" | "isxdigit" | "tolower"
            | "toupper"
        // <math.h>
            | "acos" | "acosf" | "acosh" | "asin" | "asinf" | "asinh" | "atan" | "atan2"
            | "atan2f" | "atanf" | "atanh" | "cbrt" | "ceil" | "ceilf" | "copysign" | "cos"
            | "cosf" | "cosh" | "erf" | "erfc" | "exp" | "exp2" | "expf" | "expm1" | "fabs"
            | "fabsf" | "fdim" | "floor" | "floorf" | "fma" | "fmax" | "fmaxf" | "fmin"
            | "fminf" | "fmod" | "fmodf" | "frexp" | "gamma" | "hypot" | "ilogb" | "isfinite"
            | "isinf" | "isnan" | "isnormal" | "j0" | "j1" | "jn" | "ldexp" | "lgamma"
            | "llrint" | "llround" | "log" | "log10" | "log1p" | "log2" | "logb" | "logf"
            | "lrint" | "lround" | "modf" | "nan" | "nearbyint" | "nextafter" | "pow" | "powf"
            | "remainder" | "remquo" | "rint" | "round" | "roundf" | "scalbln" | "scalbn"
            | "signbit" | "sin" | "sinf" | "sinh" | "sqrt" | "sqrtf" | "tan" | "tanf" | "tanh"
            | "tgamma" | "trunc" | "truncf" | "y0" | "y1" | "yn"
        // <time.h>, <signal.h>, <setjmp.h>, <assert.h>
            | "asctime" | "assert" | "clock" | "ctime" | "difftime" | "gmtime" | "localtime"
            | "longjmp" | "mktime" | "raise" | "setjmp" | "signal" | "strftime" | "time"
        // POSIX and Windows names a game or a tool is likeliest to reach for
            | "accept" | "access" | "alarm" | "bind" | "chdir" | "close" | "connect" | "dup"
            | "execv" | "fork" | "getcwd" | "getpid" | "ioctl" | "kill" | "link" | "listen"
            | "lseek" | "mkdir" | "mmap" | "nanosleep" | "nice" | "open" | "pause" | "pipe"
            | "poll" | "read" | "recv" | "rmdir" | "select" | "send" | "shutdown" | "sleep"
            | "socket" | "stat" | "sync" | "truncate" | "unlink" | "usleep" | "wait" | "write"
    )
}

/// The two names a library's setup has when the manifest gives none: `engine_init` and
/// `engine_shutdown` for the module `engine`, `engine_render_init` for `engine::render`.
pub fn default_setup(module: &str) -> (String, String) {
    let base = module.replace("::", "_");
    (format!("{base}_init"), format!("{base}_shutdown"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_free_in_c_is_taken_and_others_say_why() {
        for ok in ["update", "MyLib_Init", "engine_update", "_x", "a1"] {
            assert_eq!(refused(ok), None, "{ok}");
        }
        for bad in
            ["", "1a", "a-b", "größe", "dz_init", "a__b", "_Big", "class", "int", "malloc", "main"]
        {
            assert!(refused(bad).is_some(), "{bad}");
        }
    }

    #[test]
    fn the_setup_is_named_after_the_module() {
        assert_eq!(default_setup("a::b"), ("a_b_init".to_owned(), "a_b_shutdown".to_owned()));
    }
}
