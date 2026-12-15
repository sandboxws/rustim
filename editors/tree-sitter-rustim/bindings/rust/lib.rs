//! The Rustim grammar for [tree-sitter](https://tree-sitter.github.io).
//!
//! ```
//! let mut parser = tree_sitter::Parser::new();
//! parser.set_language(&tree_sitter_rustim::LANGUAGE.into()).unwrap();
//! let tree = parser.parse("fn area(w: f64, h: f64) -> f64 = w * h\n", None).unwrap();
//! assert!(!tree.root_node().has_error());
//! ```

use tree_sitter_language::LanguageFn;

unsafe extern "C" {
    fn tree_sitter_rustim() -> *const ();
}

/// The grammar.
pub const LANGUAGE: LanguageFn = unsafe { LanguageFn::from_raw(tree_sitter_rustim) };

/// The kinds of node the grammar makes.
pub const NODE_TYPES: &str = include_str!("../../src/node-types.json");

/// The highlighting query.
pub const HIGHLIGHTS_QUERY: &str = include_str!("../../queries/highlights.scm");

/// The query for the languages inside a file: Rust in a `rust` block.
pub const INJECTIONS_QUERY: &str = include_str!("../../queries/injections.scm");

/// The folding query.
pub const FOLDS_QUERY: &str = include_str!("../../queries/folds.scm");

#[cfg(test)]
mod spec;

