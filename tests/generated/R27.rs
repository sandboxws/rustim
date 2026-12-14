// R27: in a closure shorthand, a `.` in the braces of a format string was
// refused, though it stands where a value is expected, as the parameter
// does. The code in the braces is read with the dot as the parameter.
struct User {
    name: String,
    age: u32,
}

fn labels(users: &[User]) -> Vec<String> {
    users
        .iter()
        .map(|it2| it2.name.clone() + &format!(" ({})", it2.age))
        .collect()
}

fn shouts(words: &[&str]) -> Vec<String> {
    words
        .iter()
        .map(|it2| it2.len().to_string() + &format!("/{}", it2.to_uppercase()))
        .collect()
}

fn pairs(ps: &[(i32, i32)]) -> Vec<String> {
    ps.iter()
        .map(|it2| it2.0.to_string() + &format!("-{:02}", it2.1))
        .collect()
}
