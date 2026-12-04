//! Comments in Rust source. The parser drops them, so they are collected
//! here and put back by the printer, by line.

pub struct Comment {
    /// One-based line the comment starts on, and the line it ends on.
    pub line: usize,
    pub end_line: usize,
    pub text: String,
    /// True when nothing but whitespace precedes it on its line.
    pub own_line: bool,
    /// Where it starts in the source.
    pub at: usize,
}

/// Every `//` and `/* */` comment that is not a doc comment.
pub fn scan(src: &str) -> Vec<Comment> {
    let b = src.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    let mut line = 1;
    let mut line_start = 0;
    while i < b.len() {
        match b[i] {
            b'\n' => {
                line += 1;
                i += 1;
                line_start = i;
            }
            b'/' if b.get(i + 1) == Some(&b'/') => {
                let end = src[i..].find('\n').map_or(b.len(), |n| i + n);
                let text = src[i..end].trim_end();
                let doc = (text.starts_with("///") && !text.starts_with("////")) || text.starts_with("//!");
                if !doc {
                    let own_line = src[line_start..i].trim().is_empty();
                    out.push(Comment { line, end_line: line, text: text.to_string(), own_line, at: i });
                }
                i = end;
            }
            b'/' if b.get(i + 1) == Some(&b'*') => {
                let start = i;
                let start_line = line;
                let own_line = src[line_start..i].trim().is_empty();
                let mut depth = 0usize;
                while i < b.len() {
                    if b[i] == b'/' && b.get(i + 1) == Some(&b'*') {
                        depth += 1;
                        i += 2;
                    } else if b[i] == b'*' && b.get(i + 1) == Some(&b'/') {
                        depth -= 1;
                        i += 2;
                        if depth == 0 {
                            break;
                        }
                    } else {
                        if b[i] == b'\n' {
                            line += 1;
                            line_start = i + 1;
                        }
                        i += 1;
                    }
                }
                let text = &src[start..i];
                let doc = (text.starts_with("/**") && !text.starts_with("/***") && text != "/**/") || text.starts_with("/*!");
                if !doc {
                    out.push(Comment { line: start_line, end_line: line, text: text.to_string(), own_line, at: start });
                }
            }
            b'"' => i = skip_string(b, i, &mut line, &mut line_start),
            b'r' | b'b' | b'c' if raw_string_at(b, i).is_some() => {
                let (open, hashes) = raw_string_at(b, i).unwrap();
                i = open + 1;
                // Ends at a quote followed by the same number of hashes.
                while i < b.len() {
                    if b[i] == b'\n' {
                        line += 1;
                        line_start = i + 1;
                    }
                    if b[i] == b'"' && b[i + 1..].iter().take(hashes).filter(|c| **c == b'#').count() == hashes {
                        i += 1 + hashes;
                        break;
                    }
                    i += 1;
                }
            }
            b'\'' => {
                // A character literal, or a lifetime.
                if b.get(i + 1) == Some(&b'\\') {
                    i += 2;
                    while i < b.len() && b[i] != b'\'' {
                        i += 1;
                    }
                    i += 1;
                } else {
                    let ch = src[i + 1..].chars().next().map_or(1, char::len_utf8);
                    i += if b.get(i + 1 + ch) == Some(&b'\'') { 2 + ch } else { 1 };
                }
            }
            _ => i += 1,
        }
    }
    out
}

fn skip_string(b: &[u8], mut i: usize, line: &mut usize, line_start: &mut usize) -> usize {
    i += 1;
    while i < b.len() {
        match b[i] {
            b'\\' => {
                if b.get(i + 1) == Some(&b'\n') {
                    *line += 1;
                    *line_start = i + 2;
                }
                i += 2;
            }
            b'"' => return i + 1,
            b'\n' => {
                *line += 1;
                i += 1;
                *line_start = i;
            }
            _ => i += 1,
        }
    }
    i
}

/// At `r"`, `r#"`, `br"`, `cr#"` and so on: the position of the opening
/// quote and the number of hashes.
fn raw_string_at(b: &[u8], i: usize) -> Option<(usize, usize)> {
    // Not the tail of an identifier such as `for"`.
    if i > 0 && (b[i - 1].is_ascii_alphanumeric() || b[i - 1] == b'_') {
        return None;
    }
    let mut j = i;
    if matches!(b[j], b'b' | b'c') {
        j += 1;
    }
    if b.get(j) != Some(&b'r') {
        return None;
    }
    j += 1;
    let hashes = b[j..].iter().take_while(|c| **c == b'#').count();
    (b.get(j + hashes) == Some(&b'"')).then_some((j + hashes, hashes))
}