#[cfg(test)]
mod generated;

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    fn parser() -> tree_sitter::Parser {
        let mut parser = tree_sitter::Parser::new();
        parser.set_language(&super::LANGUAGE.into()).expect("the grammar loads");
        parser
    }

    fn rim_files(dir: &Path, into: &mut Vec<PathBuf>) {
        let Ok(entries) = std::fs::read_dir(dir) else { return };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                if path.file_name().is_some_and(|n| n != "target" && n != "node_modules") {
                    rim_files(&path, into);
                }
            } else if path.extension().is_some_and(|e| e == "rim") {
                into.push(path);
            }
        }
    }

    /// The first place the tree-sitter parser gave up, if any.
    fn first_error(node: tree_sitter::Node) -> Option<tree_sitter::Node> {
        if node.is_error() || node.is_missing() {
            return Some(node);
        }
        if !node.has_error() {
            return None;
        }
        let mut cursor = node.walk();
        node.children(&mut cursor).find_map(first_error)
    }

    /// The grammar is a second parser of the language. This is what keeps
    /// it honest: every Rustim file of the repository, the examples, the
    /// golden files and the test projects, must parse without an error.
    #[test]
    fn every_rim_file_in_the_repository_parses() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let mut files = Vec::new();
        for dir in ["examples", "tests", "crates", "editors"] {
            rim_files(&root.join(dir), &mut files);
        }
        files.sort();
        assert!(files.len() > 20, "found only {} files", files.len());
        let mut parser = parser();
        let mut failures = Vec::new();
        for file in &files {
            let text = std::fs::read_to_string(file).unwrap();
            let tree = parser.parse(&text, None).unwrap();
            if let Some(node) = first_error(tree.root_node()) {
                let at = node.start_position();
                let line = text.lines().nth(at.row).unwrap_or("");
                failures.push(format!("{}:{}:{}: {}", file.display(), at.row + 1, at.column + 1, line.trim()));
            }
        }
        assert!(failures.is_empty(), "the grammar does not parse:\n{}", failures.join("\n"));
    }

    #[test]
    fn the_queries_fit_the_grammar() {
        let language = super::LANGUAGE.into();
        for (name, text) in [
            ("highlights", super::HIGHLIGHTS_QUERY),
            ("injections", super::INJECTIONS_QUERY),
            ("folds", super::FOLDS_QUERY),
        ] {
            if let Err(e) = tree_sitter::Query::new(&language, text) {
                panic!("queries/{name}.scm: {e}");
            }
        }
    }

    /// The capture names of `queries/highlights.scm` are Neovim's. Helix
    /// and Zed name the same things differently, so their files are
    /// written from that one. `RIM_BLESS=1` rewrites them.
    #[test]
    fn the_queries_for_helix_and_zed_are_in_step() {
        let here = Path::new(env!("CARGO_MANIFEST_DIR"));
        let zed = here.join("../zed/languages/rustim");
        let written = [
            (here.join("queries/helix/highlights.scm"), renamed(super::HIGHLIGHTS_QUERY, "Helix", &HELIX)),
            (here.join("queries/helix/injections.scm"), renamed(super::INJECTIONS_QUERY, "Helix", &HELIX)),
            (zed.join("highlights.scm"), renamed(super::HIGHLIGHTS_QUERY, "Zed", &ZED)),
            (zed.join("injections.scm"), renamed(RUST_INJECTION, "Zed", &ZED)),
        ];
        let language = super::LANGUAGE.into();
        let bless = std::env::var_os("RIM_BLESS").is_some();
        for (path, text) in &written {
            tree_sitter::Query::new(&language, text).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
            if bless {
                std::fs::write(path, text).unwrap();
            }
            let on_disk = std::fs::read_to_string(path).unwrap_or_default();
            assert!(on_disk == *text, "{} is out of date; rerun with RIM_BLESS=1", path.display());
        }
        for name in ["brackets.scm", "outline.scm", "indents.scm", "runnables.scm"] {
            let text = std::fs::read_to_string(zed.join(name)).unwrap();
            tree_sitter::Query::new(&language, &text).unwrap_or_else(|e| panic!("{name}: {e}"));
        }
    }

    /// Zed has no `comment` language to put inside comments.
    const RUST_INJECTION: &str =
        "; A `rust` block holds Rust.\n((raw_block\n  (raw_text) @injection.content)\n  (#set! injection.language \"rust\"))\n";

    /// From a capture name of Neovim to the editor's. An empty name drops
    /// the capture; a name that is not listed stays.
    const HELIX: [(&str, &str); 15] = [
        ("module", "namespace"),
        ("variable.member", "variable.other.member"),
        ("function.call", "function"),
        ("function.method.call", "function.method"),
        ("character", "constant.character"),
        ("number", "constant.numeric.integer"),
        ("number.float", "constant.numeric.float"),
        ("boolean", "constant.builtin.boolean"),
        ("comment.documentation", "comment.line.documentation"),
        ("keyword.type", "keyword.storage.type"),
        ("keyword.import", "keyword.control.import"),
        ("keyword.conditional", "keyword.control.conditional"),
        ("keyword.repeat", "keyword.control.repeat"),
        ("keyword.return", "keyword.control.return"),
        ("spell", ""),
    ];
    const ZED: [(&str, &str); 17] = [
        ("module", "variable"),
        ("variable.member", "property"),
        ("variable.builtin", "variable.special"),
        ("function.call", "function"),
        ("function.method.call", "function"),
        ("function.macro", "function"),
        ("character", "string"),
        ("number.float", "number"),
        ("comment.documentation", "comment.doc"),
        ("keyword.function", "keyword"),
        ("keyword.type", "keyword"),
        ("keyword.import", "keyword"),
        ("keyword.conditional", "keyword"),
        ("keyword.repeat", "keyword"),
        ("keyword.return", "keyword"),
        ("keyword.operator", "keyword"),
        ("spell", ""),
    ];

    /// The query with its captures renamed. Strings and comments are kept.
    fn renamed(query: &str, editor: &str, names: &[(&str, &str)]) -> String {
        let mut out = format!(
            "; For {editor}. Written from the queries of editors/tree-sitter-rustim by its tests:\n; change those, not this file.\n\n"
        );
        for line in query.lines() {
            let mut rest = line;
            let mut in_string = false;
            while let Some(c) = rest.chars().next() {
                if c == ';' && !in_string {
                    break;
                }
                if c == '\\' && in_string {
                    out.push_str(&rest[..2]);
                    rest = &rest[2..];
                    continue;
                }
                if c == '"' {
                    in_string = !in_string;
                } else if c == '@' && !in_string {
                    let name = rest[1..].split(|c: char| !(c.is_ascii_alphanumeric() || c == '.' || c == '_')).next().unwrap();
                    let new = names.iter().find(|(from, _)| *from == name).map_or(name, |(_, to)| to);
                    if new.is_empty() {
                        out.truncate(out.trim_end_matches(' ').len());
                    } else {
                        out.push('@');
                        out.push_str(new);
                    }
                    rest = &rest[1 + name.len()..];
                    continue;
                }
                out.push(c);
                rest = &rest[c.len_utf8()..];
            }
            out.push_str(rest);
            out.push('\n');
        }
        out
    }

    #[test]
    fn layout_is_read_as_blocks() {
        let text = "fn main()\n  if ready\n    go()\n  else\n    wait()\nfn other() = 1\n";
        let tree = parser().parse(text, None).unwrap();
        let root = tree.root_node();
        assert!(!root.has_error(), "{}", root.to_sexp());
        assert_eq!(root.named_child_count(), 2);
        let main = root.named_child(0).unwrap();
        assert_eq!(main.kind(), "function_item");
        let body = main.child_by_field_name("body").unwrap();
        assert_eq!(body.kind(), "block");
        assert_eq!(body.named_child(0).unwrap().kind(), "if_expression");
        assert_eq!(body.end_position().row, 4, "the block ends with its last line");
    }

    /// An element of a comprehension that opens an indented block, followed
    /// by its clauses on a line of its own: the end of the block is no comma.
    #[test]
    fn a_block_element_in_a_comprehension_is_read() {
        let text = "\
async fn fetch_one(u: u8) -> u8 = u

pub fn futures(urls: Vec[u8]) -> usize = (async move
  fetch_one(u).await
for u in urls).count()

pub fn looped(xs: Vec[u8]) -> Vec[u8] = (loop
  break x * 2
for x in xs).collect()

pub fn labelled(xs: Vec[u8]) -> Vec[u8] = (b: do
  if x > 1
    break b 1
  2
for x in xs).collect()

pub fn two(xs: Vec[u8]) -> Vec[u8] = (match x
  0 -> 1
  _ -> 2
for x in xs
  if x > 0).collect()
";
        let tree = parser().parse(text, None).unwrap();
        let root = tree.root_node();
        assert!(first_error(root).is_none(), "{}", root.to_sexp());
        assert_eq!(root.named_child_count(), 5);
        // The fields of a struct still take the end of a block for a comma.
        let fields = "fn f(n: u8) -> Point = Point {\n  x: match n\n    0 -> 1\n    _ -> 2\n  y: 2 }\n";
        let tree = parser().parse(fields, None).unwrap();
        assert!(first_error(tree.root_node()).is_none(), "{}", tree.root_node().to_sexp());
    }

    #[test]
    fn a_format_string_with_quotes_inside_is_one_string() {
        let text = "let a = f\"{lookup(\"key\")} items\"\nlet b = (\"{\", \"}\")\n";
        let tree = parser().parse(text, None).unwrap();
        let root = tree.root_node();
        assert!(!root.has_error(), "{}", root.to_sexp());
        let first = root.named_child(0).unwrap().child_by_field_name("value").unwrap();
        assert_eq!(&text[first.byte_range()], "f\"{lookup(\"key\")} items\"");
        let second = root.named_child(1).unwrap().child_by_field_name("value").unwrap();
        assert_eq!(second.kind(), "tuple_expression");
        assert_eq!(second.named_child_count(), 2);
    }

    #[test]
    fn a_rust_block_is_raw_text() {
        let text = "rust\n  fn shout<'a>(s: &'a str) -> String {\n      s.to_uppercase()\n  }\n\nfn main() = ()\n";
        let tree = parser().parse(text, None).unwrap();
        let root = tree.root_node();
        assert!(!root.has_error(), "{}", root.to_sexp());
        let raw = root.named_child(0).unwrap();
        assert_eq!(raw.kind(), "raw_block");
        let body = raw.named_child(0).unwrap();
        assert_eq!(body.kind(), "raw_text");
        assert!(text[body.byte_range()].starts_with("fn shout<'a>"));
        assert!(text[body.byte_range()].ends_with("}"));
        assert_eq!(root.named_child(1).unwrap().kind(), "function_item");
    }

    #[test]
    fn block_comments_nest() {
        let text = "/* a /* b */ still a comment */\nfn main() = ()\n";
        let tree = parser().parse(text, None).unwrap();
        let root = tree.root_node();
        assert!(!root.has_error(), "{}", root.to_sexp());
        assert_eq!(root.named_child(0).unwrap().kind(), "block_comment");
        assert_eq!(root.named_child(1).unwrap().kind(), "function_item");
    }
}
