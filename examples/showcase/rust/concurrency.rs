// Threads, channels and scoped borrows. rustc checks them as it always
// does; only the punctuation is gone.
use std::sync::mpsc;
use std::thread;

fn main() {
    let words = ["apple", "banana", "cherry", "date", "elderberry", "fig"];

    // Scoped threads borrow `words` directly: no Arc, no clone.
    let letters = thread::scope(|s| {
        let handles = {
            let iter2 = IntoIterator::into_iter(words.chunks(2));
            let mut out = Vec::with_capacity(iter2.size_hint().0);
            for chunk in iter2 {
                out.push(s.spawn(move || chunk.iter().map(|it2| it2.len()).sum::<usize>()));
            }
            out
        };

        {
            let iter2 = IntoIterator::into_iter(handles);
            let mut out = Vec::with_capacity(iter2.size_hint().0);
            for h in iter2 {
                out.push(h.join().unwrap());
            }
            out
        }
    });

    println!("letters per pair of words: {letters:?}");

    // Workers send their results over a channel.
    let (tx, rx) = mpsc::channel();
    for id in 1..=3 {
        let tx = tx.clone();
        thread::spawn(move || {
            let total = IntoIterator::into_iter(1..=10).map(|n| n * id).sum::<u32>();
            tx.send((id, total)).unwrap()
        });
    }

    drop(tx);

    let mut results = {
        let iter2 = IntoIterator::into_iter(rx);
        let mut out = Vec::with_capacity(iter2.size_hint().0);
        for r in iter2 {
            out.push(r);
        }
        out
    };
    results.sort();
    println!("results: {results:?}");
}
