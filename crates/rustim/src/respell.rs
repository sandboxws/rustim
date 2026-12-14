//! Rewrites Rust snippets in Rustim spelling.
//!
//! rustc and rust-analyzer describe a program in Rust syntax: a message says
//! `` expected `Option<&'a str>` `` about code that was written `&a str?`.
//! This module turns such snippets back into what the author wrote.
//!
//! The snippets are fragments (a type, a path, half an expression), so this
//! is not a parser. It reads tokens, pairs up brackets, works out which `<`
//! and `>` are generics, and rewrites what it recognizes. Anything it does
//! not recognize is copied as it is.

use crate::resolve::BUILTINS;

#[derive(Clone, Debug, PartialEq)]
enum Tok {
    Ident(String),
    /// A lifetime or loop label, without its quote.
    Lifetime(String),
    /// A string, character or number, copied as written.
    Lit(String),
    Punct(String),
    Space(String),
    /// Bracketed tokens. The character is the opening bracket; `<` marks
    /// generic arguments.
    Group(char, Vec<Tok>),
}

use Tok::*;

fn is_punct(tok: Option<&Tok>, text: &str) -> bool {
    matches!(tok, Some(Punct(p)) if p == text)
}

fn is_ident(tok: Option<&Tok>, text: &str) -> bool {
    matches!(tok, Some(Ident(n)) if n == text)
}

const PUNCTS: &[&str] =
    &["..=", "...", "::", "->", "=>", "&&", "||", "==", "!=", "<=", ">=", "..", "+=", "-=", "*=", "/="];

fn lex(src: &str) -> Vec<Tok> {
    let chars: Vec<char> = src.chars().collect();
    let text = |from: usize, to: usize| chars[from..to].iter().collect::<String>();
    let is_word = |c: char| c.is_alphanumeric() || c == '_';
    let mut toks = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        let start = i;
        if c.is_whitespace() {
            while i < chars.len() && chars[i].is_whitespace() {
                i += 1;
            }
            toks.push(Space(text(start, i)));
        } else if c.is_ascii_digit() {
            while i < chars.len() && (is_word(chars[i]) || (chars[i] == '.' && chars.get(i + 1).is_some_and(|d| d.is_ascii_digit()))) {
                i += 1;
            }
            toks.push(Lit(text(start, i)));
        } else if is_word(c) {
            while i < chars.len() && is_word(chars[i]) {
                i += 1;
            }
            // A string with a prefix (`b"..."`, `r#"..."#`) is one literal.
            let prefixed = matches!(text(start, i).as_str(), "b" | "r" | "br" | "c" | "cr")
                && matches!(chars.get(i), Some('"') | Some('#'));
            if prefixed && let Some(end) = string_end(&chars, i) {
                i = end;
                toks.push(Lit(text(start, i)));
            } else {
                toks.push(Ident(text(start, i)));
            }
        } else if c == '"' {
            i = string_end(&chars, i).unwrap_or(chars.len());
            toks.push(Lit(text(start, i)));
        } else if c == '\'' {
            // 'x' and '\n' are characters; 'name is a lifetime or a label.
            let escaped = chars.get(i + 1) == Some(&'\\');
            let closes = |at: usize| chars.get(at) == Some(&'\'');
            if escaped {
                i += 2;
                while i < chars.len() && chars[i] != '\'' {
                    i += 1;
                }
                i = (i + 1).min(chars.len());
                toks.push(Lit(text(start, i)));
            } else if closes(i + 2) {
                i += 3;
                toks.push(Lit(text(start, i)));
            } else if chars.get(i + 1).is_some_and(|n| n.is_alphabetic() || *n == '_') {
                i += 1;
                while i < chars.len() && is_word(chars[i]) {
                    i += 1;
                }
                toks.push(Lifetime(text(start + 1, i)));
            } else {
                // `'1`, which rustc uses for a lifetime without a name.
                i += 1;
                toks.push(Punct("'".into()));
            }
        } else {
            let rest: String = chars[i..chars.len().min(i + 3)].iter().collect();
            let punct = PUNCTS.iter().find(|p| rest.starts_with(**p)).map(|p| p.to_string()).unwrap_or_else(|| c.to_string());
            i += punct.chars().count();
            toks.push(Punct(punct));
        }
    }
    toks
}

/// The index after the string literal that starts at `at` (at its quote or
/// at the `#`s of a raw string).
fn string_end(chars: &[char], at: usize) -> Option<usize> {
    let mut i = at;
    let mut hashes = 0;
    while chars.get(i) == Some(&'#') {
        hashes += 1;
        i += 1;
    }
    if chars.get(i) != Some(&'"') {
        return None;
    }
    let raw = hashes > 0 || (at > 0 && chars[at - 1] == 'r');
    i += 1;
    while i < chars.len() {
        match chars[i] {
            '\\' if !raw => i += 1,
            '"' if chars[i + 1..].iter().take(hashes).filter(|c| **c == '#').count() == hashes => return Some(i + 1 + hashes),
            _ => {}
        }
        i += 1;
    }
    Some(chars.len())
}

