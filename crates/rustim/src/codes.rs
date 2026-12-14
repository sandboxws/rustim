//! The codes of Rustim's own errors.
//!
//! Every error that Rustim finds itself, before rustc runs, has a code, and
//! every code has a page in `errors/` that says what the mistake is and
//! shows it wrong and right. `rim explain RIM0007` prints the page. The
//! examples on the pages are run by the tests: the wrong ones must give the
//! page's code, and the right ones must compile.
//!
//! A code is for a kind of mistake, not for a sentence: the messages of one
//! kind share a code. A message is given its code by its words, here, in
//! one place, so that the many places that make an error stay as they are.

/// One kind of error.
pub struct Code {
    /// `RIM0007`.
    pub id: &'static str,
    /// A few words for a list of the codes.
    pub title: &'static str,
    /// The page, in Markdown.
    pub page: &'static str,
    /// A message with one of these in it is of this kind.
    words: &'static [&'static str],
}

macro_rules! codes {
    ($($id:literal $title:literal [$($words:literal),* $(,)?])*) => {
        /// Every code, in the order of their numbers.
        pub const CODES: &[Code] = &[$(Code {
            id: $id,
            title: $title,
            page: include_str!(concat!("../errors/", $id, ".md")),
            words: &[$($words),*],
        }),*];
    };
}

codes! {
    "RIM0001" "something else was expected here" []
    "RIM0002" "indentation that fits no block" [
        "unexpected indentation",
        "indentation does not match",
        "expected an indented block",
        "expected indented match arms",
    ]
    "RIM0003" "a tab in the indentation" ["tabs are not allowed"]
    "RIM0004" "a bracket without its partner" ["unclosed delimiter", "unclosed bracket", "unmatched `"]
    "RIM0005" "a string, character or comment without its end" ["unterminated "]
    "RIM0006" "code in a format string that is not an expression" [
        "of this format string",
        "an f-string cannot be used as a pattern",
    ]
    "RIM0007" "a line that continues across the end of a block" [
        "this line continues the one above",
        "the line above is unfinished",
    ]
    "RIM0008" "a statement outside a function" ["expected an item such as", "cannot also define `fn main`"]
    "RIM0009" "a type body in the wrong order or shape" [
        "must come before methods",
        "a tuple struct cannot also have named fields",
        "a struct written with `{}` has no fields",
        "a nested `impl` cannot have",
    ]
    "RIM0010" "derives in the header of a type" ["derives are written as an attribute"]
    "RIM0011" "an operator function that cannot be one" ["operator function"]
    "RIM0012" "an extension trait with more than functions with bodies" [
        "also implements the trait",
        "a `trait ... for ...` holds only functions",
    ]
    "RIM0013" "a pipe into something that is not a function" ["the right side of `|>`", "cannot be the target of `|>`"]
    "RIM0014" "a comprehension that cannot be written that way" ["comprehension"]
    "RIM0015" "a `.name` closure away from the start of an argument" ["expected an expression, found `.`"]
    "RIM0016" "a trailing closure where one cannot be" ["trailing closure", "expected the closure's parameters before `=>`"]
    "RIM0017" "macro arguments in the wrong form" [
        "only valid in `vec(value; count)`",
        "takes a string literal for its format string",
        "a macro that stands for a type",
        "expected macro arguments",
        "need the raw form",
    ]
    "RIM0018" "a lifetime named like a primitive type" ["cannot name a lifetime"]
    "RIM0019" "nesting past the limit" ["nested too deeply"]
    "RIM0020" "a fault in the formatter" ["formatter bug"]
}

/// The order in which the words are looked for. Code that is inside a
/// format string is first, because its message carries another message, and
/// the general kinds are last.
const ORDER: &[&str] = &[
    "RIM0006", "RIM0020", "RIM0019", "RIM0003", "RIM0007", "RIM0002", "RIM0004", "RIM0005", "RIM0008", "RIM0009",
    "RIM0010", "RIM0011", "RIM0012", "RIM0013", "RIM0016", "RIM0015", "RIM0014", "RIM0017", "RIM0018",
];

/// The code of a message. A message of no particular kind is `RIM0001`.
pub fn of(message: &str) -> &'static Code {
    particular(message).unwrap_or(&CODES[0])
}

/// The code of an error. Its message says the kind; where the message is a
/// general one (`expected ',', found ...`), the advice that came with it
/// may say more.
pub fn of_error(message: &str, help: Option<&str>) -> &'static Code {
    particular(message).or_else(|| help.and_then(particular)).unwrap_or(&CODES[0])
}

fn particular(text: &str) -> Option<&'static Code> {
    ORDER.iter().filter_map(|id| find(id)).find(|code| code.words.iter().any(|words| text.contains(words)))
}

/// The code with this name, in any case: `rim0007` is `RIM0007`.
pub fn find(id: &str) -> Option<&'static Code> {
    CODES.iter().find(|code| code.id.eq_ignore_ascii_case(id.trim()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_code_is_looked_for_and_numbered_in_order() {
        for (index, code) in CODES.iter().enumerate() {
            assert_eq!(code.id, format!("RIM{:04}", index + 1));
            assert!(code.words.is_empty() == (index == 0), "{}", code.id);
            assert!(index == 0 || ORDER.contains(&code.id), "{} is never looked for", code.id);
        }
        assert_eq!(ORDER.len(), CODES.len() - 1);
    }

    #[test]
    fn a_message_has_the_code_of_its_kind() {
        assert_eq!(of("expected `)`, found `]`").id, "RIM0001");
        assert_eq!(of("tabs are not allowed for indentation").id, "RIM0003");
        assert_eq!(of("in `{a +}` of this format string: expected an expression, found the end of the line").id, "RIM0006");
        assert_eq!(of("the element of a comprehension cannot be a `.name` shorthand").id, "RIM0014");
        assert_eq!(of("`Self` cannot be used in an operator function that takes `self`").id, "RIM0011");
        assert_eq!(find("rim0019").map(|c| c.title), Some("nesting past the limit"));
        assert!(find("E0382").is_none());
    }
}
