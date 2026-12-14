//! The grammar appendix of `docs/spec.md` is held to this grammar and to
//! the golden tests.
//!
//! - The rules of the appendix are a closed grammar: every name is
//!   defined, and every rule can be reached from `source_file`.
//! - A rule there is a kind of node here, by the same name, and the other
//!   way round, apart from the two lists below.
//! - Every such rule is read somewhere in `tests/golden`: the table at the
//!   end of the appendix says where. `RIM_BLESS=1` writes the table.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

/// Rules of the appendix that group other rules and make no node.
pub(crate) const GROUPINGS: &[&str] = &[
    "dot", "line", "statement", "item", "path", "function_modifier", "any_parameter", "bound", "bound_type", "type_line",
    "type_member", "use_tree", "type", "type_no_bounds", "type_argument", "pattern", "range_bound", "expression",
    "closure_parameters", "closure_parameter", "pipeline", "range", "operation", "binary_operator", "prefix",
    "postfix", "argument", "index_element", "primary", "literal", "condition", "match_line", "label",
];

/// Kinds of node that are not rules of the appendix, and why.
const NOT_RULES: &[(&str, &str)] = &[
    ("identifier", "the token IDENT"),
    ("integer_literal", "the token INTEGER"),
    ("float_literal", "the token FLOAT"),
    ("char_literal", "the token CHAR"),
    ("string_literal", "the token STRING"),
    ("raw_text", "the token RAW"),
    ("raw_token", "one of TOKENS"),
    ("line_comment", "a comment, which is not in the grammar"),
    ("block_comment", "a comment, which is not in the grammar"),
    ("self", "the word `self`"),
    ("super", "the word `super`"),
    ("crate", "the word `crate`"),
    ("inferred", "the word `_`"),
    ("typed_parameter", "`closure_parameter`: here the parameters of a closure are read as expressions"),
    ("macro_pattern", "read here, where a pattern is not told from an expression; the language has no macros in patterns"),
];

pub(crate) struct Rule {
    pub(crate) name: String,
    /// The names it uses: rules in lowercase, tokens in capitals.
    uses: Vec<String>,
}

/// The rules in the `ebnf` blocks of the spec.
pub(crate) fn rules(spec: &str) -> Vec<Rule> {
    let mut text = String::new();
    let mut inside = false;
    for line in spec.lines() {
        if line == "```ebnf" {
            inside = true;
        } else if line == "```" {
            inside = false;
        } else if inside {
            text.push_str(line);
            text.push('\n');
        }
    }
    // Without what is in quotes, a rule ends at its `;`.
    let mut bare = String::new();
    let mut quoted = false;
    for c in text.chars() {
        if c == '"' {
            quoted = !quoted;
            bare.push(' ');
        } else if !quoted {
            bare.push(c);
        }
    }
    assert!(!quoted, "a quote is not closed");
    let mut out = Vec::new();
    for rule in bare.split(';').map(str::trim).filter(|r| !r.is_empty()) {
        let (name, body) = rule.split_once('=').unwrap_or_else(|| panic!("not a rule: {rule}"));
        let name = name.trim().to_string();
        assert!(name.chars().all(|c| c.is_ascii_lowercase() || c == '_'), "a rule is named `{name}`");
        let uses = body
            .split(|c: char| !(c.is_ascii_alphabetic() || c == '_'))
            .filter(|word| !word.is_empty() && *word != "_")
            .map(str::to_string)
            .collect();
        out.push(Rule { name, uses });
    }
    out
}

fn kinds() -> BTreeSet<String> {
    let language: tree_sitter::Language = crate::LANGUAGE.into();
    (0..language.node_kind_count() as u16)
        .filter(|&id| language.node_kind_is_named(id) && language.node_kind_is_visible(id))
        .filter_map(|id| language.node_kind_for_id(id))
        .map(str::to_string)
        .filter(|kind| kind != "ERROR")
        .collect()
}