/// Pair up `()`, `[]` and `{}`. A bracket without a partner stays a plain token.
fn nest(flat: Vec<Tok>) -> Vec<Tok> {
    let mut stack: Vec<(char, Vec<Tok>)> = vec![(' ', Vec::new())];
    for tok in flat {
        let bracket = match &tok {
            Punct(p) if p.len() == 1 => p.chars().next(),
            _ => None,
        };
        match bracket {
            Some(open @ ('(' | '[' | '{')) => stack.push((open, Vec::new())),
            Some(close @ (')' | ']' | '}')) => {
                let wanted = match close {
                    ')' => '(',
                    ']' => '[',
                    _ => '{',
                };
                if stack.len() > 1 && stack.last().unwrap().0 == wanted {
                    let (open, inner) = stack.pop().unwrap();
                    stack.last_mut().unwrap().1.push(Group(open, inner));
                } else {
                    stack.last_mut().unwrap().1.push(tok);
                }
            }
            _ => stack.last_mut().unwrap().1.push(tok),
        }
    }
    // Brackets that were opened and never closed.
    while stack.len() > 1 {
        let (open, inner) = stack.pop().unwrap();
        let parent = &mut stack.last_mut().unwrap().1;
        parent.push(Punct(open.to_string()));
        parent.extend(inner);
    }
    stack.pop().unwrap().1
}

/// Find the `<...>` that are generic arguments and make them groups.
///
/// A `<` starts generics when it touches the name before it (`Vec<u8>`,
/// `parse::<i32>`), or when it opens a qualified path (`<T as Iterator>::Item`).
/// A comparison is written with spaces around it and is left alone.
fn angles(seq: Vec<Tok>) -> Vec<Tok> {
    let seq: Vec<Tok> = seq
        .into_iter()
        .map(|t| match t {
            Group(open, inner) => Group(open, angles(inner)),
            other => other,
        })
        .collect();
    let mut out: Vec<Tok> = Vec::new();
    let mut i = 0;
    while i < seq.len() {
        if is_punct(seq.get(i), "<")
            && let Some(close) = matching_angle(&seq, i)
        {
            let after_name = matches!(out.last(), Some(Ident(_))) || is_punct(out.last(), "::");
            let qualified = !matches!(out.last(), Some(Ident(_) | Lit(_) | Group(..))) && is_punct(seq.get(close + 1), "::");
            // A generic parameter list on its own, as rustc suggests one: `<'a>`.
            let alone = out.iter().all(|t| matches!(t, Space(_))) && seq[close + 1..].iter().all(|t| matches!(t, Space(_)));
            if after_name || qualified || alone {
                out.push(Group('<', angles(seq[i + 1..close].to_vec())));
                i = close + 1;
                continue;
            }
        }
        out.push(seq[i].clone());
        i += 1;
    }
    out
}

fn matching_angle(seq: &[Tok], open: usize) -> Option<usize> {
    let mut depth = 0;
    for (j, tok) in seq.iter().enumerate().skip(open) {
        if is_punct(Some(tok), "<") {
            depth += 1;
        } else if is_punct(Some(tok), ">") {
            depth -= 1;
            if depth == 0 {
                return Some(j);
            }
        }
    }
    None
}

/// The tokens as they were written.
fn raw(seq: &[Tok]) -> String {
    let mut out = String::new();
    for tok in seq {
        match tok {
            Ident(s) | Lit(s) | Punct(s) | Space(s) => out.push_str(s),
            Lifetime(s) => {
                out.push('\'');
                out.push_str(s);
            }
            Group(open, inner) => {
                out.push(*open);
                out.push_str(&raw(inner));
                out.push(match open {
                    '(' => ')',
                    '[' => ']',
                    '{' => '}',
                    _ => '>',
                });
            }
        }
    }
    out
}

/// The index of the next token at or after `i` that is not white space.
fn skip_space(seq: &[Tok], mut i: usize) -> usize {
    while matches!(seq.get(i), Some(Space(_))) {
        i += 1;
    }
    i
}

fn split_commas(seq: &[Tok]) -> Vec<&[Tok]> {
    let mut parts = Vec::new();
    let mut start = 0;
    for (i, tok) in seq.iter().enumerate() {
        if is_punct(Some(tok), ",") {
            parts.push(&seq[start..i]);
            start = i + 1;
        }
    }
    if seq[start..].iter().any(|t| !matches!(t, Space(_))) {
        parts.push(&seq[start..]);
    }
    parts
}

fn trimmed(seq: &[Tok]) -> &[Tok] {
    let start = skip_space(seq, 0);
    let mut end = seq.len();
    while end > start && matches!(seq[end - 1], Space(_)) {
        end -= 1;
    }
    &seq[start..end]
}

/// Whether a type has to be put in parentheses before `?` or `!` is added
/// to it: `Option<dyn A + B>` is `(dyn A + B)?`.
fn is_loose(ty: &[Tok]) -> bool {
    let ty = trimmed(ty);
    let leads = matches!(ty.first(), Some(Ident(k)) if matches!(k.as_str(), "dyn" | "impl" | "fn" | "for" | "unsafe" | "extern"));
    leads || ty.iter().any(|t| matches!(t, Punct(p) if p == "+" || p == "->"))
}

/// Whether a type is `Result<A, B>`, which is spelled `A ! B`.
fn is_result(ty: &[Tok]) -> bool {
    let ty = trimmed(ty);
    let ty = if std_prefix(ty, 0, "result", "Result") { &ty[4..] } else { ty };
    matches!(ty, [Ident(name), Group('<', args)] if name == "Result" && split_commas(args).len() == 2)
}

/// Whether `seq[i..]` starts `std::option::Option<` (or the `core` form).
fn std_prefix(seq: &[Tok], i: usize, module: &str, name: &str) -> bool {
    matches!(seq.get(i), Some(Ident(root)) if root == "std" || root == "core")
        && is_punct(seq.get(i + 1), "::")
        && is_ident(seq.get(i + 2), module)
        && is_punct(seq.get(i + 3), "::")
        && is_ident(seq.get(i + 4), name)
        && matches!(seq.get(i + 5), Some(Group('<', _)))
}

