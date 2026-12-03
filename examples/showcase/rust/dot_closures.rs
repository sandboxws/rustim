// A call argument that starts with `.` is a closure:
// `.age >= 18` is `|u| u.age >= 18`.
struct User {
    name: &'static str,
    age: u32,
    admin: bool,
    langs: Vec<&'static str>,
}

fn main() {
    let users = [
        User {
            name: "ada",
            age: 36,
            admin: true,
            langs: vec!["rust", "ml"],
        },
        User {
            name: "bob",
            age: 17,
            admin: false,
            langs: vec!["python"],
        },
        User {
            name: "cyd",
            age: 52,
            admin: false,
            langs: vec!["rust", "c", "go"],
        },
    ];

    let adults = users
        .iter()
        .filter(|it| it.age >= 18)
        .map(|it| it.name)
        .collect::<Vec<_>>();
    let admins = users.iter().filter(|it| it.admin && it.age >= 18).count();
    let rust = users.iter().filter(|it| it.langs.contains(&"rust")).count();
    let polyglot = users
        .iter()
        .max_by_key(|it| it.langs.len())
        .map(|it| it.name);
    // A call inside gets its own dot: here, each language.
    let short = users
        .iter()
        .map(|it| it.langs.iter().filter(|it| it.len() <= 2).count());

    let mut by_age = users.iter().collect::<Vec<_>>();
    by_age.sort_by_key(|it| it.age);

    println!("adults {adults:?}, admins {admins}, rust users {rust}");
    println!("most languages: {polyglot:?}");
    println!(
        "languages named in two letters or less: {}",
        short.sum::<usize>()
    );
    println!(
        "youngest first: {:?}",
        by_age.iter().map(|it| it.name).collect::<Vec<_>>()
    );
}
