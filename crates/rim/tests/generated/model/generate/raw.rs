//! Macro calls and raw Rust (spec 9, 10). The tokens a macro takes in
//! braces or in an indented block, and the lines of a `rust` block, are the
//! same in both languages. A string over several lines keeps its lines
//! relative to the block's edge, also one that starts left of it (`LEFT`).

use super::*;

/// Macros that are not builtins, called in bodies. Their names are no
/// words the code uses otherwise.
const PATHS: &[&[&str]] = &[
    &["m"],
    &["k"],
    &["log", "info"],
    &["smallvec", "smallvec"],
    &["serde_json", "json"],
    &["tokio", "select"],
    &["crate", "helpers", "m"],
];

/// Macros called where an item or a member is expected.
const ITEM_PATHS: &[&[&str]] = &[&["forward"], &["bitflags", "bitflags"], &["lazy_static", "lazy_static"], &["m"]];

/// What a macro takes in braces on one line: braces that close nothing,
/// in a string, a character, a byte, a comment; and a lifetime, which is no
/// character.
const TOKENS: &[&str] = &[
    "",
    "a b",
    "x => y,",
    "1, 2, 3",
    "$x:expr",
    "{\"x\": 1}",
    "fn q(&self);",
    "\"}\" '{' x",
    "r#\"}\"# b'}' b\"{\"",
    "'a: loop { break 'a; }",
    "a /* } */ b",
    "#[attr] struct S;",
    "v = rx.recv() => handle(v), else => break,",
    "{ { } }",
];

/// What a macro called among the items takes in braces.
const ITEM_TOKENS: &[&str] = &["fn len(&self) -> usize;", "static ref RAW_A: u8 = 1;", "", "\"}\" a", "'a: { }"];

/// An indented block of tokens after a macro's `!`.
const BLOCKS: &[Raw] = &[
    &["v = rx.recv() => handle(v),", "else => break,"],
    &["a b", "c"],
    &["{\"x\": 1,", " \"y\": [1, 2]}"],
    &["fn len(&self) -> usize;", "", "fn is_empty(&self) -> bool;"],
    &["\"}\" '{' 'a", "a // } a note"],
    &["\"a", "  b", "\u{1}c\""],
    &["r#\"one", "\u{1} two\"#, x"],
    &["a /* one", "two */ b"],
];

/// What a `rust` block among the items holds.
const ITEMS: &[Raw] = &[
    &["impl !Send for RawHandle {}"],
    &["fn raw_old<'a>(s: &'a str) -> &'a str { s }"],
    &["const RAW_K: &str = \"p", "  q", "\u{1}r\";"],
    &["#[derive(Debug)]", "struct RawS;", "", "impl RawS {}"],
    &["mod raw_m {", "    pub fn f() {}", "}"],
    &["static RAW_T: &str = r#\"a", "\u{1} b", "\"#;"],
    &["const RAW_E: &str = \"", "", "\u{1} ", "    \";"],
];

/// What a `rust` block among the statements of a body holds: whole
/// statements, none of them the block's value.
const STATEMENTS: &[Raw] = &[
    &["let raw_z = 1;"],
    &["let raw_s = \"a", "      b", "\u{1}c\";"],
    &["unsafe { raw_f(); }"],
    &["for raw_i in 0..2 {", "    raw_g(raw_i);", "}"],
    &["let raw_t = r#\"x", "\u{1}\"#;"],
    &["#[allow(unused)]", "let raw_u = '}';"],
    &["raw_h(\"", "\u{1} \", 'a');"],
];

/// What a `rust` block among the members of a type or an impl holds.
const MEMBERS: &[Raw] = &[
    &["fn raw_one(&self) {}"],
    &["const RAW_M: u8 = 1;"],
    &["pub fn raw_two(&self) -> &str {", "    \"a", "\u{1}b\"", "}"],
    &["#[inline]", "fn raw_three() {}"],
];

/// What a `rust` block among the members of a trait holds.
const TRAIT_MEMBERS: &[Raw] = &[&["fn raw_req(&self);"], &["fn raw_def(&self) -> u8 { 0 }"], &["const RAW_C: u8;"]];