/// Something a binary operator can follow.
fn is_operand(tok: Option<&Tok>) -> bool {
    match tok {
        Some(Ident(name)) => !matches!(name.as_str(), "return" | "move" | "in" | "if" | "match" | "else" | "mut" | "while" | "let"),
        // A lifetime ends no operand: after one, `&&` is two references.
        Some(Lit(_) | Group(..)) => true,
        Some(Punct(p)) => p == "?",
        _ => false,
    }
}

/// A lifetime in Rustim: without its apostrophe, except `'_`, which keeps it.
fn lifetime_text(name: &str) -> String {
    if name == "_" { "'_".to_string() } else { name.to_string() }
}

/// The index of the token before `at` that is not white space.
fn before(seq: &[Tok], at: usize) -> Option<usize> {
    (0..at).rev().find(|&j| !matches!(seq[j], Space(_)))
}

/// Whether the type at `seq[at]` is what a function pointer returns:
/// `fn(u8) -> T`. Rustim reads `fn(u8) -> T ! E` as a `Result` of the
/// pointer, so a `Result` there is put in parentheses.
fn returned_by_fn_pointer(seq: &[Tok], at: usize) -> bool {
    let Some(arrow) = before(seq, at).filter(|&j| is_punct(seq.get(j), "->")) else { return false };
    let Some(params) = before(seq, arrow).filter(|&j| matches!(seq.get(j), Some(Group('(', _)))) else { return false };
    before(seq, params).is_some_and(|j| is_ident(seq.get(j), "fn"))
}

/// Whether a `|` after `prev` begins a closure rather than an or-pattern.
fn starts_closure(prev: Option<&Tok>) -> bool {
    match prev {
        None => true,
        Some(Ident(name)) => matches!(name.as_str(), "move" | "return" | "async"),
        // The `|` that ends a closure's parameters: `|x| |y| x + y`.
        Some(Punct(p)) => matches!(p.as_str(), "," | "=" | "=>" | "|"),
        _ => false,
    }
}

struct Writer {
    out: String,
}

impl Writer {
    /// Write `seq`. `top` marks the outermost level, where a closing `;`
    /// is dropped. `receiver` marks the parameters of a function, where
    /// `&self` becomes `self`.
    fn seq(&mut self, seq: &[Tok], top: bool, receiver: bool) {
        let mut i = if receiver { self.receiver(seq) } else { 0 };
        let mut prev: Option<&Tok> = None;
        // Set after `fn`: the next parenthesized group is its parameters.
        let mut params_next = false;
        let mut in_fn = false;
        // `fn name(...)`, rather than rustc's `fn(u8) -> u8 {name}`, the
        // type of a function, whose braces hold its name and are no body.
        let mut fn_named = false;
        while i < seq.len() {
            let tok = &seq[i];
            let mut used = 1;
            match tok {
                Space(s) => {
                    self.out.push_str(s);
                    i += 1;
                    continue;
                }
                Lifetime(name) => self.out.push_str(&lifetime_text(name)),
                Lit(s) => self.out.push_str(s),
                Ident(name) => {
                    if name == "fn" {
                        in_fn = true;
                        fn_named = matches!(seq.get(skip_space(seq, i + 1)), Some(Ident(_)));
                    }
                    used = self.ident(seq, i, name, prev, &mut params_next);
                }
                Punct(p) => used = self.punct(seq, i, p, prev, top),
                Group(open, inner) => match open {
                    // Generic arguments touch the name before them; after
                    // a space (`&mut <T as Trait>::Name`) the group is a
                    // qualified path, which `angles` found.
                    '<' if matches!(prev, Some(Ident(_))) && !matches!(seq.get(i.wrapping_sub(1)), Some(Space(_)))
                        || is_punct(prev, "::")
                        || seq.len() == 1 =>
                    {
                        self.wrapped('[', inner, ']', false)
                    }
                    // `<T as Trait>::Name` is `(T as Trait).Name`, and
                    // `<[u8]>::len` is `([u8])::len`: after the
                    // parentheses `.` is a path only when `T` is a name.
                    '<' => {
                        self.wrapped('(', inner, ')', false);
                        if is_punct(seq.get(i + 1), "::") && !matches!(seq.get(i + 2), Some(Group('<', _))) {
                            let ty = inner.iter().position(|t| is_ident(Some(t), "as")).map_or(&inner[..], |at| &inner[..at]);
                            self.out.push_str(if matches!(trimmed(ty), [Ident(_)]) { "." } else { "::" });
                            used = 2;
                        }
                    }
                    '(' => {
                        self.wrapped('(', inner, ')', params_next);
                        params_next = false;
                    }
                    '[' => self.wrapped('[', inner, ']', false),
                    // `fn f() { body }` on one line is `fn f() = body`.
                    _ if in_fn && fn_named && skip_space(seq, i + 1) >= seq.len() && !raw(inner).contains('\n') => {
                        let body = self.sub(inner);
                        if !body.is_empty() {
                            self.out.push_str(&format!("= {body}"));
                        }
                    }
                    _ => self.wrapped('{', inner, '}', false),
                },
            }
            prev = Some(&seq[i + used - 1]);
            i += used;
        }
    }

    fn wrapped(&mut self, open: char, inner: &[Tok], close: char, receiver: bool) {
        self.out.push(open);
        self.seq(inner, false, receiver);
        self.out.push(close);
    }

    fn sub(&self, seq: &[Tok]) -> String {
        let mut w = Writer { out: String::new() };
        w.seq(trimmed(seq), false, false);
        w.out
    }

