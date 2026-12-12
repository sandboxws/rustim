// Lifetimes without the apostrophes: `[a]` and `&a str`.

/// One line of a log, borrowed from the text: nothing is copied.
#[derive(Debug)]
struct Entry<'a> {
    level: &'a str,
    message: &'a str,
}

/// Walks the lines of a log, one entry at a time.
struct Entries<'a> {
    lines: std::str::Lines<'a>,
}

impl<'a> Iterator for Entries<'a> {
    type Item = Entry<'a>;

    fn next(&mut self) -> Option<Entry<'a>> {
        let line = self.lines.next()?;
        let (level, message) = line.split_once(": ").unwrap_or(("", line));
        Some(Entry { level, message })
    }
}

fn entries<'a>(log: &'a str) -> Entries<'a> {
    Entries { lines: log.lines() }
}

/// The longer of two messages. It lives as long as both do.
fn longest<'a>(x: &'a str, y: &'a str) -> &'a str {
    if y.len() > x.len() { y } else { x }
}

fn main() {
    let log = [
        "INFO: started",
        "WARN: disk at 91%",
        "ERROR: lost connection to db",
        "INFO: retrying",
    ]
    .join("\n");

    let problems = {
        let mut out = Vec::new();
        for e in entries(&log) {
            if e.level != "INFO" {
                out.push(e.message);
            }
        }
        out
    };
    println!("{problems:?}");
    println!("{:?}", entries(&log).next());
    let wordiest = entries(&log).map(|it| it.message).fold("", longest);
    println!("longest: {wordiest}");
}