/// The first place in the golden files where each kind of node is read.
fn first_places(golden: &Path) -> BTreeMap<String, (String, usize)> {
    let mut files: Vec<_> =
        std::fs::read_dir(golden).unwrap().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "rim")).collect();
    files.sort();
    let mut parser = tree_sitter::Parser::new();
    parser.set_language(&crate::LANGUAGE.into()).unwrap();
    let mut places = BTreeMap::new();
    for file in files {
        let name = file.file_name().unwrap().to_string_lossy().to_string();
        let text = std::fs::read_to_string(&file).unwrap();
        let tree = parser.parse(&text, None).unwrap();
        assert!(!tree.root_node().has_error(), "{name} does not parse");
        let mut cursor = tree.walk();
        // In the order of the text.
        loop {
            let node = cursor.node();
            if node.is_named() {
                places.entry(node.kind().to_string()).or_insert((name.clone(), node.start_position().row + 1));
            }
            if cursor.goto_first_child() {
                continue;
            }
            while !cursor.goto_next_sibling() {
                if !cursor.goto_parent() {
                    break;
                }
            }
            if cursor.node() == tree.root_node() {
                break;
            }
        }
    }
    places
}

#[test]
fn the_grammar_of_the_spec_is_this_grammar_and_every_rule_is_tested() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let spec_path = root.join("docs/spec.md");
    let spec = std::fs::read_to_string(&spec_path).unwrap();
    let rules = rules(&spec);
    let names: BTreeSet<&str> = rules.iter().map(|r| r.name.as_str()).collect();
    assert_eq!(names.len(), rules.len(), "a rule is defined twice");

    // Closed: every name is a rule, or a token of the table in A.2.
    for rule in &rules {
        for used in &rule.uses {
            if used.chars().all(|c| c.is_ascii_uppercase() || c == '_') {
                assert!(spec.contains(&format!("| `{used}` |")), "`{}` uses the token {used}, which A.2 does not list", rule.name);
            } else {
                assert!(names.contains(used.as_str()), "`{}` uses `{used}`, which is not a rule", rule.name);
            }
        }
    }
    // Connected: every rule is part of a file.
    let mut reached = BTreeSet::from(["source_file"]);
    let mut todo = vec!["source_file"];
    while let Some(name) = todo.pop() {
        let rule = rules.iter().find(|r| r.name == name).unwrap();
        for used in &rule.uses {
            if let Some(known) = names.get(used.as_str())
                && reached.insert(known)
            {
                todo.push(known);
            }
        }
    }
    let unreached: Vec<&&str> = names.difference(&reached).collect();
    assert!(unreached.is_empty(), "rules that no file can hold: {unreached:?}");

    // The same grammar as this one.
    let kinds = kinds();
    let groupings: BTreeSet<&str> = GROUPINGS.iter().copied().collect();
    let not_rules: BTreeSet<&str> = NOT_RULES.iter().map(|(kind, _)| *kind).collect();
    for name in &names {
        assert!(
            kinds.contains(*name) != groupings.contains(name),
            "the rule `{name}` is neither a kind of node of the tree-sitter grammar nor listed as a grouping (or it is both)"
        );
    }
    for kind in &kinds {
        assert!(
            names.contains(kind.as_str()) != not_rules.contains(kind.as_str()),
            "the node `{kind}` is neither a rule of the appendix nor listed as not being one (or it is both)"
        );
    }
    for name in groupings.iter().chain(&not_rules) {
        assert!(names.contains(name) || kinds.contains(*name), "`{name}` is listed here and is nowhere else");
    }

    // Every rule is read by a golden test.
    let places = first_places(&root.join("tests/golden"));
    let mut table = String::from("| Rule | First read in |\n|---|---|\n");
    let mut untested = Vec::new();
    for rule in &rules {
        if groupings.contains(rule.name.as_str()) {
            continue;
        }
        match places.get(&rule.name) {
            Some((file, line)) => {
                table.push_str(&format!("| `{}` | [{file}:{line}](../tests/golden/{file}#L{line}) |\n", rule.name));
            }
            None => untested.push(rule.name.as_str()),
        }
    }
    assert!(untested.is_empty(), "no file in tests/golden has: {untested:?}");

    let (start, end) = ("<!-- rules:start -->\n", "<!-- rules:end -->");
    let from = spec.find(start).expect("the table's start") + start.len();
    let to = spec.find(end).expect("the table's end");
    if std::env::var_os("RIM_BLESS").is_some() {
        std::fs::write(&spec_path, format!("{}{table}{}", &spec[..from], &spec[to..])).unwrap();
    } else {
        assert!(spec[from..to] == table, "the table of A.9 in docs/spec.md is out of date; rerun with RIM_BLESS=1");
    }
}