    /// The receiver of a method: `&self` is `self`, `&mut self` is
    /// `mut self`, and `self` by value is `own self`. Returns how many
    /// tokens were used.
    fn receiver(&mut self, seq: &[Tok]) -> usize {
        let mut i = skip_space(seq, 0);
        let start = i;
        let by_ref = is_punct(seq.get(i), "&");
        if by_ref {
            i = skip_space(seq, i + 1);
        }
        let lifetime = match seq.get(i) {
            Some(Lifetime(name)) if by_ref => {
                i = skip_space(seq, i + 1);
                Some(name.clone())
            }
            _ => None,
        };
        let mutable = is_ident(seq.get(i), "mut");
        if mutable {
            i = skip_space(seq, i + 1);
        }
        let end = skip_space(seq, i + 1);
        if !is_ident(seq.get(i), "self") || !(end >= seq.len() || is_punct(seq.get(end), ",")) {
            return 0;
        }
        self.out.push_str(&raw(&seq[..start]));
        self.out.push_str(&match (by_ref, mutable, lifetime) {
            (true, false, None) => "self".to_string(),
            (true, true, None) => "mut self".to_string(),
            (true, false, Some(l)) => format!("self: &{} Self", lifetime_text(&l)),
            (true, true, Some(l)) => format!("self: &{} mut Self", lifetime_text(&l)),
            (false, false, _) => "own self".to_string(),
            (false, true, _) => "own mut self".to_string(),
        });
        i + 1
    }

    fn ident(&mut self, seq: &[Tok], i: usize, name: &str, prev: Option<&Tok>, params_next: &mut bool) -> usize {
        let in_path = is_punct(prev, "::");
        // `std::option::Option<T>` is the same `Option`.
        for (module, ty) in [("option", "Option"), ("result", "Result")] {
            if !in_path && std_prefix(seq, i, module, ty) {
                return 4 + self.sugar(seq, i, i + 4, ty, prev);
            }
        }
        if !in_path && (name == "Option" || name == "Result") && matches!(seq.get(i + 1), Some(Group('<', _))) {
            return self.sugar(seq, i, i, name, prev);
        }
        // `name!(...)`: the built-in macros are called without the `!`.
        if is_punct(seq.get(i + 1), "!") && !matches!(seq.get(i + 2), Some(Ident(_) | Lit(_))) {
            let builtin = BUILTINS.contains(&name) || name == "matches";
            self.out.push_str(name);
            if !builtin {
                self.out.push('!');
            }
            return match seq.get(i + 2) {
                Some(Group('[', inner)) if builtin => {
                    self.wrapped('(', inner, ')', false);
                    3
                }
                Some(Group(open @ ('(' | '['), inner)) => {
                    self.wrapped(*open, inner, if *open == '(' { ')' } else { ']' }, false);
                    3
                }
                // The body of any other macro is its own business.
                Some(group @ Group('{', _)) => {
                    self.out.push_str(&raw(std::slice::from_ref(group)));
                    3
                }
                _ => 2,
            };
        }
        if name == "fn" {
            *params_next = true;
        }
        self.out.push_str(name);
        1
    }

    /// `Option<T>` as `T?`, and `Result<T, E>` as `T ! E`. The type starts at
    /// `seq[start]`, `seq[i]` is the name and `seq[i + 1]` its arguments.
    /// Returns how many tokens were used.
    fn sugar(&mut self, seq: &[Tok], start: usize, i: usize, name: &str, prev: Option<&Tok>) -> usize {
        let Some(Group('<', args)) = seq.get(i + 1) else { unreachable!("checked by the caller") };
        let parts = split_commas(args);
        let side = |part: &[Tok]| {
            let text = self.sub(part);
            if is_loose(part) || is_result(part) { format!("({text})") } else { text }
        };
        let text = match (name, parts.as_slice()) {
            ("Option", [inner]) => format!("{}?", side(inner)),
            ("Result", [ok, err]) => format!("{} ! {}", side(ok), side(err)),
            // An alias with other arguments, such as `io::Result<T>`.
            _ => {
                self.out.push_str(name);
                self.wrapped('[', args, ']', false);
                return 2;
            }
        };
        // `&` and `*` bind tighter than `?` and `!`, and so does what follows.
        // Two `&` are one token: `&&Option<u8>` is `&&(u8?)`.
        let after = seq.get(skip_space(seq, i + 2));
        let tight_before = match prev {
            Some(Punct(p)) => p == "&" || p == "&&" || p == "*",
            Some(Ident(k)) => matches!(k.as_str(), "mut" | "const" | "dyn" | "impl"),
            Some(Lifetime(_)) => true,
            _ => false,
        };
        let tight_after = matches!(after, Some(Punct(p)) if matches!(p.as_str(), "::" | "." | ":" | "+" | "?"))
            || is_ident(after, "as");
        let fn_return = name == "Result" && returned_by_fn_pointer(seq, start);
        if tight_before || tight_after || fn_return || (name == "Result" && is_punct(after, "!")) {
            self.out.push_str(&format!("({text})"));
        } else {
            self.out.push_str(&text);
        }
        2
    }

