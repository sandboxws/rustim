//! Reading the Rust of a `rust` block: enough of it to tell how its last
//! statement ends.

/// A top-level token of Rust text, each bracketed group taken as one.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Atom<'a> {
    Word(&'a str),
    Punct(u8),
    /// A bracketed group, by its opening bracket.
    Group(u8),
    Lifetime,
    Literal,
}

use Atom::*;

fn word_char(c: u8) -> bool {
    c == b'_' || c.is_ascii_alphanumeric() || c >= 0x80
}

/// Where the char literal at `quote` ends, if one starts there: `'a'`,
/// `'\n'`, `'\u{e9}'`. A lifetime or a label starts with `'` too.
fn char_end(text: &str, quote: usize) -> Option<usize> {
    let rest = &text[quote + 1..];
    let mut chars = rest.char_indices();
    let (_, c) = chars.next()?;
    if c == '\\' {
        let (i, escaped) = chars.next()?;
        let from = i + escaped.len_utf8();
        return Some(quote + 1 + from + rest[from..].find('\'')? + 1);
    }
    match chars.next() {
        Some((i, '\'')) => Some(quote + 1 + i + 1),
        _ => None,
    }
}

/// The top-level tokens of Rust text and where each ends, or None when a
/// bracket, a string or a comment in it is not closed.
fn atoms(text: &str) -> Option<Vec<(Atom<'_>, usize)>> {
    let b = text.as_bytes();
    let string_end = |quote: usize, raw: bool, hashes: usize| crate::lexer::plain_string_end(b, quote, raw, hashes);
    let mut out = Vec::new();
    let mut depth = 0usize;
    let mut group = 0;
    let mut p = 0;
    while p < b.len() {
        let start = p;
        let atom = match b[p] {
            c if c.is_ascii_whitespace() => {
                p += 1;
                continue;
            }
            b'/' if b.get(p + 1) == Some(&b'/') => {
                p = text[p..].find('\n').map_or(b.len(), |i| p + i);
                continue;
            }
            // Block comments nest.
            b'/' if b.get(p + 1) == Some(&b'*') => {
                let mut open = 0usize;
                loop {
                    if b[p..].starts_with(b"/*") {
                        open += 1;
                        p += 2;
                    } else if b[p..].starts_with(b"*/") {
                        open -= 1;
                        p += 2;
                        if open == 0 {
                            break;
                        }
                    } else if p < b.len() {
                        p += 1;
                    } else {
                        return None;
                    }
                }
                continue;
            }
            b'"' => {
                p = string_end(p, false, 0)?;
                Literal
            }
            b'\'' => match char_end(text, p) {
                Some(end) => {
                    p = end;
                    Literal
                }
                None => {
                    p += 1;
                    while p < b.len() && word_char(b[p]) {
                        p += 1;
                    }
                    Lifetime
                }
            },
            b'(' | b'[' | b'{' => {
                if depth == 0 {
                    group = p;
                }
                depth += 1;
                p += 1;
                continue;
            }
            b')' | b']' | b'}' => {
                depth = depth.checked_sub(1)?;
                p += 1;
                Group(b[group])
            }
            c if c.is_ascii_digit() => {
                while p < b.len() && (word_char(b[p]) || (b[p] == b'.' && b.get(p + 1).is_some_and(u8::is_ascii_digit))) {
                    p += 1;
                }
                Literal
            }
            c if word_char(c) => {
                while p < b.len() && word_char(b[p]) {
                    p += 1;
                }
                let word = &text[start..p];
                let hashes = b[p..].iter().take_while(|&&c| c == b'#').count();
                match (word, b.get(p)) {
                    ("b" | "c", Some(b'"')) => {
                        p = string_end(p, false, 0)?;
                        Literal
                    }
                    ("b", Some(b'\'')) => {
                        p = char_end(text, p)?;
                        Literal
                    }
                    ("r" | "br" | "cr", Some(b'"' | b'#')) if b.get(p + hashes) == Some(&b'"') => {
                        p = string_end(p + hashes, true, hashes)?;
                        Literal
                    }
                    // `r#match` is a name, whatever word follows the `#`.
                    ("r", Some(b'#')) if hashes == 1 => {
                        p += 1;
                        while p < b.len() && word_char(b[p]) {
                            p += 1;
                        }
                        Word(&text[start..p])
                    }
                    _ => Word(word),
                }
            }
            c => {
                p += 1;
                Punct(c)
            }
        };
        if depth == 0 {
            out.push((atom, p));
        }
    }
    (depth == 0).then_some(out)
}

