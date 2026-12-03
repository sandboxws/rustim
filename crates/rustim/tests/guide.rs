//! The examples of `docs/guide.md` compile, and the Rust they compile to
//! parses. A guide that shows code which does not work is worse than none.

use std::path::Path;

#[test]
fn the_examples_of_the_guide_compile() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/guide.md");
    let guide = std::fs::read_to_string(path).unwrap();
    let mut examples = Vec::new();
    let mut open: Option<String> = None;
    for line in guide.lines() {
        match &mut open {
            Some(_) if line == "```" => examples.push(open.take().unwrap_or_default()),
            Some(text) => {
                text.push_str(line);
                text.push('\n');
            }
            None if line == "```rim" => open = Some(String::new()),
            None => {}
        }
    }
    assert!(examples.len() >= 4, "found {} examples", examples.len());
    for example in &examples {
        let output = rustim::compile(example).unwrap_or_else(|diag| {
            let (line, column) = rustim::line_col(example, diag.span.start);
            panic!("an example of the guide gives `{}` at {line}:{column}:\n{example}", diag.message)
        });
        syn::parse_file(&output.rust).unwrap_or_else(|e| panic!("the Rust of an example does not parse: {e}\n{}", output.rust));
        assert_eq!(rustim::fmt::format(example).unwrap(), *example, "an example of the guide is not formatted");
    }
}
