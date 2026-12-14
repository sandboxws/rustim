//! Tests (spec 6, "Tests"): `test` blocks among the items of a file or of
//! a module, named by plain or raw strings that say anything: words,
//! keywords, letters outside ASCII, digits, escapes, what the module has,
//! and the functions of the prelude.

use super::attrs::Place;
use super::*;

/// Words of what a test's string says.
const WORDS: &[&str] = &[
    "adds", "two", "it", "works", "Data", "MAX", "naïve", "café", "Ünïcode", "straße", "1st", "2", "42", "x", "a",
    // Words Rust reserves.
    "loop", "self", "super", "gen", "try", "type", "abstract", "async",
    // What a module or the file may have, and the prelude's functions: a
    // test named like one of them gets `_test`.
    "f0", "f1", "f2", "helper", "m0", "m1", "inner", "lim1", "lim2", "dbg", "todo", "swap", "io", "mem", "fmt",
    "alloc", "core", "kern", "me", "drop", "size of", "align of val", "rim tests",
    // The `main` of a single-file program.
    "main",
];

/// What may come between the words, or before or after them: no letter
/// and no digit.
const GAPS: &[&str] = &[
    " ", " ", " ", " ", "  ", "-", "_", "__", ", ", "! ", "? ", ".", "\n", "\t", "'", "\"", "\\", "/", " + ", "{", "}",
    " (", ") ", "#", " → ",
];

impl Gen {
    /// Perhaps some tests among `items`, after their inner attributes. They
    /// are made after the rest, so that their bodies may use all of it.
    pub(super) fn tests(&mut self, items: &mut Vec<Item>) {
        if !self.r.one_in(3) {
            return;
        }
        let first = items.iter().take_while(|i| matches!(i, Item::Inner(_))).count();
        let mut last: Option<String> = None;
        for _ in 0..self.r.weighted(&[4, 2, 1]) + 1 {
            // Now and then the same as the one before, which takes a `_`.
            let says = match last.take() {
                Some(says) if self.r.one_in(5) => says,
                _ => self.test_says(),
            };
            let t = self.test_def(says);
            last = Some(t.says.clone());
            let at = first + self.r.below(items.len() - first + 1);
            items.insert(at, Item::Test(Box::new(t)));
        }
    }

    /// A test, whose body sees what a function beside it sees.
    fn test_def(&mut self, says: String) -> TestDef {
        self.clear_generics();
        self.scopes.push(Vec::new());
        self.returns = false;
        let outer_body = self.body(true);
        let mut body = self.block(4, false);
        self.restore_body(outer_body);
        let inner = self.inner(false).into_iter().map(|a| Stmt::Item(Box::new(Item::Inner(a))));
        body.stmts.splice(0..0, inner);
        self.scopes.pop();
        let attrs = self.attrs(Place::Test);
        let rim = self.test_string(&says);
        TestDef { attrs, rim, says, body }
    }

    /// What a test's string says: perhaps nothing.
    fn test_says(&mut self) -> String {
        let mut s = String::new();
        if self.r.one_in(6) {
            s.push_str(self.r.pick::<&str>(GAPS));
        }
        for i in 0..self.r.weighted(&[1, 6, 4, 2]) {
            if i > 0 {
                s.push_str(self.r.pick::<&str>(GAPS));
            }
            s.push_str(self.r.pick::<&str>(WORDS));
        }
        if self.r.one_in(6) {
            s.push_str(self.r.pick::<&str>(GAPS));
        }
        s
    }

    /// A string that says `says`, as the Rustim may write it: raw now and
    /// then, where it can be, or with escapes, some of them for letters.
    fn test_string(&mut self, says: &str) -> String {
        if !says.contains('"') && self.r.one_in(4) {
            return format!("r\"{says}\"");
        }
        if !says.contains("\"#") && self.r.one_in(8) {
            return format!("r#\"{says}\"#");
        }
        let mut s = String::from("\"");
        for c in says.chars() {
            match c {
                '"' => s.push_str("\\\""),
                '\\' => s.push_str("\\\\"),
                '\n' if self.r.one_in(8) => s.push('\n'),
                '\n' => s.push_str("\\n"),
                '\t' if self.r.one_in(4) => s.push_str("\\u{9}"),
                '\t' => s.push_str("\\t"),
                c if !c.is_ascii() && self.r.one_in(4) => s.push_str(&format!("\\u{{{:x}}}", c as u32)),
                c if c.is_ascii_alphabetic() && self.r.one_in(20) => s.push_str(&format!("\\x{:02X}", c as u32)),
                c => s.push(c),
            }
        }
        s.push('"');
        s
    }
}