/// Where a `;` would end the last statement of Rust text, when that
/// statement is an expression without one, which Rust takes for the value
/// of the block it ends. None when the text ends in a `;` or an item, after
/// which a `;` is one too many, or does not read as Rust.
pub fn open_expression_end(text: &str) -> Option<usize> {
    let atoms = atoms(text)?;
    let mut start = 0;
    let mut last = None;
    while start < atoms.len() {
        let (end, item) = statement(&atoms, start);
        last = Some((end, item));
        start = end;
    }
    let (end, item) = last?;
    let (atom, at) = atoms[end - 1];
    (!item && atom != Punct(b';')).then_some(at)
}

/// Where the statement that starts at atom `i` ends, and whether it is an
/// item.
fn statement(a: &[(Atom, usize)], mut i: usize) -> (usize, bool) {
    let at = |k: usize| a.get(k).map(|x| x.0);
    let word = |k: usize| match at(k) {
        Some(Word(w)) => Some(w),
        _ => None,
    };
    // Past the first `;` from atom `k`, or past the first group in braces too.
    let past = |k: usize, braces: bool| {
        (k..a.len())
            .find(|&j| at(j) == Some(Punct(b';')) || (braces && at(j) == Some(Group(b'{'))))
            .map_or(a.len(), |j| j + 1)
    };
    // Attributes, `#[..]` and `#![..]`.
    loop {
        match (at(i), at(i + 1), at(i + 2)) {
            (Some(Punct(b'#')), Some(Group(b'[')), _) => i += 2,
            (Some(Punct(b'#')), Some(Punct(b'!')), Some(Group(b'['))) => i += 3,
            _ => break,
        }
    }
    if i == a.len() {
        return (i, true);
    }
    // An item: its visibility and qualifiers, then its keyword.
    let mut k = i;
    if word(k) == Some("pub") {
        k += 1;
        if at(k) == Some(Group(b'(')) {
            k += 1;
        }
    }
    loop {
        match word(k) {
            Some("unsafe" | "async" | "default" | "safe") if word(k + 1).is_some_and(|w| w != "move") => k += 1,
            Some("const") if matches!(word(k + 1), Some("fn" | "unsafe" | "async" | "extern")) => k += 1,
            Some("extern") if at(k + 1) == Some(Literal) && word(k + 2).is_some() => k += 2,
            _ => break,
        }
    }
    match (word(k), at(k + 1)) {
        (Some("fn" | "struct" | "enum" | "trait" | "impl" | "mod"), _)
        | (Some("union" | "auto"), Some(Word(_)))
        | (Some("extern"), Some(Group(b'{') | Literal)) => return (past(k, true), true),
        (Some("use" | "type" | "static"), _) | (Some("const"), Some(Word(_))) | (Some("extern"), Some(Word("crate"))) => {
            return (past(k, false), true);
        }
        (Some("macro_rules"), Some(Punct(b'!'))) => {
            return (if at(k + 3) == Some(Group(b'{')) { k + 4 } else { past(k, false) }, true);
        }
        _ => {}
    }
    // An expression that ends in a block ends the statement there, unless
    // `.` or `?` follows it.
    let mut k = i;
    if at(k) == Some(Lifetime) && at(k + 1) == Some(Punct(b':')) {
        k += 2;
    }
    let braces = |k: usize| (at(k) == Some(Group(b'{'))).then_some(k + 1);
    let next_braces = |k: usize| (k..a.len()).find(|&j| at(j) == Some(Group(b'{'))).map_or(a.len(), |j| j + 1);
    let block_end = match word(k) {
        None => braces(k),
        Some("unsafe" | "const" | "loop") => braces(k + 1),
        Some("async") => braces(if word(k + 1) == Some("move") { k + 2 } else { k + 1 }),
        Some("while" | "for" | "match") => Some(next_braces(k)),
        Some("if") => {
            let mut end = next_braces(k);
            while word(end) == Some("else") {
                end = if word(end + 1) == Some("if") { next_braces(end + 1) } else { end + 2 };
            }
            Some(end.min(a.len()))
        }
        // A macro called with braces: `m! { .. }`, `a::m! { .. }`.
        Some(_) => {
            let mut j = k + 1;
            while at(j) == Some(Punct(b':')) && at(j + 1) == Some(Punct(b':')) && word(j + 2).is_some() {
                j += 3;
            }
            (at(j) == Some(Punct(b'!'))).then(|| braces(j + 1)).flatten()
        }
    };
    let goes_on = |e: usize| at(e) == Some(Punct(b'?')) || (at(e) == Some(Punct(b'.')) && at(e + 1) != Some(Punct(b'.')));
    match block_end {
        Some(end) if !goes_on(end) => (end, false),
        _ => (past(i, false), false),
    }
}