    fn punct(&mut self, seq: &[Tok], i: usize, p: &str, prev: Option<&Tok>, top: bool) -> usize {
        let next = seq.get(i + 1);
        match p {
            // `parse::<i32>()` is `parse[i32]()`.
            "::" if matches!(next, Some(Group('<', _))) => {}
            // A path from the root: `::std::mem::swap` is `::std.mem.swap`.
            "::" if !matches!(prev, Some(Ident(_) | Group(..) | Lifetime(_))) && !is_punct(prev, ">") => self.out.push_str("::"),
            "::" => self.out.push('.'),
            // `use crate::...`, the rest of a path: `.` and three dots would
            // read as four.
            "..." if is_punct(prev, "::") => self.out.push('…'),
            // `#[derive(Debug)]` is `@derive(Debug)`.
            "#" => {
                let inner = is_punct(next, "!");
                let at = i + 1 + inner as usize;
                if let Some(Group('[', body)) = seq.get(at) {
                    self.out.push_str(if inner { "@!" } else { "@" });
                    let name_end = body.iter().position(|t| !matches!(t, Ident(_)) && !is_punct(Some(t), "::")).unwrap_or(body.len());
                    self.out.push_str(&raw(&body[..name_end]).replace("::", "."));
                    self.out.push_str(&raw(&body[name_end..]));
                    return at + 1 - i;
                }
                self.out.push('#');
            }
            "&&" if is_operand(prev) => self.out.push_str("and"),
            "||" if is_operand(prev) => self.out.push_str("or"),
            "||" if starts_closure(prev) => return 1 + self.closure(seq, i + 1, &[]),
            "|" if starts_closure(prev) => {
                let close = (i + 1..seq.len()).find(|&j| is_punct(seq.get(j), "|"));
                match close {
                    Some(close) => return close + 1 - i + self.closure(seq, close + 1, &seq[i + 1..close]),
                    None => self.out.push('|'),
                }
            }
            // A prefix `!` is `not`. On its own it is the never type.
            "!" if (matches!(next, Some(Ident(_) | Group(..) | Lit(_))) || matches!(next, Some(Punct(q)) if matches!(q.as_str(), "!" | "*" | "-" | "&")))
                && !is_operand(prev) =>
            {
                self.out.push_str("not ")
            }
            // The arrow of a match arm.
            "=>" => self.out.push_str("->"),
            ";" if top && skip_space(seq, i + 1) >= seq.len() => {}
            other => self.out.push_str(other),
        }
        1
    }

    /// A closure whose parameters were `params` and whose remaining tokens
    /// start at `seq[i]`: `|a, b| a + b` is `(a, b) => a + b`. Returns how
    /// many tokens after the parameters were used.
    fn closure(&mut self, seq: &[Tok], i: usize, params: &[Tok]) -> usize {
        let params = trimmed(params);
        match params {
            [Ident(name)] => self.out.push_str(name),
            _ => {
                self.out.push('(');
                self.seq(params, false, false);
                self.out.push(')');
            }
        }
        // `|x| -> T { body }`: Rustim puts the type before the arrow.
        let arrow = skip_space(seq, i);
        if is_punct(seq.get(arrow), "->")
            && let Some(body) = (arrow..seq.len()).find(|&j| matches!(seq.get(j), Some(Group('{', _))))
            && let Some(Group('{', inner)) = seq.get(body)
        {
            let ty = self.sub(&seq[arrow + 1..body]);
            let inner = self.sub(inner);
            self.out.push_str(&format!(" -> {ty} => {inner}"));
            return body + 1 - i;
        }
        self.out.push_str(" =>");
        0
    }
}

/// Turn declarations laid out with braces into indented ones, as far as
/// that can be done line by line: an opening brace at the end of a line and
/// a closing brace on its own line go away, as do the `,` and `;` that end
/// lines, and four spaces of indentation become two.
fn indent_layout(text: &str) -> String {
    if !text.contains('\n') {
        return text.to_string();
    }
    let mut lines = Vec::new();
    for line in text.lines() {
        let body = line.trim_start();
        let depth = (line.len() - body.len()) / 4;
        let mut body = body.trim_end();
        if matches!(body, "}" | "}," | "};") {
            continue;
        }
        if let Some(rest) = body.strip_suffix('{') {
            body = rest.trim_end();
        } else if let Some(rest) = body.strip_suffix(',').or_else(|| body.strip_suffix(';')) {
            body = rest;
        }
        lines.push(format!("{}{body}", "  ".repeat(depth)));
    }
    lines.join("\n")
}

/// How deeply code may be bracketed and still be respelled. Past it the code
/// is left as it is, as is everything else that is not recognized: the
/// respeller works on a tree, and a deep one would take more stack than a
/// thread of the language server has.
const DEEPEST: usize = 64;

fn too_deep(text: &str) -> bool {
    let (mut depth, mut deepest) = (0usize, 0usize);
    for c in text.chars() {
        match c {
            '(' | '[' | '{' | '<' => depth += 1,
            ')' | ']' | '}' | '>' => depth = depth.saturating_sub(1),
            _ => {}
        }
        deepest = deepest.max(depth);
    }
    deepest > DEEPEST
}

/// Respell one piece of Rust code: a type, a path, a signature, an expression.
pub fn code(rust: &str) -> String {
    match rust.trim() {
        // On their own these are receivers, which Rustim writes without `&`.
        "&self" => return rust.replace("&self", "self"),
        "&mut self" => return rust.replace("&mut self", "mut self"),
        _ => {}
    }
    if too_deep(rust) {
        return rust.to_string();
    }
    let tokens = angles(nest(lex(rust)));
    let mut writer = Writer { out: String::new() };
    writer.seq(&tokens, true, false);
    indent_layout(&writer.out)
}

