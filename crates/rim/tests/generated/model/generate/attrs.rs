//! Attributes and doc comments (spec 6, "Attributes", and A.2): outer ones
//! on items, fields, variants, parameters, match arms and `let`
//! statements, inner ones at the top of a file, of a module and of a
//! function's body. A path is written with dots, and the arguments go
//! through untouched, dots, `::` and strings with braces alike.

use super::*;

/// What carries the attributes: each place takes those that mean
/// something there.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Place {
    /// A type alias, a trait or an impl.
    Item,
    Fn,
    /// A `const` or a `static`.
    Value,
    Mod,
    Use,
    /// A struct, enum or union, which has attributes of its own already:
    /// doc comments only.
    Type,
    Field,
    Variant,
    Param,
    /// A field of a struct pattern.
    FieldPat,
    Arm,
    Let,
    /// An `extern` block.
    Extern,
    /// A function or a static an `extern` block declares.
    Foreign,
    /// A test: they go on its function, before `#[test]`.
    Test,
}

/// Attributes of any item, as Rustim and as Rust.
const ANY: &[(&str, &str)] = &[
    ("@allow(dead_code)", "#[allow(dead_code)]"),
    ("@cfg(test)", "#[cfg(test)]"),
    ("@cfg(all(unix, target_os = \"linux\"))", "#[cfg(all(unix, target_os = \"linux\"))]"),
    ("@cfg_attr(test, allow(unused))", "#[cfg_attr(test, allow(unused))]"),
    ("@doc(alias = \"a.b\")", "#[doc(alias = \"a.b\")]"),
    ("@my.tool(a.b, c::d, \"e.f\", 'g', r\"h{i}\")", "#[my::tool(a.b, c::d, \"e.f\", 'g', r\"h{i}\")]"),
];

const FN: &[(&str, &str)] = &[
    ("@inline", "#[inline]"),
    ("@inline(always)", "#[inline(always)]"),
    ("@must_use", "#[must_use]"),
    ("@must_use = \"the {value}\"", "#[must_use = \"the {value}\"]"),
    ("@deprecated(since = \"1.0\", note = \"use m0.f0\")", "#[deprecated(since = \"1.0\", note = \"use m0.f0\")]"),
    ("@rustfmt.skip", "#[rustfmt::skip]"),
    ("@tokio.main", "#[tokio::main]"),
    ("@unsafe(no_mangle)", "#[unsafe(no_mangle)]"),
    ("@track_caller", "#[track_caller]"),
];

const VALUE: &[(&str, &str)] = &[
    ("@allow(non_upper_case_globals)", "#[allow(non_upper_case_globals)]"),
    ("@used", "#[used]"),
    ("@unsafe(export_name = \"lim\")", "#[unsafe(export_name = \"lim\")]"),
];

const MOD: &[(&str, &str)] = &[("@path = \"inner.rs\"", "#[path = \"inner.rs\"]"), ("@macro_use", "#[macro_use]")];

const USE: &[(&str, &str)] = &[("@allow(unused_imports)", "#[allow(unused_imports)]"), ("@doc(no_inline)", "#[doc(no_inline)]")];

/// Of fields and variants.
const PART: &[(&str, &str)] = &[
    ("@serde(default)", "#[serde(default)]"),
    ("@serde(rename = \"x.y\")", "#[serde(rename = \"x.y\")]"),
    ("@allow(dead_code)", "#[allow(dead_code)]"),
    ("@cfg(unix)", "#[cfg(unix)]"),
];

const PARAM: &[(&str, &str)] = &[
    ("@allow(unused)", "#[allow(unused)]"),
    ("@cfg(unix)", "#[cfg(unix)]"),
    ("@cfg_attr(test, allow(unused_mut))", "#[cfg_attr(test, allow(unused_mut))]"),
];

const ARM: &[(&str, &str)] = &[("@allow(unreachable_patterns)", "#[allow(unreachable_patterns)]"), ("@cfg(test)", "#[cfg(test)]")];

const LET: &[(&str, &str)] =
    &[("@allow(unused)", "#[allow(unused)]"), ("@cfg(test)", "#[cfg(test)]"), ("@rustfmt.skip", "#[rustfmt::skip]")];

/// Doc comments, the same in both languages.
const DOCS: &[&str] = &[
    "/// Adds `a` and {b}.",
    "/// Uses m0.f0, not m0::f0.",
    "/// A \"quoted\" word, and a \\ backslash.",
    "///",
    "///   Indented by three.",
    "///Tight.",
    "/// With a // comment inside, and @not(an.attribute).",
];

/// Of an element of a list or a tuple, an argument, or a field of a struct
/// literal. None has `= value`, which would take in what follows it: in
/// `@doc = "x" -a` the value is `"x" - a`.
const ELEMENT: &[(&str, &str)] = &[
    ("@cfg(unix)", "#[cfg(unix)]"),
    ("@cfg(feature = \"jpeg\")", "#[cfg(feature = \"jpeg\")]"),
    ("@allow(unused)", "#[allow(unused)]"),
    ("@cfg_attr(test, allow(unused))", "#[cfg_attr(test, allow(unused))]"),
    ("@rustfmt.skip", "#[rustfmt::skip]"),
    ("@my.tool(a.b, \"c{d}\")", "#[my::tool(a.b, \"c{d}\")]"),
];