#[cfg(test)]
mod tests {
    use super::open_expression_end;

    /// The text with `;` where it would go, or as it is.
    fn ended(text: &str) -> String {
        match open_expression_end(text) {
            Some(at) => format!("{};{}", &text[..at], &text[at..]),
            None => text.to_string(),
        }
    }

    #[test]
    fn an_expression_gets_its_semicolon() {
        assert_eq!(ended("unsafe { count() }"), "unsafe { count() };");
        assert_eq!(ended("let a = 1;\ncount(a) // last"), "let a = 1;\ncount(a); // last");
        assert_eq!(ended("for i in 0..2 {\n    f(i);\n}"), "for i in 0..2 {\n    f(i);\n};");
        assert_eq!(ended("if a { 1 } else if b { 2 } else { 3 }"), "if a { 1 } else if b { 2 } else { 3 };");
        assert_eq!(ended("'outer: loop { break 'outer 1 }"), "'outer: loop { break 'outer 1 };");
        assert_eq!(ended("async move { 1 }"), "async move { 1 };");
        assert_eq!(ended("tokio::select! { a => b }"), "tokio::select! { a => b };");
        assert_eq!(ended("unsafe { v }.len()"), "unsafe { v }.len();");
        assert_eq!(ended("x = match y { _ => '}' }"), "x = match y { _ => '}' };");
        assert_eq!(ended("f(\"a }\n  \", r#\"}\"#, b'{')"), "f(\"a }\n  \", r#\"}\"#, b'{');");
    }

    #[test]
    fn a_statement_or_an_item_is_left_as_it_is() {
        for text in [
            "f();",
            "let s = S { a: 1 };",
            "unsafe { f() };\n/* done } */",
            "fn helper() -> i32 { 1 }",
            "#[inline]\npub(crate) const unsafe fn helper() {}",
            "fn helper<T>()\nwhere\n    T: Clone,\n{\n}",
            "struct S { a: i32 }",
            "struct S(i32);",
            "impl S { fn f(&self) {} }",
            "unsafe extern \"C\" { fn abs(x: i32) -> i32; }",
            "extern crate alloc;",
            "use std::{fmt, io};",
            "const LIMIT: u8 = 1;",
            "macro_rules! square { ($x:expr) => { $x * $x }; }",
            "macro_rules! twice ( ($x:expr) => { 2 * $x } );",
            "#![allow(unused)]",
            "// only a comment",
            "",
            "f(",
        ] {
            assert_eq!(open_expression_end(text), None, "{text}");
        }
    }
}