/// Whether a text without backticks is a piece of code rather than a
/// sentence. rustc labels some things with a bare type: `Option<i32>`.
fn is_bare_code(text: &str) -> bool {
    if too_deep(text) {
        return false;
    }
    let tokens = angles(nest(lex(text)));
    let marked = tokens.iter().any(|t| matches!(t, Group('<', _)) || is_punct(Some(t), "::"));
    // Two words in a row make a sentence, unless the first is a keyword
    // that types are written with.
    let words: Vec<&Tok> = tokens.iter().filter(|t| !matches!(t, Space(_))).collect();
    let sentence = words.windows(2).any(|pair| {
        matches!(pair, [Ident(first), Ident(_)] if !matches!(first.as_str(), "mut" | "dyn" | "impl" | "const" | "as" | "for" | "unsafe" | "extern" | "fn"))
    });
    marked && !sentence
}

/// A suggested edit from rustc as one line of Rustim: the text it wants
/// inserted, without the separators and line breaks that surround it in Rust.
pub fn suggestion(rust: &str) -> String {
    let one_line = rust.split_whitespace().collect::<Vec<_>>().join(" ");
    code(one_line.trim_start_matches(',').trim_end_matches(',').trim())
}

/// Advice from rustc about punctuation that Rustim does not have, and what
/// it means for Rustim code.
const ADVICE: &[(&str, &str)] = &[
    (
        "remove this semicolon to return this value",
        "make this the last line of its block to return its value",
    ),
    (
        "consider removing this semicolon",
        "this value is thrown away; make it the last line of its block to use it",
    ),
    ("consider using a semicolon here", "the value of this expression is not used"),
    ("add `;` here", "end the statement here"),
    ("try placing this code inside a block", "put this code in an indented block"),
];

/// Respell the code quoted in a message from rustc. Code is what stands
/// between backticks; the words around it are left alone.
pub fn message(text: &str) -> String {
    if !text.contains('`') && is_bare_code(text) {
        return code(text);
    }
    let mut reworded = text.to_string();
    for (rust, rustim) in ADVICE {
        reworded = reworded.replace(rust, rustim);
    }
    let text = reworded.as_str();
    let mut out = String::new();
    let mut rest = text;
    while let Some(open) = rest.find('`') {
        let after = &rest[open + 1..];
        let Some(len) = after.find('`').filter(|len| !after[..*len].contains('\n')) else { break };
        out.push_str(&rest[..=open]);
        out.push_str(&code(&after[..len]));
        out.push('`');
        rest = &after[len + 1..];
    }
    out.push_str(rest);
    // A quoted `;` has no Rustim spelling and leaves an empty quote behind.
    out.replace(": ``", "").replace(" ``", "")
}