const EXTERN: &[(&str, &str)] = &[
    ("@link(name = \"m\")", "#[link(name = \"m\")]"),
    ("@link(name = \"c\", kind = \"static\")", "#[link(name = \"c\", kind = \"static\")]"),
    ("@allow(improper_ctypes)", "#[allow(improper_ctypes)]"),
];

const FOREIGN: &[(&str, &str)] = &[
    ("@link_name = \"c_name\"", "#[link_name = \"c_name\"]"),
    ("@cfg(unix)", "#[cfg(unix)]"),
    ("@allow(dead_code)", "#[allow(dead_code)]"),
    ("@doc(alias = \"c.name\")", "#[doc(alias = \"c.name\")]"),
];

const FIELD_PAT: &[(&str, &str)] = &[
    ("@cfg(unix)", "#[cfg(unix)]"),
    ("@cfg(not(windows))", "#[cfg(not(windows))]"),
    ("@allow(unused_variables)", "#[allow(unused_variables)]"),
];

const TEST: &[(&str, &str)] = &[
    ("@should_panic", "#[should_panic]"),
    ("@should_panic(expected = \"no {value}\")", "#[should_panic(expected = \"no {value}\")]"),
    ("@ignore", "#[ignore]"),
    ("@ignore = \"slow\"", "#[ignore = \"slow\"]"),
    ("@cfg(unix)", "#[cfg(unix)]"),
    ("@cfg_attr(miri, ignore)", "#[cfg_attr(miri, ignore)]"),
    ("@allow(unused_variables)", "#[allow(unused_variables)]"),
];

const INNER: &[(&str, &str)] = &[
    ("@!allow(dead_code)", "#![allow(dead_code)]"),
    ("@!warn(missing_docs, unreachable_pub)", "#![warn(missing_docs, unreachable_pub)]"),
    ("@!cfg_attr(test, allow(unused))", "#![cfg_attr(test, allow(unused))]"),
];

const INNER_DOCS: &[&str] = &["//! The words of what it is in.", "//! With `{braces}`, m0.f0 and \"quotes\".", "//!"];

impl Gen {
    /// The attributes of something at `place`, perhaps none: doc comments
    /// first, then those on lines of their own, then those on its line.
    pub(super) fn attrs(&mut self, place: Place) -> Vec<Attr> {
        let mut out = Vec::new();
        let documented = !matches!(place, Place::Param | Place::FieldPat | Place::Arm | Place::Let);
        if documented && self.r.one_in(6) {
            for _ in 0..self.r.below(2) + 1 {
                let d = *self.r.pick(DOCS);
                out.push(Attr { rim: d, rust: d, on_line: false });
            }
        }
        if place == Place::Type || !self.r.one_in(if matches!(place, Place::Param | Place::FieldPat) { 10 } else { 5 }) {
            return out;
        }
        let table: Vec<(&'static str, &'static str)> = match place {
            Place::Item => ANY.to_vec(),
            Place::Fn => [ANY, FN].concat(),
            Place::Value => [ANY, VALUE].concat(),
            Place::Mod => [ANY, MOD].concat(),
            Place::Use => [ANY, USE].concat(),
            Place::Field | Place::Variant => PART.to_vec(),
            Place::Param => PARAM.to_vec(),
            Place::FieldPat => FIELD_PAT.to_vec(),
            Place::Arm => ARM.to_vec(),
            Place::Let => LET.to_vec(),
            Place::Extern => [ANY, EXTERN].concat(),
            Place::Foreign => FOREIGN.to_vec(),
            Place::Test => [ANY, TEST].concat(),
            Place::Type => Vec::new(),
        };
        for _ in 0..self.r.weighted(&[4, 2, 1]) + 1 {
            let (rim, rust) = *self.r.pick(&table);
            let on_line = matches!(place, Place::Param | Place::FieldPat) || self.r.one_in(2);
            out.push(Attr { rim, rust, on_line });
        }
        out.sort_by_key(|a| a.on_line);
        out
    }

    /// An element of a list or a tuple, or an argument, perhaps with an
    /// attribute or two before it.
    pub(super) fn element(&mut self, mut e: Expr) -> Expr {
        if self.r.one_in(18) {
            for _ in 0..self.r.weighted(&[5, 1]) + 1 {
                e = Expr::Attributed(self.element_attr(), Box::new(e));
            }
        }
        e
    }

    /// The attribute of a field of a struct literal, if it has one.
    pub(super) fn field_attr(&mut self) -> Option<Attr> {
        self.r.one_in(10).then(|| self.element_attr())
    }

    fn element_attr(&mut self) -> Attr {
        let (rim, rust) = *self.r.pick(ELEMENT);
        Attr { rim, rust, on_line: true }
    }

    /// Inner attributes, and inner doc comments where `docs` says so: at the
    /// top of a file or a module, but not of a function's body.
    pub(super) fn inner(&mut self, docs: bool) -> Vec<Attr> {
        if !self.r.one_in(6) {
            return Vec::new();
        }
        (0..self.r.below(2) + 1)
            .map(|_| {
                if docs && self.r.one_in(2) {
                    let d = *self.r.pick(INNER_DOCS);
                    Attr { rim: d, rust: d, on_line: false }
                } else {
                    let (rim, rust) = *self.r.pick(INNER);
                    Attr { rim, rust, on_line: false }
                }
            })
            .collect()
    }
}
