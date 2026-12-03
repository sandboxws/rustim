use tally::tally;

fn main() {
    let text = "the quick fox and the lazy dog and the cat";
    let counts = tally(text, 3);
    for (word, n) in counts.top(2) {
        println!("{word}: {n}");
    }
    println!("total: {}", counts.total());
    match counts.count("fox") {
        Some(n) if n > 1 => println!("many foxes"),
        Some(_) => println!("one fox"),
        None => println!("no fox"),
    }
}