/// Respell the Rust in rust-analyzer's hover text: the fenced `rust` blocks
/// and the inline code that describe the thing hovered over.
///
/// Below those, after a `---` line, comes the thing's documentation. That
/// is its author's own writing, examples included, and is not touched.
pub fn markdown(text: &str) -> String {
    let mut out: Vec<String> = Vec::new();
    let mut block: Option<Vec<&str>> = None;
    let mut other_fence = false;
    let mut docs = false;
    for line in text.split('\n') {
        if docs || (block.is_none() && !other_fence && line.trim() == "---") {
            docs = true;
            out.push(line.to_string());
            continue;
        }
        let fence = line.trim_start().starts_with("```");
        match &mut block {
            Some(lines) if fence => {
                out.push(code(&lines.join("\n")));
                out.push(line.to_string());
                block = None;
            }
            Some(lines) => lines.push(line),
            None if fence && !other_fence && line.trim() == "```rust" => {
                out.push(line.replace("```rust", "```rustim"));
                block = Some(Vec::new());
            }
            None if fence => {
                other_fence = !other_fence;
                out.push(line.to_string());
            }
            None if other_fence => out.push(line.to_string()),
            None => out.push(message(line)),
        }
    }
    // A block that was never closed is passed through.
    if let Some(lines) = block {
        out.extend(lines.iter().map(|l| l.to_string()));
    }
    out.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each of these was respelled into something that means another thing
    /// in Rustim, or is no Rustim at all.
    #[test]
    fn spellings_that_keep_their_meaning() {
        let cases = [
            // `fn() -> u8 ! E` is a `Result` of the pointer.
            ("fn() -> Result<u8, E>", "fn() -> (u8 ! E)"),
            ("Vec<unsafe fn(u8) -> Result<u8, E>>", "Vec[unsafe fn(u8) -> (u8 ! E)]"),
            ("fn parse(s: &str) -> Result<u8, E>", "fn parse(s: &str) -> u8 ! E"),
            ("Box<dyn Fn() -> Result<u8, E>>", "Box[dyn Fn() -> u8 ! E]"),
            ("fn() -> Option<u8>", "fn() -> u8?"),
            // rustc's type of a function names it in braces: no body.
            ("fn(&str) -> Result<u8, E> {parse}", "fn(&str) -> (u8 ! E) {parse}"),
            ("fn(u8) -> u8 {std::convert::identity::<u8>}", "fn(u8) -> u8 {std.convert.identity[u8]}"),
            ("fn double(n: u8) -> u8 { n * 2 }", "fn double(n: u8) -> u8 = n * 2"),
            // `'_` keeps its apostrophe.
            ("&'_ str", "&'_ str"),
            ("Formatter<'_>", "Formatter['_]"),
            ("Box<dyn Iterator<Item = u8> + '_>", "Box[dyn Iterator[Item = u8] + '_]"),
            // A path from the root keeps its `::`.
            ("::std::mem::swap", "::std.mem.swap"),
            ("&::core::fmt::Arguments<'_>", "&::core.fmt.Arguments['_]"),
            // After `(T)`, `.` is a path only when `T` is a name.
            ("<[u8]>::len(x)", "([u8])::len(x)"),
            ("<Vec<u8> as Default>::default()", "(Vec[u8] as Default)::default()"),
            ("<T as Trait>::Item", "(T as Trait).Item"),
            // After a word that is no name, `<` opens a qualified path.
            ("&mut <T as Iterator>::Item", "&mut (T as Iterator).Item"),
            ("*const <i32 as IntoIterator>::IntoIter", "*const (i32 as IntoIterator).IntoIter"),
            ("&'a mut <Vec<u8> as Deref>::Target", "&a mut (Vec[u8] as Deref)::Target"),
            // Expressions respelled whole.
            ("|x| |y| x + y", "x => y => x + y"),
            ("|x| move || x", "x => move () => x"),
            ("!!x", "not not x"),
            ("!*flag", "not *flag"),
            // The rest of a path, left out.
            ("use crate::...", "use crate.…"),
            ("x..y", "x..y"),
        ];
        for (rust, rim) in cases {
            assert_eq!(code(rust), rim, "{rust}");
        }
        assert_eq!(message("an explicit `'_` lifetime bound"), "an explicit `'_` lifetime bound");
        assert_eq!(
            message("if there is a `mod gone` elsewhere in the crate already, import it with `use crate::...` instead"),
            "if there is a `mod gone` elsewhere in the crate already, import it with `use crate.…` instead"
        );
    }

    #[test]
    fn types() {
        let cases = [
            ("Vec<String>", "Vec[String]"),
            ("&'a str", "&a str"),
            ("&'static mut [u8]", "&static mut [u8]"),
            ("HashMap<String, Vec<u8>>", "HashMap[String, Vec[u8]]"),
            ("Option<u8>", "u8?"),
            ("Option<&'a str>", "&a str?"),
            ("&Option<String>", "&(String?)"),
            ("&'a mut Option<String>", "&a mut (String?)"),
            ("Option<Option<u8>>", "u8??"),
            ("Result<u8, String>", "u8 ! String"),
            ("Result<Option<&str>, io::Error>", "&str? ! io.Error"),
            ("Option<Result<u8, E>>", "(u8 ! E)?"),
            ("Result<Result<A, B>, C>", "(A ! B) ! C"),
            ("&Result<A, B>", "&(A ! B)"),
            ("&&Result<A, B>", "&&(A ! B)"),
            ("&&Option<u8>", "&&(u8?)"),
            ("&'a &&T", "&a &&T"),
            ("&'a &&mut T", "&a &&mut T"),
            ("Vec<Result<A, B>>", "Vec[A ! B]"),
            ("Option<Box<dyn Fn(u8) -> u8 + Send + 'static>>", "Box[dyn Fn(u8) -> u8 + Send + static]?"),
            ("Option<impl Iterator<Item = u8> + 'a>", "(impl Iterator[Item = u8] + a)?"),
            ("std::option::Option<u8>", "u8?"),
            ("core::result::Result<(), std::fmt::Error>", "() ! std.fmt.Error"),
            ("io::Result<()>", "io.Result[()]"),
            ("std::collections::HashMap<K, V>", "std.collections.HashMap[K, V]"),
            ("<T as Iterator>::Item", "(T as Iterator).Item"),
            ("for<'a> Fn(&'a T) -> &'a U", "for[a] Fn(&a T) -> &a U"),
            ("[Option<u8>; 4]", "[u8?; 4]"),
            ("(Option<u8>, Result<A, B>)", "(u8?, A ! B)"),
            ("*const Option<T>", "*const (T?)"),
            ("fn(&str) -> Option<usize>", "fn(&str) -> usize?"),
            ("{integer}", "{integer}"),
            ("!", "!"),
        ];
        for (rust, rustim) in cases {
            assert_eq!(code(rust), rustim, "for `{rust}`");
        }
    }

    /// What `code` writes for a type must be read back by the compiler as
    /// the type it started from.
    #[test]
    fn types_read_back_as_the_same_rust() {
        let types = [
            "Vec<String>",
            "&'a str",
            "Option<&'a str>",
            "&Option<String>",
            "&'a mut Option<T>",
            "Option<Option<u8>>",
            "Result<Option<&'a str>, E>",
            "Option<Result<u8, E>>",
            "Result<Result<T, E>, E>",
            "Result<T, Result<T, E>>",
            "&Result<T, E>",
            "Vec<Result<T, E>>",
            "Option<Box<dyn Fn(u8) -> u8 + Send + 'static>>",
            "Option<&'a (dyn std::fmt::Debug + Send)>",
            "<T as Iterator>::Item",
            "[Option<u8>; 4]",
            "(Option<u8>, Result<T, E>)",
            "*const Option<T>",
            "fn(&str) -> Option<usize>",
            "Option<fn(&str) -> usize>",
            "Box<dyn for<'b> Fn(&'b T) -> &'b E>",
            "std::collections::HashMap<String, Vec<Option<T>>>",
            "Result<(), std::io::Error>",
        ];
        let squeeze = |s: &str| s.chars().filter(|c| !c.is_whitespace()).collect::<String>();
        for rust in types {
            let source = format!("type X[a, T: Iterator, E] = {}\n", code(rust));
            let out = crate::compile(&source).unwrap_or_else(|d| panic!("`{rust}` became `{}`: {}", code(rust), d.message));
            assert_eq!(squeeze(&out.rust), squeeze(&format!("type X<'a, T: Iterator, E> = {rust};")), "for `{rust}`");
        }
    }

    #[test]
    fn signatures_and_expressions() {
        let cases = [
            ("pub fn largest(shapes: &[Shape]) -> Option<&Shape>", "pub fn largest(shapes: &[Shape]) -> &Shape?"),
            ("fn bump(&mut self, word: &str) -> u32", "fn bump(mut self, word: &str) -> u32"),
            ("fn area(&self) -> f64", "fn area(self) -> f64"),
            ("fn into_inner(self) -> T", "fn into_inner(own self) -> T"),
            ("fn grow(&mut self, _: f64) { todo!() }", "fn grow(mut self, _: f64) = todo()"),
            ("fn get<'a>(&'a self) -> &'a str", "fn get[a](self: &a Self) -> &a str"),
            ("&self", "self"),
            ("&mut self", "mut self"),
            ("impl<T: Clone> Stack<T>", "impl[T: Clone] Stack[T]"),
            ("x.parse::<i32>()", "x.parse[i32]()"),
            ("Vec::<u8>::with_capacity(4)", "Vec[u8].with_capacity(4)"),
            ("std::fs::read_to_string", "std.fs.read_to_string"),
            ("use std::io::Read;", "use std.io.Read"),
            ("#[derive(Debug, Clone)]", "@derive(Debug, Clone)"),
            ("#![allow(dead_code)]", "@!allow(dead_code)"),
            ("#[tokio::main]", "@tokio.main"),
            ("println!", "println"),
            ("println!(\"{}\", x)", "println(\"{}\", x)"),
            ("vec![1, 2, 3]", "vec(1, 2, 3)"),
            ("tokio::select!", "tokio.select!"),
            ("|x| x + 1", "x => x + 1"),
            ("|a, b| a.cmp(b)", "(a, b) => a.cmp(b)"),
            ("|| 5", "() => 5"),
            ("move |x: u8| -> u8 { x + 1 }", "move (x: u8) -> u8 => x + 1"),
            ("items.iter().map(|x| x * 2)", "items.iter().map(x => x * 2)"),
            ("a && b || !c", "a and b or not c"),
            ("&&str", "&&str"),
            ("Some(1) | None", "Some(1) | None"),
            ("None => todo!()", "None -> todo()"),
            ("Shape::Rect { .. }", "Shape.Rect { .. }"),
            ("'outer", "outer"),
            ("break 'outer", "break outer"),
            ("'a'", "'a'"),
            ("a < b", "a < b"),
            ("x != y", "x != y"),
            (".clone()", ".clone()"),
            ("-D warnings", "-D warnings"),
            ("<'a>", "[a]"),
            ("<'a, T>", "[a, T]"),
            ("rustc --explain E0382", "rustc --explain E0382"),
        ];
        for (rust, rustim) in cases {
            assert_eq!(code(rust), rustim, "for `{rust}`");
        }
    }

    #[test]
    fn advice_about_semicolons_is_reworded() {
        assert_eq!(
            message("remove this semicolon to return this value"),
            "make this the last line of its block to return its value"
        );
        assert_eq!(
            message("consider using a semicolon here: `;`"),
            "the value of this expression is not used"
        );
    }

    #[test]
    fn messages_keep_their_words() {
        assert_eq!(
            message("expected `Option<&'a str>`, found `Result<String, std::io::Error>`"),
            "expected `&a str?`, found `String ! std.io.Error`"
        );
        assert_eq!(message("lifetime `'a` defined here"), "lifetime `a` defined here");
        assert_eq!(
            message("`#[warn(unused_variables)]` (part of `#[warn(unused)]`) on by default"),
            "`@warn(unused_variables)` (part of `@warn(unused)`) on by default"
        );
        assert_eq!(message("let's call the lifetime of this reference `'1`"), "let's call the lifetime of this reference `'1`");
        assert_eq!(message("an unmatched ` stays"), "an unmatched ` stays");
        assert_eq!(message("value moved here"), "value moved here");
        // A label that is nothing but a type.
        assert_eq!(message("Option<i32>"), "i32?");
        assert_eq!(message("Result<i32, std::io::Error>"), "i32 ! std.io.Error");
        assert_eq!(message("{integer}"), "{integer}");
        assert_eq!(message("expected due to this"), "expected due to this");
        assert_eq!(suggestion(",\n    &Shape::Rect { .. } => todo!()"), "&Shape.Rect { .. } -> todo()");
        assert_eq!(suggestion("'a "), "a");
    }

    #[test]
    fn hover_text() {
        let hover = "\n```rust\nshapes::geometry\n```\n\n```rust\npub fn largest(shapes: &[Shape]) -> Option<&Shape>\n```\n\n---\n\nReturns `Option<&Shape>`.";
        assert_eq!(
            markdown(hover),
            "\n```rustim\nshapes.geometry\n```\n\n```rustim\npub fn largest(shapes: &[Shape]) -> &Shape?\n```\n\n---\n\nReturns `Option<&Shape>`."
        );
        let decl = "```rust\npub struct Counter<'a> {\n    name: &'a str,\n    seen: HashMap<String, u32>,\n}\n```";
        assert_eq!(markdown(decl), "```rustim\npub struct Counter[a]\n  name: &a str\n  seen: HashMap[String, u32]\n```");
        // Documentation is its author's, examples and all.
        let docs = "```rust\nfn f()\n```\n\n---\n\n```rust\nlet v = vec![1];\n```";
        assert_eq!(markdown(docs), "```rustim\nfn f()\n```\n\n---\n\n```rust\nlet v = vec![1];\n```");
        // Code in another language is not touched.
        let other = "```toml\nfoo = \"a::b\"\n```";
        assert_eq!(markdown(other), other);
    }
}
