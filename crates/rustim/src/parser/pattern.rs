//! Patterns, as used by `let`, `match`, `if let`, `for` and parameters.

use super::*;
use crate::lexer::StrKind;

/// The fields of a struct pattern: each name with its optional sub-pattern.
type StructPatFields = Vec<(Vec<Meta>, String, Option<Pat>)>;

impl Parser {
    /// A pattern, including `A | B` alternatives.
    pub(super) fn pattern(&mut self) -> PResult<Pat> {
        let start = self.span();
        self.eat("|");
        let first = self.pattern_no_alt()?;
        if !self.at("|") {
            return Ok(first);
        }
        let mut alts = vec![first];
        while self.eat("|") {
            alts.push(self.pattern_no_alt()?);
        }
        Ok(Pat { kind: PatKind::Or(alts), span: start.to(self.prev_span()) })
    }

    fn at_pattern_literal(&self) -> bool {
        match self.peek() {
            Tok::Num(_) | Tok::Char(_) | Tok::Str { .. } => true,
            Tok::Punct("-") => matches!(self.peek_at(1), Tok::Num(_)),
            Tok::Ident(s) => s == "true" || s == "false",
            _ => false,
        }
    }

    fn pattern_literal(&mut self) -> PResult<Pat> {
        let start = self.span();
        let mut text = String::new();
        if self.eat("-") {
            text.push('-');
        }
        match self.bump().tok {
            Tok::Num(s) | Tok::Char(s) | Tok::Ident(s) => text.push_str(&s),
            Tok::Str { kind: StrKind::Format, .. } => {
                return Err(Diag::new("an f-string cannot be used as a pattern", start));
            }
            Tok::Str { raw, .. } => text.push_str(&raw),
            _ => return Err(Diag::new("expected a literal", start)),
        }
        Ok(Pat { kind: PatKind::Lit(text), span: start.to(self.prev_span()) })
    }

    /// The upper end of a range pattern: a literal or a constant path.
    fn range_end(&mut self) -> PResult<Option<Box<Pat>>> {
        if self.at_pattern_literal() {
            return Ok(Some(Box::new(self.pattern_literal()?)));
        }
        if let Tok::Ident(s) = self.peek()
            && !KEYWORDS.contains(&s.as_str()) {
                let start = self.span();
                let path = self.pattern_path()?;
                return Ok(Some(Box::new(Pat {
                    kind: PatKind::Path(path),
                    span: start.to(self.prev_span()),
                })));
            }
        Ok(None)
    }

    /// The end of a range pattern with `..=`, which it must have, as in Rust.
    fn inclusive_end(&mut self) -> PResult<Option<Box<Pat>>> {
        match self.range_end()? {
            Some(hi) => Ok(Some(hi)),
            None => self.err(format!("expected the end of the range after `..=`, found {}", self.describe())),
        }
    }

    fn maybe_range(&mut self, lo: Pat) -> PResult<Pat> {
        let inclusive = self.at("..=");
        if !inclusive && !self.at("..") {
            return Ok(lo);
        }
        self.bump();
        let hi = if inclusive { self.inclusive_end()? } else { self.range_end()? };
        let span = lo.span.to(self.prev_span());
        Ok(Pat { kind: PatKind::Range { lo: Some(Box::new(lo)), hi, inclusive }, span })
    }

    fn pattern_path(&mut self) -> PResult<Vec<String>> {
        let mut segments = vec![self.ident_any()?];
        while (self.at(".") || self.at("::")) && matches!(self.peek_at(1), Tok::Ident(_)) {
            self.bump();
            segments.push(self.member_name()?);
        }
        Ok(segments)
    }

    fn pattern_list(&mut self, close: &str) -> PResult<(Vec<Pat>, bool)> {
        let mut pats = Vec::new();
        let mut trailing = false;
        while !self.at(close) {
            pats.push(self.pattern()?);
            trailing = self.eat(",");
            if !trailing {
                break;
            }
        }
        self.expect(close)?;
        Ok((pats, trailing))
    }

