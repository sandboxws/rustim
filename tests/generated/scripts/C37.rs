fn main() -> Result<(), Box<dyn std::error::Error>> {
    // C37: a statement of a program with an attribute on it was read as if it
    // stood outside any function, where `_` as a generic argument is `'_`:
    // `Vec[_]` became `Vec<'_>`.
    #[allow(unused_variables)]
    let v: Vec<_> = vec![1, 2, 3];
    #[allow(unused_mut)]
    let mut w = v.iter().copied().collect::<Vec<_>>();
    w.push(4);
    println!("{}", w.len());
    Ok(())
}
