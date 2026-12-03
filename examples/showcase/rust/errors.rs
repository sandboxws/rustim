// `T?` is an Option, `T ! E` is a Result, and `?` is still `?`.
use std::fmt;
use std::num::ParseIntError;

#[derive(Debug)]
enum AgeError {
    Missing,
    NotANumber(ParseIntError),
    Implausible(u32),
}

impl fmt::Display for AgeError {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            AgeError::Missing => write!(f, "no age given"),
            AgeError::NotANumber(e) => write!(f, "not a number: {e}"),
            AgeError::Implausible(n) => write!(f, "{n} is not a plausible age"),
        }
    }
}

impl From<ParseIntError> for AgeError {
    fn from(e: ParseIntError) -> Self {
        AgeError::NotANumber(e)
    }
}

/// The value of `name` in a form like `name=ada&age=36`.
fn field<'a>(form: &'a str, name: &str) -> Option<&'a str> {
    form.split('&')
        .find_map(|pair| pair.strip_prefix(name)?.strip_prefix('='))
}

fn age(form: &str) -> Result<u32, AgeError> {
    let text = field(form, "age").ok_or(AgeError::Missing)?;
    let years = text.parse::<u32>()?; // a ParseIntError becomes an AgeError
    if years > 150 {
        Err(AgeError::Implausible(years))
    } else {
        Ok(years)
    }
}

fn main() {
    for form in ["name=ada&age=36", "name=bob", "age=old", "age=200"] {
        match age(form) {
            Ok(years) => {
                println!("{form:<16} {years}");
            }
            Err(e) => {
                println!("{form:<16} error: {e}");
            }
        }
    }
}
