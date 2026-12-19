// Tests are named by what they check. `rim test` runs them all, and
// `rim test unit` runs the ones whose name mentions a unit.

/// Reads durations like "1h30m", "45s" or "2h" as seconds.
fn parse_duration(text: &str) -> Result<u64, String> {
    let mut total = 0;
    let mut digits = String::new();
    for c in text.chars() {
        match c {
            '0'..='9' => {
                digits.push(c);
            }
            'h' | 'm' | 's' => {
                let n: u64 = digits
                    .parse()
                    .map_err(|_| format!("no number before `{c}`"))?;
                total += n * if c == 'h' {
                    3600
                } else if c == 'm' {
                    60
                } else {
                    1
                };
                digits.clear();
            }
            other => {
                return Err(format!("unknown unit `{other}`"));
            }
        }
    }

    if !digits.is_empty() {
        return Err(format!("`{digits}` has no unit"));
    }

    Ok(total)
}

fn main() {
    for text in ["1h30m", "45s", "2h", "90", "3d"] {
        println!("{text:>5} -> {:?}", parse_duration(text));
    }
}

#[cfg(test)]
mod rim_tests {
    #[allow(unused_imports)]
    use super::*;

    #[test]
    fn hours_and_minutes_add_up() {
        assert_eq!(parse_duration("1h30m"), Ok(5400));
    }

    #[test]
    fn every_unit_counts() {
        assert_eq!(parse_duration("1h1m1s"), Ok(3661));
    }

    #[test]
    fn a_number_without_a_unit_is_an_error() {
        assert_eq!(parse_duration("90"), Err("`90` has no unit".to_string()));
    }

    #[test]
    fn a_unit_without_a_number_is_an_error() {
        assert!(parse_duration("h").is_err());
    }

    #[test]
    fn an_unknown_unit_is_an_error() {
        assert_eq!(parse_duration("3d"), Err("unknown unit `d`".to_string()));
    }
}
