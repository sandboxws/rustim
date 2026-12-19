// `x |> f(y)` is `f(x, y)`. Functions read left to right,
// the way method chains already do.
use std::num::ParseFloatError;

fn main() -> Result<(), ParseFloatError> {
    let url = prefix(
        slugify("  Hello, Rustim World!  "),
        "https://blog.example.com/",
    );

    println!("{url}");

    // Without the pipes: round_to(mean(readings(text)?), 1)
    let average = round_to(mean(readings("21.5 22.0 19.5 23.25")?), 1);

    println!("average: {average} °C");
    Ok(())
}

fn slugify(title: &str) -> String {
    let words = {
        let iter2 = IntoIterator::into_iter(title.split_whitespace());
        let mut out = Vec::with_capacity(iter2.size_hint().0);
        for w in iter2 {
            out.push(clean(w));
        }
        out
    };
    words.join("-")
}

fn clean(word: &str) -> String {
    word.chars()
        .filter(|it| it.is_alphanumeric())
        .collect::<String>()
        .to_lowercase()
}

fn prefix(slug: String, base: &str) -> String {
    format!("{base}{slug}")
}

fn readings(text: &str) -> Result<Vec<f64>, ParseFloatError> {
    text.split_whitespace()
        .map(|it| it.parse::<f64>())
        .collect()
}

fn mean(xs: Vec<f64>) -> f64 {
    xs.iter().sum::<f64>() / xs.len() as f64
}

fn round_to(x: f64, places: i32) -> f64 {
    let scale = 10f64.powi(places);
    (x * scale).round() / scale
}
