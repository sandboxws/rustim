use tally::{Tally, tally};

#[test]
fn counts_are_case_blind() {
    let t = tally("Tea tea TEA milk", 1);
    assert_eq!(t.count("tea"), Some(3));
    assert_eq!(t.top(1), vec![("tea", 3)]);
}

#[test]
fn tallies_swap() {
    let mut a = tally("one two", 1);
    let mut b = Tally::new(1);
    a.swap(&mut b);
    assert_eq!((a.total(), b.total()), (0, 2));
}