/// The rules of a `macro_rules!`.
const RULES: &[MacroRules] = &[
    MacroRules::Block(&["($x:expr) => { $x * $x };"]),
    MacroRules::Block(&["() => {};", "($a:ident) => {", "    let $a = \"}\";", "};"]),
    MacroRules::Block(&["($($t:tt)*) => { \"a", "\u{1}b\" };"]),
    MacroRules::Tree('{', "($x:expr) => { $x }"),
    MacroRules::Tree('(', "() => { 1 }"),
    MacroRules::Tree('[', "($x:expr) => { [$x] }"),
];

impl Gen {
    fn macro_path(&mut self, paths: &[&[&str]]) -> Vec<String> {
        self.r.pick(paths).iter().map(|s| s.to_string()).collect()
    }

    /// A call of a macro that is not a builtin, on one line: its arguments
    /// are Rustim expressions, which take attributes and are no shorthand,
    /// since a macro is no call (spec 7); or tokens in braces.
    pub(super) fn macro_call(&mut self, d: usize) -> Expr {
        let path = self.macro_path(PATHS);
        let args = match self.r.weighted(&[6, 1, 3]) {
            0 => {
                let n = self.r.below(4);
                let args = self.args(n, d);
                let comma = !args.is_empty() && self.r.one_in(5);
                MacroArgs::List { brackets: self.r.one_in(3), args, comma }
            }
            1 => MacroArgs::Repeat(Box::new(self.expr(d)), Box::new(self.expr(d))),
            _ => MacroArgs::Braces(TOKENS[self.r.below(TOKENS.len())]),
        };
        Expr::Macro(path, args)
    }

    /// A call of a macro with an indented block of tokens, which ends its
    /// line.
    pub(super) fn macro_block(&mut self) -> Expr {
        let path = self.macro_path(PATHS);
        Expr::Macro(path, MacroArgs::Block(BLOCKS[self.r.below(BLOCKS.len())]))
    }

    /// A macro called where an item or a member is expected, with values
    /// that need no locals, or tokens.
    fn item_macro(&mut self) -> (Vec<String>, MacroArgs) {
        let path = self.macro_path(ITEM_PATHS);
        let args = match self.r.weighted(&[3, 1, 3, 2]) {
            0 => {
                let n = self.r.below(3);
                let args: Vec<Expr> = (0..n).map(|_| self.atom()).collect();
                let comma = !args.is_empty() && self.r.one_in(5);
                MacroArgs::List { brackets: self.r.one_in(3), args, comma }
            }
            1 => MacroArgs::Repeat(Box::new(self.atom()), Box::new(self.atom())),
            2 => MacroArgs::Braces(ITEM_TOKENS[self.r.below(ITEM_TOKENS.len())]),
            _ => MacroArgs::Block(BLOCKS[self.r.below(BLOCKS.len())]),
        };
        (path, args)
    }

    /// `rust` blocks, rules of macros and macro calls among the items,
    /// after the file's inner attributes.
    pub(super) fn raw_items(&mut self, items: &mut Vec<Item>) {
        let first = items.iter().take_while(|i| matches!(i, Item::Inner(_))).count();
        if self.r.one_in(5) {
            let at = first + self.r.below(items.len() - first + 1);
            items.insert(at, Item::Raw(ITEMS[self.r.below(ITEMS.len())]));
        }
        if self.r.one_in(6) {
            self.next_fn += 1;
            let name = format!("rules{}", self.next_fn - 1);
            let rules = *self.r.pick(RULES);
            let at = first + self.r.below(items.len() - first + 1);
            items.insert(at, Item::MacroRules(name, rules));
        }
        if self.r.one_in(6) {
            let (path, args) = self.item_macro();
            let at = first + self.r.below(items.len() - first + 1);
            items.insert(at, Item::Macro(path, args));
        }
    }

    /// A `rust` block or a macro call among the members of a type, an impl
    /// or a trait.
    pub(super) fn raw_member(&mut self, in_trait: bool) -> Member {
        if self.r.one_in(2) {
            let raws = if in_trait { TRAIT_MEMBERS } else { MEMBERS };
            Member::Raw(raws[self.r.below(raws.len())])
        } else {
            let (path, args) = self.item_macro();
            Member::Macro(path, args)
        }
    }

    /// A `rust` block among the statements of a body.
    pub(super) fn raw_stmt(&mut self) -> Stmt {
        Stmt::Raw(STATEMENTS[self.r.below(STATEMENTS.len())])
    }
}