    pub(super) fn pattern_no_alt(&mut self) -> PResult<Pat> {
        let _held = self.deeper_by(2)?;
        let start = self.span();
        if self.at_pattern_literal() {
            let lit = self.pattern_literal()?;
            return self.maybe_range(lit);
        }
        let kind = match self.peek().clone() {
            Tok::Punct("..") => {
                self.bump();
                match self.range_end()? {
                    Some(hi) => PatKind::Range { lo: None, hi: Some(hi), inclusive: false },
                    None => PatKind::Rest,
                }
            }
            Tok::Punct("..=") => {
                self.bump();
                let hi = self.inclusive_end()?;
                PatKind::Range { lo: None, hi, inclusive: true }
            }
            Tok::Punct("&") => {
                self.bump();
                let mutable = self.eat_kw("mut");
                PatKind::Ref { mutable, pat: Box::new(self.pattern_no_alt()?) }
            }
            Tok::Punct("(") => {
                self.bump();
                let (mut pats, trailing) = self.pattern_list(")")?;
                if pats.len() == 1 && !trailing {
                    PatKind::Paren(Box::new(pats.remove(0)))
                } else {
                    PatKind::Tuple(pats)
                }
            }
            Tok::Punct("[") => {
                self.bump();
                let (pats, _) = self.pattern_list("]")?;
                PatKind::Slice(pats)
            }
            Tok::Ident(name) => match name.as_str() {
                "_" => {
                    self.bump();
                    PatKind::Wild
                }
                "ref" | "mut" => {
                    let by_ref = self.eat_kw("ref");
                    let mutable = self.eat_kw("mut");
                    let name = self.ident()?;
                    let sub = if self.eat("@") { Some(Box::new(self.pattern_no_alt()?)) } else { None };
                    PatKind::Binding { by_ref, mutable, name, sub }
                }
                _ if KEYWORDS.contains(&name.as_str()) => {
                    return self.err(format!("expected a pattern, found `{name}`"));
                }
                _ => {
                    let path = self.pattern_path()?;
                    if self.at("(") {
                        self.bump();
                        let (pats, _) = self.pattern_list(")")?;
                        PatKind::TupleStruct { path, pats }
                    } else if self.at("{") {
                        self.bump();
                        let (fields, rest) = self.struct_pattern_fields()?;
                        PatKind::Struct { path, fields, rest }
                    } else if path.len() == 1 && !is_capitalized(&path[0]) && path[0] != "self" {
                        let name = path.into_iter().next().unwrap();
                        let sub =
                            if self.eat("@") { Some(Box::new(self.pattern_no_alt()?)) } else { None };
                        PatKind::Binding { by_ref: false, mutable: false, name, sub }
                    } else {
                        let pat = Pat { kind: PatKind::Path(path), span: start.to(self.prev_span()) };
                        return self.maybe_range(pat);
                    }
                }
            },
            _ => return self.err(format!("expected a pattern, found {}", self.describe())),
        };
        Ok(Pat { kind, span: start.to(self.prev_span()) })
    }

    fn struct_pattern_fields(&mut self) -> PResult<(StructPatFields, bool)> {
        let mut fields = Vec::new();
        let mut rest = false;
        while !self.at("}") {
            if self.eat("..") {
                rest = true;
                break;
            }
            let start = self.span();
            let meta = self.meta();
            if !meta.is_empty() && self.at("..") {
                return Err(Diag::new("an attribute cannot go before the `..` of a pattern", self.span())
                    .with_help("Rust takes attributes on the fields of a pattern, not on its `..`: remove it"));
            }
            let by_ref = self.eat_kw("ref");
            let mutable = self.eat_kw("mut");
            let name = match self.peek().clone() {
                // A numbered field binds no name of its own: `0: first`.
                Tok::Num(n) => {
                    let at = self.span();
                    self.bump();
                    if by_ref || mutable || !self.at(":") {
                        return Err(Diag::new("a numbered field needs a pattern after it", at)
                            .with_help(format!("Rust binds no name `{n}`: write `{n}: x` to bind the field to `x`")));
                    }
                    n
                }
                _ => self.ident()?,
            };
            let pat = if self.eat(":") {
                Some(self.pattern()?)
            } else if by_ref || mutable {
                // `S { mut x }` is written out as `S { x: mut x }`.
                Some(Pat {
                    kind: PatKind::Binding { by_ref, mutable, name: name.clone(), sub: None },
                    span: start.to(self.prev_span()),
                })
            } else {
                None
            };
            fields.push((meta, name, pat));
            if !self.eat(",") {
                break;
            }
        }
        self.expect("}")?;
        Ok((fields, rest))
    }
}
