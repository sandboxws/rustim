fn lengths(names: Vec<String>) -> Vec<usize> {
    let all = names.iter().map(|x| "Dear\n  ".len() + x.len());
    all.collect()
}
