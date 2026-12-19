// Comprehensions. `(e for x in xs)` is a lazy iterator. `vec(...)` is a
// loop that builds a Vec, so a `?` inside it returns from the function.
use std::collections::BTreeMap;
use std::num::ParseIntError;

fn parse_all(text: &str) -> Result<Vec<u32>, ParseIntError> {
    Ok({
        let iter = IntoIterator::into_iter(text.split_whitespace());
        let mut out = Vec::with_capacity(iter.size_hint().0);
        for word in iter {
            out.push(word.parse()?);
        }
        out
    })
}

fn main() {
    let odd_squares =
        IntoIterator::into_iter(1..=9).filter_map(|n| if n % 2 == 1 { Some(n * n) } else { None });
    println!("odd squares: {}", odd_squares.sum::<u32>());

    let triples = {
        let mut out = Vec::new();
        for c in 1..=20 {
            for b in 1..c {
                for a in 1..b {
                    if a * a + b * b == c * c {
                        out.push((a, b, c));
                    }
                }
            }
        }
        out
    };

    println!("{triples:?}");

    println!("{:?}", parse_all("90 85 77"));
    println!("{:?}", parse_all("90 eighty 77"));

    let ages = [Some(31), None, Some(17), Some(45)];
    let adults = {
        let mut out = Vec::new();
        for entry in ages {
            if let Some(age) = entry
                && (age >= 18)
            {
                out.push(age);
            }
        }
        out
    };
    println!("{adults:?}");

    let sizes =
        BTreeMap::from_iter(IntoIterator::into_iter(["fig", "kiwi", "pear"]).map(|w| (w, w.len())));
    println!("{sizes:?}");
}
