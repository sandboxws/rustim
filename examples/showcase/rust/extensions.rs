// New methods on types you don't own. `trait Name for Type` declares
// the trait and implements it, in one item.
use std::collections::BTreeMap;
use std::time::Duration;

trait TitleCase {
    fn title_case(&self) -> String;
}

impl TitleCase for str {
    fn title_case(&self) -> String {
        let words = {
            let iter = IntoIterator::into_iter(self.split_whitespace());
            let mut out = Vec::with_capacity(iter.size_hint().0);
            for w in iter {
                out.push(capitalize(w));
            }
            out
        };
        words.join(" ")
    }
}

trait Tally<T: Ord> {
    fn tally(&self) -> BTreeMap<&T, usize>;
}

impl<T: Ord> Tally<T> for [T] {
    fn tally(&self) -> BTreeMap<&T, usize> {
        let mut counts = BTreeMap::new();
        for item in self {
            *counts.entry(item).or_default() += 1;
        }

        counts
    }
}

trait Human {
    fn human(&self) -> String;
}

impl Human for Duration {
    fn human(&self) -> String {
        let minutes = self.as_secs() / 60;
        format!("{}h {:02}m", minutes / 60, minutes % 60)
    }
}

fn capitalize(word: &str) -> String {
    let mut chars = word.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

fn main() {
    let title = "the rust programming language".title_case();
    let replies = ["ok", "error", "ok", "ok"].tally();
    let uptime = Duration::from_secs(5_400).human();

    println!("{title}");
    println!("{replies:?}");
    println!("{uptime}");
}
